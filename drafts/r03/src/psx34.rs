//! Sony PlayStation ADPCM elementary 16-byte mono block; independent predictor history.
//! Accepts only normal flag-zero blocks, filters 0..4 and shifts 0..12.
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

const ID:&str="native.adpcm_psx.decode";
const MAX_BLOCKS:usize=2048;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}

fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked PSX rate")}
fn probe(c:&OpenConfig)->Option<u32>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="adpcm_psx"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|(1..=192000).contains(r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&a.channels==Some(1)&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some(r)
}
struct Session{rate:u32,budget:MemoryBudget,hist:[i64;2],out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,budget:MemoryBudget)->Self{Self{rate,budget,hist:[0;2],out:None,next:None,drain:false}}}
fn predictor(b:&[u8],mut hist:[i64;2])->Result<([i64;2],[u8;56])>{
 if b.len()!=16||b[1]!=0||b[0]>>4>4||b[0]&15>12{return Err(bad("PSX block unsupported geometry/flags"))}
 let (a,c)=[(0,0),(60,0),(115,-52),(98,-55),(122,-60)][usize::from(b[0]>>4)];
 let shift=b[0]&15;let mut raw=[0;56];
 for (i,d) in b[2..].iter().enumerate(){for (j,v) in [d&15,d>>4].into_iter().enumerate(){
  let delta=(i64::from((v as i8)<<4>>4)<<12)>>shift;
  let x=delta+(hist[0]*a+hist[1]*c)/64;
  // Do not silently clamp predictor history, but protect arithmetic and explicitly reject runaway input.
  if x.abs()>i64::from(i32::MAX)/256{return Err(bad("PSX predictor history exceeds bound"))}
  hist=[x,hist[0]];
  raw[4*i+2*j..4*i+2*j+2].copy_from_slice(&(x.clamp(-32768,32767) as i16).to_le_bytes());
 }}
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("PSX decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();if b.len()!=16{return Err(bad("PSX frame extent or prefix"))}
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("PSX packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("PSX PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(28,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("PSX clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(28).ok_or_else(||bad("PSX clock overflow"))?;
  if 56>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("PSX PCM quota"))}
  let (hist,raw)=predictor(b,self.hist)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:ChannelLayout::Mono,samples_per_channel:28,packing:PcmLayout::Interleaved},
   SampleId::S16Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.hist=hist;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.budget.clone());Ok(())}
}

struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(Session::new(probe(c).ok_or_else(||no("PSX profile required"))?,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"adpcm_psx".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"adpcm_psx",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(1),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(28,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !(1..=192000).contains(&rate)||channels!=1{return Err(no("PSX mono only"))}
 if input.is_empty()||input.len()%16!=0||input.len()/16>MAX_BLOCKS{return Err(bad("PSX fixture exact whole frames required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("PSX fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("PSX decode missing"))};
 let mut raw=Vec::new();
 for(i,b)in input.chunks_exact(16).enumerate(){
  let t=pts.checked_add(i as i64*28).ok_or_else(||bad("PSX PTS overflow"))?;
  match dec.push(packet(&budget,rate,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("PSX unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("PSX missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(28,clock(rate))){return Err(state("PSX decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("PSX PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("PSX unexpected output"))}
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("PSX unexpected drain"))}Ok(raw)
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_and_reset() {
 let b=MemoryBudget::new(56);let i=MemoryBudget::new(1024);let mut s=Session::new(22050,b.clone());
 let mut dat=[0;16];dat[0]=0x20;dat[2..].fill(0x87);
 let p=|t|packet(&i,22050,t,&dat).unwrap();s.submit(&p(0)).unwrap();
 assert!(matches!(s.submit(&p(28)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(s.submit(&p(28)).is_err());drop(a);assert!(s.submit(&p(29)).is_err());s.submit(&p(28)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&p(100)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
}
