//! Native bounded DVD LPCM 16/20/24-bit packed mono/stereo audio access units.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder,Encoder,PullOutcome,SubmitStatus,PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,EncodeFactory,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
use fm_core::stream::StreamOptions;

const DEC:&str="native.pcm_dvd.decode";const ENC:&str="native.pcm_dvd.encode";
pub const MAX_FIXTURE_BYTES:usize=256*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Spec{rate:u32,ch:u16,bytes:usize}
impl Spec{
 fn new(rate:u32,ch:u16,bits:u8)->Option<Self>{
  (matches!(rate,48000|96000)&&matches!(ch,1|2)&&matches!(bits,16|20|24)).then_some(Self{rate,ch,bytes:if bits==20{4}else{usize::from(bits/8)}})
 }
 fn sample(self)->SampleId{match self.bytes{2=>SampleId::S16Le,3=>SampleId::S24Le,4=>SampleId::S32Le,_=>unreachable!()}}
 fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
 fn clock(self)->TimeBase{TimeBase::new(1,self.rate).expect("checked LPCM rate")}
 fn pcm_len(self,n:usize)->usize{n*usize::from(self.ch)*self.bytes}
 fn wire_len(self,n:usize)->usize{if self.bytes==4{n*usize::from(self.ch)*5/2+3}else{self.pcm_len(n)+3}}
 fn valid_frames(self,n:usize)->bool{n>0&&n<=240&&(self.bytes==2||(n*usize::from(self.ch))%4==0)}
 fn count(self,b:&[u8])->Result<usize>{
  let stride=self.bytes*usize::from(self.ch);
  if b.is_empty()||b.len()%stride!=0{return Err(bad("DVD LPCM PCM geometry"))}
  let n=b.len()/stride;if !self.valid_frames(n){return Err(bad("DVD LPCM bounded aligned packet required"))}Ok(n)
 }
 fn header(self)->[u8;3]{
  [0x0c,(match self.bytes{2=>0,3=>0x80,4=>0x40,_=>unreachable!()})|(if self.rate==48000{0}else{0x10})|(self.ch as u8-1),0x80]
 }
 fn extent(self,b:&[u8])->Result<usize>{
  if b.len()<=3||b[..3]!=self.header(){return Err(bad("DVD LPCM canonical header required"))}
  if self.bytes==4{
   let len=b.len()-3;let stride=5*usize::from(self.ch);
   if len%stride!=0{return Err(bad("DVD LPCM 20-bit packed group required"))}
   let n=len/stride*2;
   if !self.valid_frames(n){return Err(bad("DVD LPCM bounded aligned packet required"))}Ok(n)
  }else{self.count(&b[3..])}
 }
 fn decode(self,b:&[u8])->Result<Vec<u8>>{
  let n=self.extent(b)?;let mut raw=Vec::with_capacity(self.pcm_len(n));
  if self.bytes==2{for p in b[3..].chunks_exact(2){raw.extend([p[1],p[0]]);}}
  else if self.bytes==3{let lanes=2*usize::from(self.ch);for g in b[3..].chunks_exact(lanes*3){for i in 0..lanes{raw.extend([g[2*lanes+i],g[2*i+1],g[2*i]]);}}}
  else{
   let lanes=2*usize::from(self.ch);
   for g in b[3..].chunks_exact(lanes*5/2){
    for i in 0..lanes{
     let msb=u16::from_be_bytes([g[2*i],g[2*i+1]]);
     let low=(g[2*lanes+i/2]>>if i%2==0{4}else{0})&15;
     // 20 bits stored left-aligned in the signed 32-bit lane, exactly as
     // the external decoded reference. No low bits are invented.
     let val=(u32::from(msb)<<16)|(u32::from(low)<<12);
     raw.extend(val.to_le_bytes());
    }
   }
  }
  Ok(raw)
 }
 fn encode(self,b:&[u8])->Result<Vec<u8>>{
  let n=self.count(b)?;let mut wire=Vec::with_capacity(self.wire_len(n));wire.extend(self.header());
  if self.bytes==2{for p in b.chunks_exact(2){wire.extend([p[1],p[0]]);}}
  else if self.bytes==3{let lanes=2*usize::from(self.ch);for g in b.chunks_exact(lanes*3){for i in 0..lanes{wire.extend([g[3*i+2],g[3*i+1]]);}for i in 0..lanes{wire.push(g[3*i]);}}}
  else{
   let lanes=2*usize::from(self.ch);
   for g in b.chunks_exact(lanes*4){
    for i in 0..lanes{
     if g[4*i]!=0||g[4*i+1]&15!=0{return Err(no("DVD LPCM 20-bit S32 low bits must be zero"))}
     wire.extend([g[4*i+3],g[4*i+2]]);
    }
    for i in (0..lanes).step_by(2){wire.push((g[4*i+1]&0xf0)|(g[4*(i+1)+1]>>4));}
   }
  }
  Ok(wire)
 }

}
fn profile(c:&OpenConfig,dir:Direction)->Option<Spec>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="pcm_dvd"||c.direction()!=dir||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
 let bits=match a.sample_id?{SampleId::S16Le=>16,SampleId::S24Le=>24,SampleId::S32Le=>20,_=>return None};
 let spec=Spec::new(a.sample_rate_hz?,a.channels?,bits)?;
 (p.coding==Default::default()&&s.time_base()==Some(spec.clock())&&a.packing==Some(SamplePacking::Interleaved)).then_some(spec)
}
type Next=Option<(StreamId,Epoch,i64)>;
fn timing(spec:Spec,n:usize,stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,duration:Option<Timestamp>,next:Next)->Result<(Timestamp,Next)>{
 let t=pts.ok_or_else(||bad("DVD LPCM PTS required"))?;
 let n=n as i64;
 if t.base()!=spec.clock()||duration!=Some(Timestamp::new(n,spec.clock()))||next.is_some_and(|x|x!=(stream,epoch,t.ticks())){return Err(bad("DVD LPCM clock/identity discontinuity requires reset"))}
 let end=t.ticks().checked_add(n).ok_or_else(||bad("DVD LPCM clock overflow"))?;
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
  if self.drain{return Err(state("DVD LPCM draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let s=self.spec;let n=s.extent(p.payload().as_slice())?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("DVD LPCM packet annotations"))}
  let(t,next)=timing(s,n,p.stream(),p.epoch(),p.pts(),p.duration(),self.next)?;
  if p.dts().is_some_and(|d|d!=t){return Err(bad("DVD LPCM DTS mismatch"))}
  if s.pcm_len(n)>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("DVD LPCM PCM quota"))}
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
impl CodecBackend<Frame,Packet> for Session<Packet>{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.drain{return Err(state("DVD LPCM draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let s=self.spec;let Frame::Audio(a)=f else{return Err(no("DVD LPCM audio required"))};let d=a.desc();let n=d.samples_per_channel;
  if d.rate!=s.rate||d.channels!=s.layout()||a.format()!=s.sample()||d.packing!=PcmLayout::Interleaved||!s.valid_frames(n){return Err(no("DVD LPCM PCM geometry"))}
  if !f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("DVD LPCM frame annotations"))}
  let(t,next)=timing(s,n,f.stream(),f.epoch(),f.pts(),f.duration(),self.next)?;
  if s.wire_len(n)>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("DVD LPCM packet quota"))}
  let wire=s.encode(a.bytes())?;
  self.out=Some(Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&wire)?,PacketHeader{pts:Some(t),dts:Some(t),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
  self.next=next;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(self.pull())}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.reset();Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if profile(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=profile(c,Direction::Decode).ok_or_else(||no("DVD LPCM profile required"))?;Ok(Box::new(Session::<Frame>::new(s,self.0.clone())))}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if profile(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let s=profile(c,Direction::Encode).ok_or_else(||no("DVD LPCM profile required"))?;Ok(Box::new(Session::<Packet>::new(s,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(DEC.into(),"pcm_dvd".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;
 b.register(Capability::new(ENC.into(),"pcm_dvd".into(),vec![],MediaKind::Audio,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(s:Spec,direction:Direction)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"pcm_dvd",StreamOptions{time_base:Some(s.clock()),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(s.rate),channels:Some(s.ch),sample_id:Some(s.sample()),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,s:Spec,t:i64,bytes:&[u8])->Result<Packet>{
 let n=s.extent(bytes)?;let pts=Some(Timestamp::new(t,s.clock()));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(n as i64,s.clock())),..Default::default()},Default::default())
}
fn frame(b:&MemoryBudget,s:Spec,t:i64,bytes:&[u8])->Result<Frame>{
 let n=s.count(bytes)?;
 Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(t,s.clock())),AudioDesc{rate:s.rate,channels:s.layout(),samples_per_channel:n,packing:PcmLayout::Interleaved},s.sample(),SharedBytes::copy_from_slice(b,bytes)?,FrameAnnotations::new(Some(Timestamp::new(n as i64,s.clock())),Default::default())?)?))
}
pub fn fixture(rate:u32,ch:u16,bits:u8,pts:i64,n:usize,input:&[u8],encode:bool)->Result<Vec<u8>>{
 let s=Spec::new(rate,ch,bits).ok_or_else(||no("DVD LPCM 16/20/24-bit mono/stereo supported rates only"))?;
 if !s.valid_frames(n){return Err(bad("DVD LPCM fixture packet frames"))}
 let len=if encode{s.pcm_len(n)}else{s.wire_len(n)};
 if input.is_empty()||input.len()>MAX_FIXTURE_BYTES||input.len()%len!=0{return Err(bad("DVD LPCM exact whole blocks required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(s,if encode{Direction::Encode}else{Direction::Decode})?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=if encode{ENC}else{DEC}{return Err(state("DVD LPCM wrong provider"))}
 let mut output=Vec::new();let mut t=pts;
 match chosen.open()?.instance{
 Instance::Encode(mut enc) if encode=>{
 for b in input.chunks_exact(len){
  match enc.push(frame(&budget,s,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("LPCM backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(p)=enc.pull()?else{return Err(state("LPCM missing packet"))};
  if p.pts()!=Some(Timestamp::new(t,s.clock()))||p.dts()!=p.pts()||p.duration()!=Some(Timestamp::new(n as i64,s.clock()))||p.payload().len()!=s.wire_len(n)||!p.flags().key||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0){return Err(state("LPCM packet contract"))}
  output.extend(p.payload().as_slice());if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("LPCM extra packet"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("LPCM PTS overflow"))?;
 }enc.finish()?;if !matches!(enc.pull()?,PullOutcome::Eof){return Err(state("LPCM drain"))}
 },
 Instance::Decode(mut dec) if !encode=>{
 for b in input.chunks_exact(len){
  match dec.push(packet(&budget,s,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("LPCM backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("LPCM missing frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,s.clock()))||f.duration()!=Some(Timestamp::new(n as i64,s.clock())){return Err(state("LPCM frame clock"))}
  let Frame::Audio(a)=f else{return Err(state("LPCM missing PCM"))};output.extend(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("LPCM extra frame"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("LPCM PTS overflow"))?;
 }dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("LPCM drain"))}
 },_=>return Err(state("LPCM wrong instance"))
 }Ok(output)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn headers_width_and_roundtrip(){
 for r in [48000,96000]{for ch in [1,2]{for bits in [16,24]{
 let s=Spec::new(r,ch,bits).unwrap();
 for n in [4,8,240]{let b=(0..s.pcm_len(n)).map(|x|x as u8).collect::<Vec<_>>();let w=s.encode(&b).unwrap();
 assert_eq!(s.decode(&w).unwrap(),b);assert!(s.decode(&w[..w.len()-1]).is_err());let mut w=w;w[2]|=1;assert!(s.decode(&w).is_err());}
 }}}
 let s=Spec::new(48000,1,24).unwrap();let b=[0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc];
 assert_eq!(s.encode(&b).unwrap(),[0x0c,0x80,0x80,0x33,0x22,0x66,0x55,0x11,0x44,0x99,0x88,0xcc,0xbb,0x77,0xaa]);assert!(s.encode(&b[..9]).is_err());
 }
 #[test]fn exact_20_bit_alignment_and_wire(){
 for r in [48000,96000]{for ch in [1,2]{
 let s=Spec::new(r,ch,20).unwrap();let vals=[-524288i32,-1,0,524287];
 let b=(0..4*usize::from(ch)).flat_map(|i|(vals[i%4]<<12).to_le_bytes()).collect::<Vec<_>>();
 let w=s.encode(&b).unwrap();assert_eq!(s.decode(&w).unwrap(),b);assert_eq!(w[1]&0xc0,0x40);assert_eq!(w.len(),s.wire_len(4));
 let mut low=b.clone();low[0]=1;assert!(s.encode(&low).is_err());let mut low=b.clone();low[1]|=1;assert!(s.encode(&low).is_err());
 assert!(s.decode(&w[..w.len()-1]).is_err());assert!(s.encode(&b[..b.len()-4]).is_err());
 }}
 let s=Spec::new(48000,1,20).unwrap();let b=[0,0,0,128,0,240,255,255,0,0,0,0,0,240,255,127];
 assert_eq!(s.encode(&b).unwrap(),[0x0c,0x40,0x80,0x80,0,0xff,0xff,0x0f,0,0,0x7f,0xff,0x0f]);
 }
 #[test]fn pressure_quota_and_reset(){
 let s=Spec::new(48000,1,16).unwrap();let b=MemoryBudget::new(4096);
 let mut e=Session::<Packet>::new(s,MemoryBudget::new(s.wire_len(4)));let data=vec![5;s.pcm_len(4)];let f=|t|frame(&b,s,t,&data).unwrap();
 e.submit(&f(0)).unwrap();assert!(matches!(e.submit(&f(4)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};let w=p.payload().as_slice().to_vec();assert!(e.submit(&f(4)).is_err());drop(p);assert!(e.submit(&f(5)).is_err());e.submit(&f(4)).unwrap();
 e.discard(Epoch(1)).unwrap();e.submit(&f(99)).unwrap();let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert_eq!(p.payload().as_slice(),w);
 let mut d=Session::<Frame>::new(s,MemoryBudget::new(s.pcm_len(4)));let p=|t|packet(&b,s,t,&w).unwrap();d.submit(&p(0)).unwrap();assert!(matches!(d.submit(&p(4)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!()};assert_eq!(a.bytes(),data);assert!(d.submit(&p(4)).is_err());drop(a);d.submit(&p(4)).unwrap();
 }
}
