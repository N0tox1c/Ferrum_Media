//! Native bounded Blu-ray LPCM 16/24-bit packed canonical mono/stereo/surround audio access units.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder,Encoder,PullOutcome,SubmitStatus,PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,Speaker,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::{AudioParams,CodecParams,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,EncodeFactory,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
use fm_core::stream::StreamOptions;

const DEC:&str="native.pcm_bluray.decode";const ENC:&str="native.pcm_bluray.encode";
pub const MAX_FIXTURE_BYTES:usize=256*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Spec{rate:u32,ch:u16,bytes:usize}
impl Spec{
 fn new(rate:u32,ch:u16,bits:u8)->Option<Self>{
  (matches!(rate,48000|96000|192000)&&(1..=8).contains(&ch)&&matches!(bits,16|24)&&!(ch==8&&bits==24)).then_some(Self{rate,ch,bytes:usize::from(bits/8)})
 }
 fn sample(self)->SampleId{if self.bytes==2{SampleId::S16Le}else{SampleId::S24Le}}
 fn layout(self)->ChannelLayout{
  use Speaker::*;
  let positions:&[Speaker]=match self.ch{
   1=>&[FrontCenter],2=>&[FrontLeft,FrontRight],
   3=>&[FrontLeft,FrontRight,FrontCenter],
   4=>&[FrontLeft,FrontRight,FrontCenter,BackCenter],
   5=>&[FrontLeft,FrontRight,FrontCenter,SideLeft,SideRight],
   6=>&[FrontLeft,FrontRight,FrontCenter,LowFrequency,SideLeft,SideRight],
   7=>&[FrontLeft,FrontRight,FrontCenter,BackLeft,BackRight,SideLeft,SideRight],
   8=>&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackLeft,BackRight,SideLeft,SideRight],
   _=>unreachable!()};
  ChannelLayout::ordered(positions).expect("canonical Blu-ray LPCM layout")
 }
 fn coding(self)->CodingHints{
  let name=match self.ch{1|2=>return CodingHints::default(),3=>"3.0",4=>"4.0",5=>"5.0-side",6=>"5.1-side",7=>"7.0",8=>"7.1",_=>unreachable!()};
  CodingHints{profile:Some(ProfileId::Named(name.into())),..Default::default()}
 }
 fn slots(self)->usize{(usize::from(self.ch)+1)&!1}
 fn map(self)->&'static [usize]{
  // Wire index -> canonical PCM lane. LFE trails other channels on 5.1/7.1;
  // the side/back order on seven and eight channels is explicit.
  match self.ch{1=>&[0],2=>&[0,1],3=>&[0,1,2],4=>&[0,1,2,3],5=>&[0,1,2,3,4],
   6=>&[0,1,2,4,5,3],7=>&[0,1,2,5,3,4,6],8=>&[0,1,2,6,4,5,7,3],_=>unreachable!()}
 }
 fn clock(self)->TimeBase{TimeBase::new(1,self.rate).expect("checked LPCM rate")}
 fn frames(self)->usize{self.bytes*120}
 fn pcm_len(self)->usize{self.frames()*usize::from(self.ch)*self.bytes}
 fn wire_len(self)->usize{self.frames()*self.slots()*self.bytes+4}
 fn header(self)->[u8;4]{
  let size=((self.wire_len()-4) as u16).to_be_bytes();
  let rate=match self.rate{48000=>1,96000=>4,192000=>5,_=>unreachable!()};
  let assign=match self.ch{1=>1,2=>3,3=>4,4=>6,5=>8,6=>9,7=>10,8=>11,_=>unreachable!()};
  [size[0],size[1],assign<<4|rate,if self.bytes==2{0x40}else{0xc0}]
 }
 fn decode(self,b:&[u8])->Result<Vec<u8>>{
  if b.len()!=self.wire_len()||b[..4]!=self.header(){return Err(bad("Blu-ray LPCM exact header/full block required"))}
  let mut raw=Vec::with_capacity(self.pcm_len());
  for frame in b[4..].chunks_exact(self.bytes*self.slots()){
   for canonical in 0..usize::from(self.ch){
    let wire=self.map().iter().position(|&x|x==canonical).expect("complete canonical map");
    raw.extend(frame[wire*self.bytes..(wire+1)*self.bytes].iter().rev());
   }
   if frame[usize::from(self.ch)*self.bytes..].iter().any(|&v|v!=0){return Err(no("Blu-ray LPCM padding lane must be zero"))}
  }Ok(raw)
 }
 fn encode(self,b:&[u8])->Result<Vec<u8>>{
  if b.len()!=self.pcm_len(){return Err(bad("Blu-ray LPCM exact full PCM block required"))}
  let mut wire=Vec::with_capacity(self.wire_len());wire.extend(self.header());
  for frame in b.chunks_exact(usize::from(self.ch)*self.bytes){
   for &lane in self.map(){wire.extend(frame[lane*self.bytes..(lane+1)*self.bytes].iter().rev());}
   if self.ch%2==1{wire.resize(wire.len()+self.bytes,0);}
  }Ok(wire)
 }
}
fn profile(c:&OpenConfig,dir:Direction)->Option<Spec>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="pcm_bluray"||c.direction()!=dir||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
 let bits=match a.sample_id?{SampleId::S16Le=>16,SampleId::S24Le=>24,_=>return None};
 let spec=Spec::new(a.sample_rate_hz?,a.channels?,bits)?;
 (p.coding==spec.coding()&&s.time_base()==Some(spec.clock())&&a.packing==Some(SamplePacking::Interleaved)).then_some(spec)
}
type Next=Option<(StreamId,Epoch,i64)>;
fn timing(spec:Spec,stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,duration:Option<Timestamp>,next:Next)->Result<(Timestamp,Next)>{
 let t=pts.ok_or_else(||bad("Blu-ray LPCM PTS required"))?;
 let n=spec.frames() as i64;
 if t.base()!=spec.clock()||duration!=Some(Timestamp::new(n,spec.clock()))||next.is_some_and(|x|x!=(stream,epoch,t.ticks())){return Err(bad("Blu-ray LPCM clock/identity discontinuity requires reset"))}
 let end=t.ticks().checked_add(n).ok_or_else(||bad("Blu-ray LPCM clock overflow"))?;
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
  if self.drain{return Err(state("Blu-ray LPCM draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let s=self.spec;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("Blu-ray LPCM packet annotations"))}
  let(t,next)=timing(s,p.stream(),p.epoch(),p.pts(),p.duration(),self.next)?;
  if p.dts().is_some_and(|d|d!=t){return Err(bad("Blu-ray LPCM DTS mismatch"))}
  if s.pcm_len()>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("Blu-ray LPCM PCM quota"))}
  let raw=s.decode(p.payload().as_slice())?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(t),
   AudioDesc{rate:s.rate,channels:s.layout(),samples_per_channel:s.frames(),packing:PcmLayout::Interleaved},s.sample(),
   SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.next=next;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(self.pull())}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.reset();Ok(())}
}
impl CodecBackend<Frame,Packet> for Session<Packet>{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.drain{return Err(state("Blu-ray LPCM draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let s=self.spec;let Frame::Audio(a)=f else{return Err(no("Blu-ray LPCM audio required"))};let d=a.desc();
  if d.rate!=s.rate||d.channels!=s.layout()||a.format()!=s.sample()||d.packing!=PcmLayout::Interleaved||d.samples_per_channel!=s.frames(){return Err(no("Blu-ray LPCM PCM geometry"))}
  if !f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("Blu-ray LPCM frame annotations"))}
  let(t,next)=timing(s,f.stream(),f.epoch(),f.pts(),f.duration(),self.next)?;
  if s.wire_len()>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("Blu-ray LPCM packet quota"))}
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
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=profile(c,Direction::Decode).ok_or_else(||no("Blu-ray LPCM profile required"))?;Ok(Box::new(Session::<Frame>::new(s,self.0.clone())))}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if profile(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let s=profile(c,Direction::Encode).ok_or_else(||no("Blu-ray LPCM profile required"))?;Ok(Box::new(Session::<Packet>::new(s,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(DEC.into(),"pcm_bluray".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;
 b.register(Capability::new(ENC.into(),"pcm_bluray".into(),vec![],MediaKind::Audio,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(s:Spec,direction:Direction)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"pcm_bluray",StreamOptions{time_base:Some(s.clock()),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(s.rate),channels:Some(s.ch),sample_id:Some(s.sample()),packing:Some(SamplePacking::Interleaved)}),coding:s.coding()}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,s:Spec,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,s.clock()));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(s.frames() as i64,s.clock())),..Default::default()},Default::default())
}
fn frame(b:&MemoryBudget,s:Spec,t:i64,bytes:&[u8])->Result<Frame>{
 Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(t,s.clock())),AudioDesc{rate:s.rate,channels:s.layout(),samples_per_channel:s.frames(),packing:PcmLayout::Interleaved},s.sample(),SharedBytes::copy_from_slice(b,bytes)?,FrameAnnotations::new(Some(Timestamp::new(s.frames() as i64,s.clock())),Default::default())?)?))
}
pub fn fixture(rate:u32,ch:u16,bits:u8,pts:i64,input:&[u8],encode:bool)->Result<Vec<u8>>{
 let s=Spec::new(rate,ch,bits).ok_or_else(||no("Blu-ray LPCM 16/24-bit canonical layout supported rates only (7.1/24 excluded)"))?;
 let len=if encode{s.pcm_len()}else{s.wire_len()};
 if input.is_empty()||input.len()>MAX_FIXTURE_BYTES||input.len()%len!=0{return Err(bad("Blu-ray LPCM exact whole blocks required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(s,if encode{Direction::Encode}else{Direction::Decode})?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=if encode{ENC}else{DEC}{return Err(state("Blu-ray LPCM wrong provider"))}
 let mut output=Vec::new();let mut t=pts;
 match chosen.open()?.instance{
 Instance::Encode(mut enc) if encode=>{
 for b in input.chunks_exact(len){
  match enc.push(frame(&budget,s,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("LPCM backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(p)=enc.pull()?else{return Err(state("LPCM missing packet"))};
  if p.pts()!=Some(Timestamp::new(t,s.clock()))||p.dts()!=p.pts()||p.duration()!=Some(Timestamp::new(s.frames() as i64,s.clock()))||p.payload().len()!=s.wire_len()||!p.flags().key||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0){return Err(state("LPCM packet contract"))}
  output.extend(p.payload().as_slice());if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("LPCM extra packet"))}
  t=t.checked_add(s.frames() as i64).ok_or_else(||bad("LPCM PTS overflow"))?;
 }enc.finish()?;if !matches!(enc.pull()?,PullOutcome::Eof){return Err(state("LPCM drain"))}
 },
 Instance::Decode(mut dec) if !encode=>{
 for b in input.chunks_exact(len){
  match dec.push(packet(&budget,s,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("LPCM backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("LPCM missing frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,s.clock()))||f.duration()!=Some(Timestamp::new(s.frames() as i64,s.clock())){return Err(state("LPCM frame clock"))}
  let Frame::Audio(a)=f else{return Err(state("LPCM missing PCM"))};output.extend(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("LPCM extra frame"))}
  t=t.checked_add(s.frames() as i64).ok_or_else(||bad("LPCM PTS overflow"))?;
 }dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("LPCM drain"))}
 },_=>return Err(state("LPCM wrong instance"))
 }Ok(output)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn headers_mono_pad_and_roundtrip(){
 for r in [48000,96000,192000]{for ch in [1,2]{for bits in [16,24]{
 let s=Spec::new(r,ch,bits).unwrap();let b=(0..s.pcm_len()).map(|x|x as u8).collect::<Vec<_>>();let w=s.encode(&b).unwrap();
 assert_eq!(s.decode(&w).unwrap(),b);assert!(s.decode(&w[..w.len()-1]).is_err());let mut w=w;w[3]|=1;assert!(s.decode(&w).is_err());
 if ch==1{let mut w=s.encode(&b).unwrap();w[4+s.bytes]=1;assert!(s.decode(&w).is_err());}
 }}}
 }
 #[test]fn canonical_surround_map_and_layout(){
 use Speaker::*;
 for r in [48000,96000,192000]{for ch in 3..=8{for bits in [16,24]{
 if ch==8&&bits==24{assert!(Spec::new(r,ch,bits).is_none());continue;}
 let s=Spec::new(r,ch,bits).unwrap();let b=(0..s.pcm_len()).map(|x|x as u8).collect::<Vec<_>>();let w=s.encode(&b).unwrap();
 assert_eq!(s.decode(&w).unwrap(),b);assert_eq!(s.layout().channels(),ch as usize);assert!(profile(&config(s,Direction::Encode).unwrap(),Direction::Encode).is_some());
 if ch%2==1{let mut w=w;w[4+usize::from(ch)*s.bytes]=1;assert!(s.decode(&w).is_err());}
 }}}
 let s=Spec::new(48000,6,16).unwrap();let mut b=vec![0;s.pcm_len()];
 for i in 0..6{b[2*i]=i as u8+1;}
 let w=s.encode(&b).unwrap();assert_eq!(&w[..16],&[0x0b,0x40,0x91,0x40,0,1,0,2,0,3,0,5,0,6,0,4]);
 assert_eq!(s.layout().positions(),&[FrontLeft,FrontRight,FrontCenter,LowFrequency,SideLeft,SideRight]);
 }
 #[test]fn pressure_quota_and_reset(){
 let s=Spec::new(48000,1,16).unwrap();let b=MemoryBudget::new(4096);
 let mut e=Session::<Packet>::new(s,MemoryBudget::new(s.wire_len()));let data=vec![5;s.pcm_len()];let f=|t|frame(&b,s,t,&data).unwrap();
 e.submit(&f(0)).unwrap();assert!(matches!(e.submit(&f(240)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};let w=p.payload().as_slice().to_vec();assert!(e.submit(&f(240)).is_err());drop(p);assert!(e.submit(&f(241)).is_err());e.submit(&f(240)).unwrap();
 e.discard(Epoch(1)).unwrap();e.submit(&f(99)).unwrap();let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert_eq!(p.payload().as_slice(),w);
 let mut d=Session::<Frame>::new(s,MemoryBudget::new(s.pcm_len()));let p=|t|packet(&b,s,t,&w).unwrap();d.submit(&p(0)).unwrap();assert!(matches!(d.submit(&p(240)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!()};assert_eq!(a.bytes(),data);assert!(d.submit(&p(240)).is_err());drop(a);d.submit(&p(240)).unwrap();
 }
}
