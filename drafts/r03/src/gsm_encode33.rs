//! GSM Full Rate encoder. Raw 33-byte 0xD-prefixed frames, 8 kHz mono.
//! Persistent RPE/LTP state. No GSM-MS packing, DTX, decoder, or partial input.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus,PushOutcome,Encoder};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,EncodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use fm_core::stream::StreamOptions;

use oxideav_gsm::EncoderState;
const SAMPLES:usize=160;
const PACKET_BYTES:usize=33;
const MAX_FRAMES:usize=2048; // fixture only; provider history has constant size
const ID:&str="rust.oxideav-gsm.gsm.encode";
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
#[derive(Clone,Copy)]
struct Profile{ch:u16,base:TimeBase}
impl Profile {
 fn new(rate:u32,ch:u16)->Option<Self>{if rate!=8000||ch!=1{return None}Some(Self{ch,base:TimeBase::new(1,rate).ok()?})}
 fn probe(cfg:&OpenConfig)->Option<Self>{
  let s=cfg.stream();
  if s.kind()!=MediaKind::Audio||s.codec_name()!="gsm"||cfg.direction()!=Direction::Encode||cfg.threads()!=1||cfg.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
  let params=s.params()?;let MediaParams::Audio(a)=&params.media else{return None};let p=Self::new(a.sample_rate_hz?,a.channels?)?;
  if a.sample_id!=Some(SampleId::S16Le)||a.packing!=Some(SamplePacking::Interleaved)||params.coding!=Default::default()||s.time_base()!=Some(p.base){return None}
  Some(p)
 }
 fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
}

struct Session{p:Profile,budget:MemoryBudget,e:EncoderState,out:Option<Packet>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session {
 fn new(p:Profile,budget:MemoryBudget)->Self{Self{p,budget,e:EncoderState::new(),out:None,next:None,drain:false}}
}
impl CodecBackend<Frame,Packet> for Session{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.drain{return Err(state("GSM encoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let Frame::Audio(a)=f else{return Err(no("GSM audio required"))};let d=a.desc();
  if d.rate!=8000||d.samples_per_channel!=SAMPLES||a.format()!=SampleId::S16Le||d.packing!=PcmLayout::Interleaved||d.channels!=ChannelLayout::Mono||a.bytes().len()!=320||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("GSM PCM geometry/annotations"))}
  let pts=f.pts().ok_or_else(||bad("GSM PTS required"))?;
  if pts.base()!=self.p.base||f.duration()!=Some(Timestamp::new(160,self.p.base))||self.next.is_some_and(|x|x!=(f.stream(),f.epoch(),pts.ticks())){return Err(bad("GSM sample clock or identity continuity requires reset"))}
  let next=pts.ticks().checked_add(160).ok_or_else(||bad("GSM PTS overflow"))?;
  if PACKET_BYTES>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("GSM output budget"))}
  let pcm=std::array::from_fn(|i|i16::from_le_bytes([a.bytes()[2*i],a.bytes()[2*i+1]]));
  let mut trial=self.e.clone();
  let wire=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||trial.encode_frame(&pcm).to_gsm_byte_frame())).map_err(|_|bad("GSM backend failed"))?;
  let packet=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&wire)?,PacketHeader{
    pts:Some(pts),dts:Some(pts),duration:f.duration(),flags:PacketFlags{key:self.next.is_none(),..Default::default()},..Default::default()
  },Default::default())?;
  self.out=Some(packet);self.e=trial;self.next=Some((f.stream(),f.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.out.take(){Some(p)=>PullOutcome::Item(p),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.p,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Profile::probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(Session::new(Profile::probe(c).ok_or_else(||no("GSM encode profile"))?,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"gsm".into(),vec![],MediaKind::Audio,Operation::Encode,Provider::NativeRust,"0.0.10".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn frame(p:Profile,b:&MemoryBudget,t:i64,bytes:&[u8])->Result<Frame>{
 Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(t,p.base)),AudioDesc{rate:8000,channels:p.layout(),samples_per_channel:SAMPLES,packing:PcmLayout::Interleaved},SampleId::S16Le,SharedBytes::copy_from_slice(b,bytes)?,FrameAnnotations::new(Some(Timestamp::new(SAMPLES as i64,p.base)),Default::default())?)?))
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let p=Profile::new(rate,channels).ok_or_else(||no("GSM encode profile"))?;
 let block=2*SAMPLES*usize::from(channels);
 if input.is_empty()||input.len()%block!=0||input.len()/block>MAX_FRAMES{return Err(bad("GSM requires whole PCM frames"))}
 let budget=MemoryBudget::new(64*1024);
 let s=StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"gsm",StreamOptions{time_base:Some(p.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(channels),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?;
 let cfg=OpenConfig::new(s,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("wrong GSM encode provider"))}
 let Instance::Encode(mut enc)=chosen.open()?.instance else{return Err(state("GSM encode provider absent"))};
 let mut raw=Vec::new();let mut emitted=0usize;
 let mut append=|pkt:Packet|->Result<()>{
  let t=Timestamp::new(pts.checked_add((emitted*SAMPLES)as i64).ok_or_else(||bad("GSM fixture clock"))?,p.base);
  if pkt.pts()!=Some(t)||pkt.dts()!=Some(t)||pkt.duration()!=Some(Timestamp::new(SAMPLES as i64,p.base))||pkt.stream()!=StreamId(0)||pkt.epoch()!=Epoch(0)||pkt.payload().len()!=PACKET_BYTES||pkt.flags().key!=(emitted==0)||pkt.payload().as_slice()[0]>>4!=13{return Err(state("GSM packet clock/identity/extent"))}
  raw.extend_from_slice(pkt.payload().as_slice());emitted+=1;Ok(())
 };
 for (i,x) in input.chunks_exact(block).enumerate(){
  let t=pts.checked_add((i*SAMPLES)as i64).ok_or_else(||bad("GSM fixture clock"))?;
  match enc.push(frame(p,&budget,t,x)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("GSM fixture pressure")),Err(e)=>return Err(e.error)}
  loop{match enc.pull()?{PullOutcome::Item(pkt)=>append(pkt)?,PullOutcome::NeedInput=>break,PullOutcome::Eof=>return Err(state("GSM premature EOF"))}}
 }
 enc.finish()?;
 loop{match enc.pull()?{PullOutcome::Item(pkt)=>append(pkt)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("GSM flush missing packets"))}}
 if emitted!=input.len()/block{return Err(state("GSM emitted sample count"))}Ok(raw)
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_continuity_reset_and_quota(){
  let p=Profile::new(8000,1).unwrap();let b=MemoryBudget::new(PACKET_BYTES);let input=MemoryBudget::new(4096);
  let sample=std::array::from_fn::<_,320,_>(|i|(i%251)as u8);let f=|i|frame(p,&input,i,&sample).unwrap();
  let mut s=Session::new(p,b.clone());assert!(matches!(s.submit(&f(0)).unwrap(),SubmitStatus::Accepted));
  assert!(matches!(s.submit(&f(160)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(pkt)=s.receive().unwrap()else{panic!()};let first=pkt.payload().as_slice().to_vec();
  assert!(s.submit(&f(160)).is_err());drop(pkt);assert!(s.submit(&f(161)).is_err());assert!(matches!(s.submit(&f(160)).unwrap(),SubmitStatus::Accepted));
  s.finish().unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::Item(_)));assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
  s.discard(Epoch(1)).unwrap();s.submit(&f(800)).unwrap();let PullOutcome::Item(q)=s.receive().unwrap()else{panic!()};assert_eq!(q.payload().as_slice(),first);
 }
}
