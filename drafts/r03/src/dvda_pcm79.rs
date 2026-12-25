//! Native bounded DVD-Audio AOB LPCM 16/24-bit mono/stereo access units.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder,PullOutcome,SubmitStatus,PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::stream::StreamOptions;

const DEC:&str="native.pcm_dvda.decode";
pub const MAX_FIXTURE_BYTES:usize=256*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
// AOB header layout described by the independent DVD-Audio Tools
// documentation: https://dvd-audio.sourceforge.io/spec/aob.shtml.
// Only single-group mono/stereo, zero-stuffed canonical headers are admitted.
// 20-bit is not implemented in the pinned FFmpeg 9.1 oracle and is excluded.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Spec{rate:u32,ch:u16,bytes:usize}
impl Spec{
 fn new(rate:u32,ch:u16,bits:u8)->Option<Self>{
  (matches!(rate,44100|48000|88200|96000|176400|192000)&&matches!(ch,1|2)&&matches!(bits,16|24)).then_some(Self{rate,ch,bytes:usize::from(bits/8)})
 }
 fn sample(self)->SampleId{if self.bytes==2{SampleId::S16Le}else{SampleId::S24Le}}
 fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
 fn clock(self)->TimeBase{TimeBase::new(1,self.rate).expect("checked DVD-Audio LPCM rate")}
 fn pcm_len(self,n:usize)->usize{n*usize::from(self.ch)*self.bytes}
 fn valid_frames(self,n:usize)->bool{n>0&&n<=512&&n%2==0}
 fn extent(self,b:&[u8])->Result<(usize,usize)>{
  if b.len()<11||b[0]>31{return Err(bad("DVD-Audio LPCM header extent/counter"))}
  let l=usize::from(u16::from_be_bytes([b[1],b[2]]));
  if !matches!(l,8|11)||b.len()<=l+3{return Err(bad("DVD-Audio LPCM supported header length"))}
  let h=l+3;
  let rc=match self.rate{48000=>0,96000=>1,192000=>2,44100=>8,88200=>9,176400=>10,_=>unreachable!()};
  let bc=if self.bytes==2{0}else{2};
  if b[3]!=0||b[4]!=l as u8-1||b[5]!=0x10||b[6]!=(bc<<4|15)||b[7]!=(rc<<4|15)||b[8]!=0||b[9]!=self.ch as u8-1||b[10]!=0x80||b[11..h].iter().any(|&v|v!=0){
   return Err(no("DVD-Audio LPCM noncanonical header/unsupported group assignment"))
  }
  let stride=self.bytes*usize::from(self.ch);
  let len=b.len()-h;
  if len%stride!=0{return Err(bad("DVD-Audio LPCM partial lane"))}
  let n=len/stride;
  if !self.valid_frames(n){return Err(bad("DVD-Audio LPCM bounded whole sample pairs required"))}
  Ok((h,n))
 }
 fn decode(self,b:&[u8])->Result<Vec<u8>>{
  let(h,n)=self.extent(b)?;let mut raw=Vec::with_capacity(self.pcm_len(n));
  if self.bytes==2{for p in b[h..].chunks_exact(2){raw.extend([p[1],p[0]]);}}
  else {let lanes=2*usize::from(self.ch);for g in b[h..].chunks_exact(lanes*3){for i in 0..lanes{raw.extend([g[2*lanes+i],g[2*i+1],g[2*i]]);}}}
  Ok(raw)
 }
}
fn profile(c:&OpenConfig,dir:Direction)->Option<Spec>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="pcm_dvda"||c.direction()!=dir||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
 let bits=match a.sample_id?{SampleId::S16Le=>16,SampleId::S24Le=>24,_=>return None};
 let spec=Spec::new(a.sample_rate_hz?,a.channels?,bits)?;
 (p.coding==Default::default()&&s.time_base()==Some(spec.clock())&&a.packing==Some(SamplePacking::Interleaved)).then_some(spec)
}
type Next=Option<(StreamId,Epoch,i64)>;
fn timing(spec:Spec,n:usize,stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,duration:Option<Timestamp>,next:Next)->Result<(Timestamp,Next)>{
 let t=pts.ok_or_else(||bad("DVD-Audio LPCM PTS required"))?;
 let n=n as i64;
 if t.base()!=spec.clock()||duration!=Some(Timestamp::new(n,spec.clock()))||next.is_some_and(|x|x!=(stream,epoch,t.ticks())){return Err(bad("DVD-Audio LPCM clock/identity discontinuity requires reset"))}
 let end=t.ticks().checked_add(n).ok_or_else(||bad("DVD-Audio LPCM clock overflow"))?;
 Ok((t,Some((stream,epoch,end))))
}
struct Session<T>{spec:Spec,budget:MemoryBudget,out:Option<T>,next:Next,drain:bool}
impl<T> Session<T>{
 fn new(spec:Spec,budget:MemoryBudget)->Self{Self{spec,budget,out:None,next:None,drain:false}}
 fn pull(&mut self)->PullOutcome<T>{match self.out.take(){Some(x)=>PullOutcome::Item(x),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput}}
 fn reset(&mut self){*self=Self::new(self.spec,self.budget.clone());}
}
impl CodecBackend<Packet,Frame> for Session<Frame>{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("DVD-Audio LPCM draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let s=self.spec;let(_,n)=s.extent(p.payload().as_slice())?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("DVD-Audio LPCM packet annotations"))}
  let(t,next)=timing(s,n,p.stream(),p.epoch(),p.pts(),p.duration(),self.next)?;
  if p.dts().is_some_and(|d|d!=t){return Err(bad("DVD-Audio LPCM DTS mismatch"))}
  if s.pcm_len(n)>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("DVD-Audio LPCM PCM quota"))}
  let raw=s.decode(p.payload().as_slice())?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(t),
   AudioDesc{rate:s.rate,channels:s.layout(),samples_per_channel:n,packing:PcmLayout::Interleaved},s.sample(),
   SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.next=next;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(self.pull())}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.reset();Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if profile(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=profile(c,Direction::Decode).ok_or_else(||no("DVD-Audio LPCM profile required"))?;Ok(Box::new(Session::<Frame>::new(s,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(DEC.into(),"pcm_dvda".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(s:Spec,direction:Direction)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"pcm_dvda",StreamOptions{time_base:Some(s.clock()),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(s.rate),channels:Some(s.ch),sample_id:Some(s.sample()),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,s:Spec,t:i64,bytes:&[u8])->Result<Packet>{
 let(_,n)=s.extent(bytes)?;let pts=Some(Timestamp::new(t,s.clock()));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(n as i64,s.clock())),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,ch:u16,bits:u8,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let s=Spec::new(rate,ch,bits).ok_or_else(||no("DVD-Audio LPCM 16/24-bit mono/stereo supported rates only"))?;
 if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("DVD-Audio LPCM fixture extent"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(s,Direction::Decode)?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=DEC{return Err(state("DVD-Audio LPCM wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("DVD-Audio LPCM decoder missing"))};
 let mut output=Vec::new();let mut t=pts;let mut rest=input;
 while !rest.is_empty(){
  if rest.len()<2{return Err(bad("DVD-Audio LPCM fixture length"))}
  let len=usize::from(u16::from_le_bytes([rest[0],rest[1]]));
  if rest.len()<len+2{return Err(bad("DVD-Audio LPCM fixture truncated"))}
  let(b,next)=rest[2..].split_at(len);rest=next;
  let(_,n)=s.extent(b)?;
  match dec.push(packet(&budget,s,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("DVD-Audio LPCM backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("DVD-Audio LPCM missing frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,s.clock()))||f.duration()!=Some(Timestamp::new(n as i64,s.clock())){return Err(state("DVD-Audio LPCM frame clock"))}
  let Frame::Audio(a)=f else{return Err(state("DVD-Audio LPCM missing PCM"))};output.extend(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("DVD-Audio LPCM extra frame"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("DVD-Audio LPCM PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("DVD-Audio LPCM drain"))}
 Ok(output)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn headers_and_pair_order(){
 let s=Spec::new(48000,1,24).unwrap();
 let b=[0,0,8,0,7,0x10,0x2f,0x0f,0,0,0x80,0x12,0x34,0x56,0x78,0x9a,0xbc];
 assert_eq!(s.decode(&b).unwrap(),[0x9a,0x34,0x12,0xbc,0x78,0x56]);
 assert!(s.decode(&b[..b.len()-1]).is_err());let mut d=b;d[6]=0x1f;assert!(s.decode(&d).is_err());
 assert!(Spec::new(48000,1,20).is_none());
 }
 #[test]fn pressure_extent_and_clock(){
 let s=Spec::new(48000,1,16).unwrap();let mem=MemoryBudget::new(4);let input=MemoryBudget::new(256);let mut d=Session::<Frame>::new(s,mem);
 let b=[0,0,8,0,7,0x10,0x0f,0x0f,0,0,0x80,0x12,0x34,0x56,0x78];
 let p=|t|packet(&input,s,t,&b).unwrap();d.submit(&p(0)).unwrap();
 assert!(matches!(d.submit(&p(2)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(d.submit(&p(2)).is_err());drop(a);assert!(d.submit(&p(1)).is_err());d.submit(&p(2)).unwrap();
 d.discard(Epoch(1)).unwrap();d.submit(&p(-20)).unwrap();let PullOutcome::Item(Frame::Audio(q))=d.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
}
