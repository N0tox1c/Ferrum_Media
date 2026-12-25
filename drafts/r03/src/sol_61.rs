//! Native Sierra SOL DPCM tags 1/2 (4-bit unsigned PCM) and 3 (8-bit signed PCM).
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder, PullOutcome, SubmitStatus, PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::stream::StreamOptions;

const ID:&str="native.sol_dpcm.decode";
const MAX_PACKET_BYTES:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
enum Tag{Legacy=1,Modern=2,Wide=3}
impl Tag{
 fn from_raw(tag:u32)->Option<Self>{Some(match tag{1=>Self::Legacy,2=>Self::Modern,3=>Self::Wide,_=>return None})}
 fn sample(self)->SampleId{if self==Self::Wide{SampleId::S16Le}else{SampleId::U8}}
 fn initial(self)->History{[if self==Self::Wide{0}else{128};2]}
 fn samples(self,bytes:usize,ch:usize)->Result<usize>{
  if !matches!(ch,1|2)||bytes==0||bytes>MAX_PACKET_BYTES||(self==Self::Wide&&bytes%ch!=0){return Err(bad("SOL packet geometry"))}
  Ok(if self==Self::Wide{bytes/ch}else{bytes*2/ch})
 }
}
type History=[i32;2];
// Independently derived from single-code zero-predictor authored SOL samples.
// The 8-bit magnitude law is piecewise integer; central breakpoints measured
// against the pinned FFmpeg 9.1 oracle (no source tables used).
fn magnitude(code:u8)->i32{
 let x=i32::from(code);
 match x{
 0..=1=>x*8,2..=33=>(x-1)*16,
 34..=97=>512+(x-33)*8,
 98..=113=>1024+(x-97)*64,
 114..=121=>2048+(x-113)*256,
 122..=125=>4096+(x-121)*1024,
 126=>12288,127=>16384,_=>unreachable!()
 }
}
const NIBBLE:[i32;8]=[0,1,2,3,6,10,15,21];
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,22050|44100)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked SOL rate")}
fn probe(c:&OpenConfig)->Option<(u32,u16,Tag)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="sol_dpcm"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let tag=Tag::from_raw(s.codec_tag()?)?;let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&matches!(a.channels,Some(1|2))&&a.sample_id==Some(tag.sample())&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?,tag))
}
struct Session{rate:u32,channels:u16,tag:Tag,budget:MemoryBudget,hist:History,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,tag:Tag,budget:MemoryBudget)->Self{Self{rate,channels,tag,budget,hist:tag.initial(),out:None,next:None,drain:false}}}
fn predictor(b:&[u8],ch:usize,tag:Tag,mut hist:History)->Result<(History,Vec<u8>)>{
 tag.samples(b.len(),ch)?;
 let mut raw=Vec::with_capacity(b.len()*2);
 if tag==Tag::Wide{
  for (i,&code) in b.iter().enumerate(){
   let delta=magnitude(code&127);let x=&mut hist[i%ch];
   *x=(*x+if code&128!=0{-delta}else{delta}).clamp(-32768,32767);
   raw.extend_from_slice(&(*x as i16).to_le_bytes());
  }
 }else{
  for (i,code) in b.iter().flat_map(|x|[*x>>4,*x&15]).enumerate(){
   let d=if code<8{NIBBLE[usize::from(code)]}else if tag==Tag::Legacy{-NIBBLE[usize::from(15-code)]}else{-NIBBLE[usize::from(code-8)]};
   let x=&mut hist[i%ch];*x=(*x+d).clamp(0,255);raw.push(*x as u8);
  }
 }
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("SOL decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);let n=self.tag.samples(b.len(),ch)?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("SOL packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("SOL PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("SOL clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("SOL clock overflow"))?;
  if b.len()*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("SOL PCM quota"))}
  let (hist,raw)=predictor(b,ch,self.tag,self.hist)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved},
   self.tag.sample(),SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.hist=hist;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.channels,self.tag,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch,tag)=probe(c).ok_or_else(||no("SOL profile required"))?;Ok(Box::new(Session::new(rate,ch,tag,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"sol_dpcm".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16,tag:Tag)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"sol_dpcm",StreamOptions{time_base:Some(clock(rate)),codec_tag:Some(tag as u32),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(tag.sample()),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,ch:usize,tag:Tag,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(tag.samples(bytes.len(),ch)? as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,tag:u32,pts:i64,packet_bytes:usize,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||!matches!(channels,1|2){return Err(no("SOL mono/stereo and fixed sample rates only"))}
 let tag=Tag::from_raw(tag).ok_or_else(||no("SOL tag 1/2/3 required"))?;
 let ch=channels as usize;if packet_bytes==0||packet_bytes>MAX_PACKET_BYTES||input.is_empty()||input.len()>MAX_FIXTURE_BYTES||(tag==Tag::Wide&&(packet_bytes%ch!=0||input.len()%ch!=0)){return Err(bad("SOL fixture exact whole interleaved channel samples required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels,tag)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("SOL fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("SOL decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 for b in input.chunks(packet_bytes){
  match dec.push(packet(&budget,rate,ch,tag,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("SOL unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("SOL missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  let n=tag.samples(b.len(),ch)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("SOL decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("SOL PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("SOL unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("SOL PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("SOL unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_and_reset() {
 let b=MemoryBudget::new(16);let i=MemoryBudget::new(1024);
 for tag in [Tag::Legacy,Tag::Modern,Tag::Wide]{
 let mut s=Session::new(22050,2,tag,b.clone());
 let dat=[0x01,0x23,0x45,0x67,0xfe,0xdc,0xba,0x98];let n=tag.samples(dat.len(),2).unwrap() as i64;
 let p=|t|packet(&i,22050,2,tag,t,&dat).unwrap();s.submit(&p(0)).unwrap();
 assert!(matches!(s.submit(&p(n)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(s.submit(&p(n)).is_err());drop(a);assert!(s.submit(&p(n+1)).is_err());s.submit(&p(n)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&p(100)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
 }
 #[test]fn all_tags_saturation_and_partition(){
 for tag in [Tag::Legacy,Tag::Modern,Tag::Wide]{
 assert!(probe(&config(22050,2,tag).unwrap()).is_some());assert!(probe(&config(22050,3,tag).unwrap()).is_none());
 assert!(predictor(&vec![0;4098],2,tag,tag.initial()).is_err());
 let dat=[0x7f,0xff,0x3f,0xbf,0x01,0x81,0x00,0x80];
 let (h,r)=predictor(&dat,2,tag,tag.initial()).unwrap();let (h0,mut p)=predictor(&dat[..2],2,tag,tag.initial()).unwrap();
 let (h1,p1)=predictor(&dat[2..],2,tag,h0).unwrap();p.extend(p1);assert_eq!((h,r),(h1,p));
 }
 assert!(predictor(&[0],2,Tag::Wide,[0;2]).is_err());
 let (_,r)=predictor(&[0x78,0x9f],1,Tag::Legacy,Tag::Legacy.initial()).unwrap();assert_eq!(r,[149,128,113,113]);
 let (_,r)=predictor(&[0x78,0x9f],1,Tag::Modern,Tag::Modern.initial()).unwrap();assert_eq!(r,[149,149,148,127]);
 let (_,r)=predictor(&[127,127,255,255,255,255],1,Tag::Wide,Tag::Wide.initial()).unwrap();let p:Vec<_>=r.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
 assert_eq!(p,[16384,32767,16383,-1,-16385,-32768]);
 }
}
