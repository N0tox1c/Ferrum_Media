//! EA R1/R2/R3 bounded packet decode, canonical channel offsets and 28-sample
//! predictor groups; R1 anchor, R2/R3 persistent. No PCM escape, container, or encoder.
//! Independently derived from actual FFmpeg 9.1 oracle behavior.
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

const MAX_PACKET:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
const MAX_GROUPS:usize=272;
const COEFF:[(i32,i32);4]=[(0,0),(240,0),(460,-208),(392,-220)];
#[derive(Clone,Copy,Debug,Eq,PartialEq)]enum Wire{R1,R2,R3}
impl Wire{fn from(k:u8)->Option<Self>{match k{1=>Some(Self::R1),2=>Some(Self::R2),3=>Some(Self::R3),_=>None}}
 fn codec(self)->&'static str{match self{Self::R1=>"adpcm_ea_r1",Self::R2=>"adpcm_ea_r2",Self::R3=>"adpcm_ea_r3"}}
 fn id(self)->String{format!("native.{}.decode",self.codec())}
 fn anchor(self)->usize{if self==Self::R1{4}else{0}}
 fn u32(self,b:&[u8])->u32{let v=[b[0],b[1],b[2],b[3]];if self==Self::R3{u32::from_be_bytes(v)}else{u32::from_le_bytes(v)}}
}
type History=[(i32,i32);2];
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,8000|16000|22050|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked EA R rate")}
fn probe(c:&OpenConfig,wire:Wire)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!=wire.codec()||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&matches!(a.channels,Some(1|2))&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,wire:Wire,hist:History,budget:MemoryBudget,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,wire:Wire,budget:MemoryBudget)->Self{Self{rate,channels,wire,hist:Default::default(),budget,out:None,next:None,drain:false}}}
struct Geometry{n:usize,base:usize,lane:usize}
fn geometry(b:&[u8],ch:usize,wire:Wire)->Result<Geometry>{
 if !matches!(ch,1|2)||b.len()>MAX_PACKET{return Err(bad("EA R packet bounds"))}
 let base=4*(1+ch);
 if b.len()<base{return Err(bad("EA R offset table truncated"))}
 let n=wire.u32(b) as usize;
 if n==0||n%28!=0||n/28>MAX_GROUPS{return Err(bad("EA R sample count"))}
 let lane=wire.anchor()+n/28*15;
 let extent=base+lane*ch;
 // Only exact canonical lane runs, optionally filled to the bounded
 // 4096-byte carrier extent with less than one additional group of zeros.
 if b.len()<extent||!(b.len()==extent||(b.len()==MAX_PACKET&&b.len()-extent<15*ch&&b[extent..].iter().all(|&x|x==0))){return Err(bad("EA R packet extent/padding"))}
 for i in 0..ch{
  if wire.u32(&b[4+4*i..])as usize!=i*lane{return Err(bad("EA R noncanonical channel offset"))}
  let plane=&b[base+i*lane+wire.anchor()..base+(i+1)*lane];
  if plane.chunks_exact(15).any(|g|g[0]>>4>3){return Err(no("EA R unsupported predictor or PCM escape"))}
 }
 Ok(Geometry{n,base,lane})
}
fn predictor(b:&[u8],ch:usize,wire:Wire,mut hist:History)->Result<(History,Vec<u8>)>{
 let g=geometry(b,ch,wire)?;
 let mut raw=vec![0;g.n*ch*2];
 for (lane,p) in b[g.base..g.base+g.lane*ch].chunks_exact(g.lane).enumerate(){
  let (mut prev,mut older)=hist[lane];
  if wire==Wire::R1{
   prev=i32::from(i16::from_le_bytes([p[0],p[1]]));older=i32::from(i16::from_le_bytes([p[2],p[3]]));
  }
  for (block,v) in p[wire.anchor()..].chunks_exact(15).enumerate(){
   let (a,c)=COEFF[usize::from(v[0]>>4)];let shift=v[0]&15;
   for (i,d) in v[1..].iter().enumerate(){
    for (j,code) in [d>>4,d&15].into_iter().enumerate(){
     let delta=i32::from((code as i8)<<4>>4)<<(20-shift);
     let sample=((prev*a+older*c+delta)>>8).clamp(-32768,32767);
     older=prev;prev=sample;
     let at=((block*28+i*2+j)*ch+lane)*2;
     raw[at..at+2].copy_from_slice(&(sample as i16).to_le_bytes());
    }
   }
  }
  hist[lane]=(prev,older);
 }
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("EA R decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);let n=geometry(b,ch,self.wire)?.n;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("EA R packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("EA R PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("EA R clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("EA R clock overflow"))?;
  if n*ch*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("EA R PCM quota"))}
  let (hist,raw)=predictor(b,ch,self.wire,self.hist)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::S16Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.hist=hist;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.channels,self.wire,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget,Wire);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c,self.1).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=probe(c,self.1).ok_or_else(||no("EA R profile required"))?;Ok(Box::new(Session::new(rate,ch,self.1,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 for wire in [Wire::R1,Wire::R2,Wire::R3]{b.register(Capability::new(wire.id(),wire.codec().into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone(),wire))))?;}Ok(())
}
fn config(rate:u32,ch:u16,wire:Wire)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,wire.codec(),StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,n:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(n as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(mode:u8,rate:u32,channels:u16,pts:i64,packet_bytes:usize,input:&[u8])->Result<Vec<u8>>{
 let wire=Wire::from(mode).ok_or_else(||no("EA R mode"))?;
 if !admitted_rate(rate)||!matches!(channels,1|2){return Err(no("EA R mono/stereo and fixed sample rates only"))}
 let ch=channels as usize;if packet_bytes==0||packet_bytes>MAX_PACKET||input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("EA R fixture packet bound"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels,wire)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=wire.id(){return Err(state("EA R fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("EA R decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 for b in input.chunks(packet_bytes){
  let n=geometry(b,ch,wire)?.n;
  match dec.push(packet(&budget,rate,n,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("EA R unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("EA R missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("EA R decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("EA R PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("EA R unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("EA R PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("EA R unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn mono(w:Wire,filter:u8,fill:u8)->Vec<u8>{
  let mut b=if w==Wire::R3{28u32.to_be_bytes().to_vec()}else{28u32.to_le_bytes().to_vec()};
  b.extend([0;4]);b.extend(vec![0;w.anchor()]);b.push(filter);b.extend([fill;14]);b
 }
 #[test]fn pressure_and_reset() {
 let b=MemoryBudget::new(56);let i=MemoryBudget::new(1024);let mut s=Session::new(32000,1,Wire::R2,b.clone());
 let dat=mono(Wire::R2,0,0x77);let next=mono(Wire::R2,0x10,0);
 let p=|t,bytes:&[u8]|packet(&i,32000,28,t,bytes).unwrap();s.submit(&p(0,&dat)).unwrap();
 assert!(matches!(s.submit(&p(28,&next)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(s.submit(&p(28,&next)).is_err());drop(a);assert!(s.submit(&p(29,&next)).is_err());assert!(s.submit(&p(28,&next[..next.len()-1])).is_err());
 s.submit(&p(28,&next)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(&q.bytes()[0..2],&26880i16.to_le_bytes());drop(q);
 s.discard(Epoch(1)).unwrap();s.submit(&p(100,&dat)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
 #[test]fn geometry_and_known_samples(){
 for wire in [Wire::R1,Wire::R2,Wire::R3]{
 assert!(probe(&config(32000,1,wire).unwrap(),wire).is_some());assert!(probe(&config(32000,3,wire).unwrap(),wire).is_none());
 let dat=mono(wire,0,0x77);let (h,r)=predictor(&dat,1,wire,Default::default()).unwrap();assert_eq!(r,[28672i16.to_le_bytes();28].concat());
 let (_,q)=predictor(&mono(wire,0x10,0),1,wire,h).unwrap();assert_eq!(&q[0..2],&(if wire==Wire::R1{0i16}else{26880i16}).to_le_bytes());
 assert!(predictor(&mono(wire,0xee,0),1,wire,Default::default()).is_err());assert!(predictor(&dat[..dat.len()-1],1,wire,Default::default()).is_err());
 }
 }
}
