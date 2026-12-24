//! Sony PlayStation ADPCM mono encoder: 28 signed PCM samples per coded
//! 16-byte flag-zero block. Exhaustive block filter/scale choice by clipped
//! output squared error; nearest residual quantizer, persistent un-clipped
//! predictor history. No loop control, VAG container or partial blocks.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Encoder, PullOutcome, SubmitStatus, PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,EncodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use fm_core::stream::StreamOptions;

const ID:&str="native.adpcm_psx.encode";
const MAX_BLOCKS:usize=2048;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}

fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked PSX rate")}
fn probe(c:&OpenConfig)->Option<u32>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="adpcm_psx"||c.direction()!=Direction::Encode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|(1..=192000).contains(r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&a.channels==Some(1)&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some(r)
}
struct Session{rate:u32,budget:MemoryBudget,hist:[i64;2],out:Option<Packet>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,budget:MemoryBudget)->Self{Self{rate,budget,hist:[0;2],out:None,next:None,drain:false}}}

/// Search the thirteen scales and five conventional predictor filters.
/// Reconstruction uses the same fixed-point arithmetic and bounded un-clipped
/// history as the admitted native decoder; minimum per-block squared error.
fn encode_block(pcm:&[i16;28],hist:[i64;2])->Result<([i64;2],[u8;16])>{
 let mut best:Option<(u64,u64,[i64;2],[u8;16])>=None;
 for (f,(a,c)) in [(0,0),(60,0),(115,-52),(98,-55),(122,-60)].into_iter().enumerate(){
  for shift in 0..=12u8 {
   let step=4096i64>>shift;
   let mut h=hist;let mut wire=[0u8;16];wire[0]=(f as u8)*16+shift;
   let(mut squared,mut peak)=(0u64,0u64);
   for (i,&sample) in pcm.iter().enumerate(){
    let pred=(h[0]*a+h[1]*c)/64;let r=i64::from(sample)-pred;
    let q=r.div_euclid(step);let low=q.clamp(-8,7);let high=(q+1).clamp(-8,7);
    let loss=|k:i64| (i64::from(sample)-(pred+k*step).clamp(-32768,32767)).unsigned_abs();
    let code=if (loss(high),high.abs())<(loss(low),low.abs()){high}else{low};
    let x=pred+code*step;let err=loss(code);if x.abs()>i64::from(i32::MAX)/256||err>4095 {squared=u64::MAX;break}
    h=[x,h[0]];wire[2+i/2]|=((code as u8)&15)<<(4*(i%2));
    squared+=err*err;peak=peak.max(err);
   }
   if squared!=u64::MAX&&best.as_ref().is_none_or(|(ss,pp,_,_)|(squared,peak)<(*ss,*pp)){
    best=Some((squared,peak,h,wire));
   }
  }
 }
 best.map(|(_,_,h,w)|(h,w)).ok_or_else(||state("PSX encoder found no bounded filter"))
}
impl CodecBackend<Frame,Packet> for Session{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.drain{return Err(state("PSX encoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let Frame::Audio(a)=f else{return Err(no("PSX host audio required"))};
  let d=a.desc();
  if d.rate!=self.rate||d.channels!=ChannelLayout::Mono||d.samples_per_channel!=28||d.packing!=PcmLayout::Interleaved||a.format()!=SampleId::S16Le||a.bytes().len()!=56{return Err(no("PSX PCM geometry"))}
  if !f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("PSX frame annotations"))}
  let pts=f.pts().ok_or_else(||bad("PSX PTS required"))?;
  if pts.base()!=clock(self.rate)||f.duration()!=Some(Timestamp::new(28,clock(self.rate)))||self.next.is_some_and(|x|x!=(f.stream(),f.epoch(),pts.ticks())){return Err(bad("PSX clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(28).ok_or_else(||bad("PSX clock overflow"))?;
  if 16>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("PSX packet quota"))}
  let pcm=std::array::from_fn(|i|i16::from_le_bytes([a.bytes()[2*i],a.bytes()[2*i+1]]));
  let(hist,wire)=encode_block(&pcm,self.hist)?;
  self.out=Some(Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&wire)?,
   PacketHeader{pts:Some(pts),dts:Some(pts),duration:f.duration(),flags:PacketFlags{key:self.next.is_none(),..Default::default()},..Default::default()},Default::default())?);
  self.hist=hist;self.next=Some((f.stream(),f.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(Session::new(probe(c).ok_or_else(||no("PSX profile required"))?,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"adpcm_psx".into(),vec![],MediaKind::Audio,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"adpcm_psx",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(1),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)
}

fn frame(b:&MemoryBudget,rate:u32,t:i64,bytes:&[u8])->Result<Frame>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),pts,
  AudioDesc{rate,channels:ChannelLayout::Mono,samples_per_channel:28,packing:PcmLayout::Interleaved},
  SampleId::S16Le,SharedBytes::copy_from_slice(b,bytes)?,FrameAnnotations::new(Some(Timestamp::new(28,clock(rate))),Default::default())?)?))
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !(1..=192000).contains(&rate)||channels!=1{return Err(no("PSX mono only"))}
 if input.is_empty()||input.len()%56!=0||input.len()/56>MAX_BLOCKS{return Err(bad("PSX fixture exact whole frames required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("PSX fixture wrong provider"))}
 let Instance::Encode(mut enc)=chosen.open()?.instance else{return Err(state("PSX encoder missing"))};
 let mut raw=Vec::new();
 for(i,b)in input.chunks_exact(56).enumerate(){
  let t=pts.checked_add(i as i64*28).ok_or_else(||bad("PSX PTS overflow"))?;
  match enc.push(frame(&budget,rate,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("PSX unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(pkt)=enc.pull()?else{return Err(state("PSX missing coded packet"))};
  if pkt.pts()!=Some(Timestamp::new(t,clock(rate)))||pkt.dts()!=pkt.pts()||pkt.duration()!=Some(Timestamp::new(28,clock(rate)))||pkt.stream()!=StreamId(0)||pkt.epoch()!=Epoch(0)||pkt.flags().key!=(i==0)||pkt.payload().len()!=16{return Err(state("PSX coded packet contract mismatch"))}
  raw.extend_from_slice(pkt.payload().as_slice());
  if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("PSX unexpected output"))}
 }
 enc.finish()?;if !matches!(enc.pull()?,PullOutcome::Eof){return Err(state("PSX unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_quota_and_reset(){
 let b=MemoryBudget::new(16);let i=MemoryBudget::new(1024);let mut s=Session::new(22050,b.clone());
 let dat:Vec<_>=(0..28).flat_map(|x|((x*2178-32760)as i16).to_le_bytes()).collect();
 let p=|t|frame(&i,22050,t,&dat).unwrap();s.submit(&p(0)).unwrap();
 assert!(matches!(s.submit(&p(28)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(pkt)=s.receive().unwrap()else{panic!()};let first=pkt.payload().as_slice().to_vec();
 assert!(s.submit(&p(28)).is_err());drop(pkt);assert!(s.submit(&p(29)).is_err());s.submit(&p(28)).unwrap();
 let PullOutcome::Item(pkt)=s.receive().unwrap()else{panic!()};drop(pkt);
 s.finish().unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
 s.discard(Epoch(1)).unwrap();s.submit(&p(100)).unwrap();let PullOutcome::Item(q)=s.receive().unwrap()else{panic!()};assert_eq!(q.payload().as_slice(),first);
 }
 #[test]fn exact_zero_and_error_bound(){
 let (h,b)=encode_block(&[0;28],[0;2]).unwrap();assert_eq!(h,[0;2]);assert_eq!(b,[0;16]);
 let v=[i16::MAX;28];let(_,b)=encode_block(&v,[0;2]).unwrap();assert_eq!(b[1],0);assert!(b[0]>>4<=4);assert!(b[0]&15<=12);
 }
}
