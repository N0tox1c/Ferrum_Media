//! GSM Full Rate independent libgsm-compatible arithmetic. NOT FFmpeg internal
//! GSM arithmetic parity: the latter diverges on full-scale noise.
//! Raw 33-byte 0xD speech frames, no GSM-MS, DTX or homing special handling.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder, PullOutcome, SubmitStatus, PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::{AudioParams,CodecParams,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::stream::StreamOptions;
use oxideav_gsm::{DecoderState,UnpackedFrame};
const ID:&str="rust.oxideav-gsm.gsm.libgsm-compatible.decode";
const PROFILE:&str="libgsm-compatible";
const MAX_FRAMES:usize=2048;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn clock()->TimeBase{TimeBase::new(1,8000).expect("fixed GSM clock")}
fn probe(c:&OpenConfig)->bool{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="gsm"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty()||s.time_base()!=Some(clock()){return false}
 let Some(p)=s.params() else{return false};let MediaParams::Audio(a)=&p.media else{return false};
 matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE)&&p.coding.level.is_none()&&p.coding.bitrate_bps.is_none()
 &&a.sample_rate_hz==Some(8000)&&a.channels==Some(1)&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)
}
struct Session{budget:MemoryBudget,d:DecoderState,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(budget:MemoryBudget)->Self{Self{budget,d:DecoderState::new(),out:None,next:None,drain:false}}}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("GSM decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();if b.len()!=33||b[0]>>4!=13{return Err(bad("GSM frame extent or prefix"))}
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("GSM packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("GSM PTS required"))?;
  if pts.base()!=clock()||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(160,clock()))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("GSM clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(160).ok_or_else(||bad("GSM clock overflow"))?;
  if 320>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("GSM PCM quota"))}
  let wire=UnpackedFrame::from_gsm_byte_frame(b).map_err(|_|bad("GSM frame parse"))?;
  let mut trial=self.d.clone();let pcm=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||trial.decode_frame(&wire))).map_err(|_|bad("GSM decode failure"))?;
  let mut raw=[0u8;320];for (v,dst) in pcm.iter().zip(raw.chunks_exact_mut(2)){dst.copy_from_slice(&v.to_le_bytes());}
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:8000,channels:ChannelLayout::Mono,samples_per_channel:160,packing:PcmLayout::Interleaved},
   SampleId::S16Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.d=trial;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{if !probe(c){return Err(no("GSM libgsm-compatible named profile required"))}Ok(Box::new(Session::new(self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"gsm".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,"0.0.10".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(named:bool)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"gsm",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(8000),channels:Some(1),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),
 coding:CodingHints{profile:if named{Some(ProfileId::Named(PROFILE.into()))}else{None},..Default::default()}}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock()));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(160,clock())),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if rate!=8000||channels!=1{return Err(no("GSM libgsm-compatible 8kHz mono only"))}
 if input.is_empty()||input.len()%33!=0||input.len()/33>MAX_FRAMES{return Err(bad("GSM fixture exact whole frames required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(true)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("GSM fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("GSM decode missing"))};
 let mut raw=Vec::new();
 for(i,b)in input.chunks_exact(33).enumerate(){
  let t=pts.checked_add(i as i64*160).ok_or_else(||bad("GSM PTS overflow"))?;
  match dec.push(packet(&budget,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("GSM unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("GSM missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock()))||f.duration()!=Some(Timestamp::new(160,clock())){return Err(state("GSM decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("GSM PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("GSM unexpected output"))}
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("GSM unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn named_gate_and_transactional_state(){
  assert!(!probe(&config(false).unwrap()));assert!(probe(&config(true).unwrap()));
  let budget=MemoryBudget::new(320);let input=MemoryBudget::new(2048);let mut s=Session::new(budget.clone());
  let mut b=[0u8;33];b[0]=0xd0;
  let p=|t|packet(&input,t,&b).unwrap();
  assert!(matches!(s.submit(&p(0)).unwrap(),SubmitStatus::Accepted));
  assert!(matches!(s.submit(&p(160)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(f)=s.receive().unwrap()else{panic!()};let Frame::Audio(a)=f else{panic!()};let first=a.bytes().to_vec();
  assert!(s.submit(&p(160)).is_err());drop(a);assert!(s.submit(&p(161)).is_err());
  assert!(s.submit(&packet(&input,160,&[0;33]).unwrap()).is_err());
  assert!(matches!(s.submit(&p(160)).unwrap(),SubmitStatus::Accepted));
  s.finish().unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::Item(_)));assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
  s.discard(Epoch(1)).unwrap();s.submit(&p(800)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
}
