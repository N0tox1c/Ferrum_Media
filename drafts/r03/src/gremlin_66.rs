//! Native Gremlin DPCM stereo wrapping nonlinear delta predictor; two persistent lanes.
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

const ID:&str="native.gremlin_dpcm.decode";
const MAX_PACKET_BYTES:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
#[derive(Clone,Copy,Debug,Eq,PartialEq,Default)]struct Channel(i16);
impl Channel {
 fn advance(&mut self,code:u8)->i16 {
  let delta=if code==0{0}else{
   let v=STEP[usize::from((code-1)/2)];
   if code&1==0{v.wrapping_neg()}else{v}
  };
  // GDV uses wrapping signed 16-bit arithmetic, not clipping.
  self.0=self.0.wrapping_add(delta);self.0
 }
}
// Signed bit patterns independently measured from fresh zero-state single-code
// packet probes against the pinned FFmpeg 9.1 oracle (no source tables used).
const STEP:[i16;128]=[2,5,9,15,23,32,43,56,71,87,105,125,148,173,200,229,261,295,331,370,412,456,503,553,606,661,719,780,845,913,984,1058,1136,1217,1301,1389,1481,1576,1675,1778,1885,1995,2109,2227,2350,2477,2608,2743,2883,3027,3175,3328,3486,3648,3815,3987,4164,4345,4531,4722,4919,5121,5328,5540,5758,5981,6209,6443,6683,6928,7179,7436,7699,7967,8241,8521,8808,9101,9400,9705,10017,10335,10659,10990,11328,11672,12023,12381,12746,13117,13495,13880,14273,14673,15080,15494,15916,16345,16781,17225,17677,18136,18603,19078,19561,20051,20549,21055,21570,22093,22624,23163,23711,24267,24831,25404,25986,26576,27175,27783,28400,29025,29659,30302,30955,31617,32288,-32568];
type History=[Channel;2];
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,22050|44100)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked Gremlin DPCM rate")}
fn probe(c:&OpenConfig)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="gremlin_dpcm"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&a.channels==Some(2)&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,budget:MemoryBudget,hist:History,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,hist:Default::default(),out:None,next:None,drain:false}}}
fn predictor(b:&[u8],ch:usize,mut hist:History)->Result<(History,Vec<u8>)>{
 if ch!=2||b.is_empty()||b.len()%ch!=0||b.len()>MAX_PACKET_BYTES{return Err(bad("Gremlin DPCM exact bounded interleaved channel bytes required"))}
 let mut raw=Vec::with_capacity(b.len()*2);
 for (i,&code) in b.iter().enumerate(){raw.extend_from_slice(&hist[i%ch].advance(code).to_le_bytes());}
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("Gremlin DPCM decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);if b.is_empty()||b.len()%ch!=0||b.len()>MAX_PACKET_BYTES{return Err(bad("Gremlin DPCM packet geometry"))}
  let n=b.len()/ch;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("Gremlin DPCM packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("Gremlin DPCM PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("Gremlin DPCM clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("Gremlin DPCM clock overflow"))?;
  if n*ch*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("Gremlin DPCM PCM quota"))}
  let (hist,raw)=predictor(b,ch,self.hist)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:ChannelLayout::Stereo,samples_per_channel:n,packing:PcmLayout::Interleaved},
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
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=probe(c).ok_or_else(||no("Gremlin DPCM profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"gremlin_dpcm".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"gremlin_dpcm",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,ch:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new((bytes.len()/ch) as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,packet_bytes:usize,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||channels!=2{return Err(no("Gremlin DPCM stereo and fixed sample rates only"))}
 let ch=channels as usize;if packet_bytes==0||packet_bytes>MAX_PACKET_BYTES||packet_bytes%ch!=0||input.is_empty()||input.len()%ch!=0||input.len()>MAX_FIXTURE_BYTES{return Err(bad("Gremlin DPCM fixture exact whole interleaved channel samples required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("Gremlin DPCM fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("Gremlin DPCM decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 for b in input.chunks(packet_bytes){
  match dec.push(packet(&budget,rate,ch,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("Gremlin DPCM unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("Gremlin DPCM missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  let n=b.len()/ch;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("Gremlin DPCM decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("Gremlin DPCM PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("Gremlin DPCM unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("Gremlin DPCM PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("Gremlin DPCM unexpected drain"))}Ok(raw)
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
 #[test]fn stereo_wrap_resets_and_partition(){
 assert!(probe(&config(22050,2).unwrap()).is_some());assert!(probe(&config(22050,1).unwrap()).is_none());assert!(probe(&config(22050,3).unwrap()).is_none());
 assert!(predictor(&vec![0;4098],2,Default::default()).is_err());assert!(predictor(&[0],2,Default::default()).is_err());assert!(predictor(&[0,0],1,Default::default()).is_err());
 let (_,r)=predictor(&[253,255,253,255,0,1,0,254],2,Default::default()).unwrap();let samples:Vec<_>=r.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
 assert_eq!(samples,[32288,-32568,-960,400,-960,402,-960,-31886]);
 let dat=[0x7f,0xff,0x3f,0xbf,0x01,0x81,0x00,0x80];
 let (h,r)=predictor(&dat,2,Default::default()).unwrap();let (h0,mut p)=predictor(&dat[..2],2,Default::default()).unwrap();
 let (h1,p1)=predictor(&dat[2..],2,h0).unwrap();p.extend(p1);assert_eq!((h,r),(h1,p));
 }
}
