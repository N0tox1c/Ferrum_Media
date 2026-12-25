//! Native DERF signed nonlinear delta predictor; interleaved persistent lanes.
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

const ID:&str="native.derf_dpcm.decode";
const MAX_PACKET_BYTES:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
#[derive(Clone,Copy,Debug,Eq,PartialEq,Default)]struct Channel(i16);
impl Channel {
 fn advance(&mut self,code:u8)->i16 {
  let delta=i32::from(DELTA[usize::from(code&127)]);
  let base=i32::from(self.0);
  self.0=(base+if code&128!=0{-delta}else{delta}).clamp(i16::MIN as i32,i16::MAX as i32) as i16;
  self.0
 }
}
// Independently measured transfer values: alternating +code/-code in an authored
// DERF packet, initial predictor zero; FFmpeg 9.1 oracle (no source tables used).
const DELTA:[i16;128]=[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,16,17,19,21,23,25,28,31,34,37,41,45,50,55,60,66,73,80,88,97,107,118,130,143,157,173,190,209,230,253,279,307,337,371,408,449,494,544,598,658,724,796,876,963,1060,1166,1282,1411,1552,1707,1878,2066,2272,2499,2749,3024,3327,3660,4026,4428,4871,5358,5894,6484,7132,7845,8630,9493,10442,11487,12635,13899,15289,16818,18500,20350,22385,24623,27086,29794,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767,32767];
type History=[Channel;2];
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{rate==22050}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked DERF rate")}
fn probe(c:&OpenConfig)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="derf_dpcm"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&matches!(a.channels,Some(1|2))&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,budget:MemoryBudget,hist:History,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,hist:Default::default(),out:None,next:None,drain:false}}}
fn predictor(b:&[u8],ch:usize,mut hist:History)->Result<(History,Vec<u8>)>{
 if !matches!(ch,1|2)||b.is_empty()||b.len()%ch!=0||b.len()>MAX_PACKET_BYTES{return Err(bad("DERF exact bounded interleaved channel bytes required"))}
 let mut raw=Vec::with_capacity(b.len()*2);
 for (i,&code) in b.iter().enumerate(){raw.extend_from_slice(&hist[i%ch].advance(code).to_le_bytes());}
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("DERF decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);if b.is_empty()||b.len()%ch!=0||b.len()>MAX_PACKET_BYTES{return Err(bad("DERF packet geometry"))}
  let n=b.len()/ch;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("DERF packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("DERF PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("DERF clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("DERF clock overflow"))?;
  if n*ch*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("DERF PCM quota"))}
  let (hist,raw)=predictor(b,ch,self.hist)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::S16Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.hist=hist;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.channels,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=probe(c).ok_or_else(||no("DERF profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"derf_dpcm".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"derf_dpcm",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,ch:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new((bytes.len()/ch) as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,packet_bytes:usize,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||!matches!(channels,1|2){return Err(no("DERF mono/stereo and fixed sample rates only"))}
 let ch=channels as usize;if packet_bytes==0||packet_bytes>MAX_PACKET_BYTES||packet_bytes%ch!=0||input.is_empty()||input.len()%ch!=0||input.len()>MAX_FIXTURE_BYTES{return Err(bad("DERF fixture exact whole interleaved channel samples required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("DERF fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("DERF decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 for b in input.chunks(packet_bytes){
  match dec.push(packet(&budget,rate,ch,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("DERF unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("DERF missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  let n=b.len()/ch;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("DERF decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("DERF PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("DERF unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("DERF PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("DERF unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_and_reset() {
 let b=MemoryBudget::new(16);let i=MemoryBudget::new(1024);let mut s=Session::new(22050,2,b.clone());
 let dat=[0x01,0x23,0x45,0x67,0xfe,0xdc,0xba,0x98];
 let p=|t|packet(&i,22050,2,t,&dat).unwrap();s.submit(&p(0)).unwrap();
 assert!(matches!(s.submit(&p(4)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(s.submit(&p(4)).is_err());drop(a);assert!(s.submit(&p(5)).is_err());assert!(s.submit(&packet(&i,22050,2,4,&dat[..7]).unwrap()).is_err());s.submit(&p(4)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&p(100)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
 #[test]fn signed_delta_saturation_resets_and_partition(){
 assert!(probe(&config(22050,2).unwrap()).is_some());assert!(probe(&config(22050,3).unwrap()).is_none());
 assert!(predictor(&vec![0;4098],2,Default::default()).is_err());assert!(predictor(&[0],2,Default::default()).is_err());
 let (_,r)=predictor(&[0,1,2,3,127,127,128,255],1,Default::default()).unwrap();let samples:Vec<_>=r.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
 assert_eq!(samples,[0,1,3,6,32767,32767,32767,0]);
 let dat=[0x7f,0xff,0x3f,0xbf,0x01,0x81,0x00,0x80];
 let (h,r)=predictor(&dat,2,Default::default()).unwrap();let (h0,mut p)=predictor(&dat[..2],2,Default::default()).unwrap();
 let (h1,p1)=predictor(&dat[2..],2,h0).unwrap();p.extend(p1);assert_eq!((h,r),(h1,p));
 }
}
