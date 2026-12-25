//! Classic EA ADPCM, LE sample count and fixed two-lane history header,
//! bounded mono/stereo 28-sample predictor groups. Independently derived
//! against FFmpeg 9.1; no container or encoder.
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

const ID:&str="native.adpcm_ea.decode";
const MAX_PACKET:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
const COEFF:[(i32,i32);4]=[(0,0),(240,0),(460,-208),(392,-220)];
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,8000|16000|22050|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked EA ADPCM rate")}
fn probe(c:&OpenConfig)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="adpcm_ea"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&matches!(a.channels,Some(1|2))&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,budget:MemoryBudget,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,out:None,next:None,drain:false}}}
fn geometry(b:&[u8],ch:usize)->Result<usize>{
 if !matches!(ch,1|2)||b.len()<12||b.len()>MAX_PACKET{return Err(bad("EA ADPCM packet bounds"))}
 let n=u32::from_le_bytes([b[0],b[1],b[2],b[3]])as usize;
 if n==0||n%28!=0||n/28>272{return Err(bad("EA ADPCM sample count"))}
 let extent=12+n/28*15*ch;
 if b.len()<extent||!(b.len()==extent||(b.len()==MAX_PACKET&&b.len()-extent<15*ch&&b[extent..].iter().all(|&x|x==0))){return Err(bad("EA ADPCM packet extent/padding"))}
 for g in b[12..extent].chunks_exact(15*ch){
  if g[0]>>4>3||(ch==2&&g[0]&15>3){return Err(no("EA ADPCM unsupported predictor"))}
 }
 Ok(n)
}
fn predictor(b:&[u8],ch:usize)->Result<Vec<u8>>{
 let n=geometry(b,ch)?;
 let mut raw=Vec::with_capacity(n*ch*2);
 let read=|i:usize|i32::from(i16::from_le_bytes([b[i],b[i+1]]));
 let mut hist=[(read(4),read(6)),(read(8),read(10))];
 let extent=12+n/28*15*ch;
 for g in b[12..extent].chunks_exact(15*ch){
  let controls=if ch==1{[(g[0]>>4,g[0]&15),(0,0)]}else{[(g[0]>>4,g[1]>>4),(g[0]&15,g[1]&15)]};
  for d in &g[ch..]{
   for (lane,code) in [(0,d>>4),(ch-1,d&15)]{
    let (prev,older)=hist[lane];let (f,s)=controls[lane];let (a,c)=COEFF[usize::from(f)];
    let delta=i32::from((code as i8)<<4>>4)<<(20-s);
    let sample=((prev*a+older*c+delta+128)>>8).clamp(-32768,32767);
    hist[lane]=(sample,prev);raw.extend_from_slice(&(sample as i16).to_le_bytes());
   }
  }
 }
 Ok(raw)
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("EA ADPCM decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);let n=geometry(b,ch)?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("EA ADPCM packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("EA ADPCM PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("EA ADPCM clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("EA ADPCM clock overflow"))?;
  if n*ch*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("EA ADPCM PCM quota"))}
  let raw=predictor(b,ch)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::S16Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.channels,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=probe(c).ok_or_else(||no("EA ADPCM profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"adpcm_ea".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"adpcm_ea",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,n:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(n as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,packet_bytes:usize,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||!matches!(channels,1|2){return Err(no("EA ADPCM mono/stereo and fixed sample rates only"))}
 let ch=channels as usize;if packet_bytes==0||packet_bytes>MAX_PACKET||input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("EA ADPCM fixture packet bound"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("EA ADPCM fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("EA ADPCM decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 for b in input.chunks(packet_bytes){
  let n=geometry(b,ch)?;
  match dec.push(packet(&budget,rate,n,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("EA ADPCM unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("EA ADPCM missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("EA ADPCM decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("EA ADPCM PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("EA ADPCM unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("EA ADPCM PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("EA ADPCM unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn mono(filter:u8,fill:u8)->Vec<u8>{
  let mut b=28u32.to_le_bytes().to_vec();b.extend([0;8]);b.push(filter);b.extend([fill;14]);b
 }
 #[test]fn pressure_and_reset() {
 let b=MemoryBudget::new(56);let i=MemoryBudget::new(1024);let mut s=Session::new(32000,1,b.clone());
 let dat=mono(0,0x77);let next=mono(0x10,0);
 let p=|t,bytes:&[u8]|packet(&i,32000,28,t,bytes).unwrap();s.submit(&p(0,&dat)).unwrap();
 assert!(matches!(s.submit(&p(28,&next)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(s.submit(&p(28,&next)).is_err());drop(a);assert!(s.submit(&p(29,&next)).is_err());assert!(s.submit(&p(28,&next[..next.len()-1])).is_err());
 s.submit(&p(28,&next)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(&q.bytes()[0..2],&0i16.to_le_bytes());drop(q);
 s.discard(Epoch(1)).unwrap();s.submit(&p(100,&dat)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
 #[test]fn geometry_and_known_samples(){
 assert!(probe(&config(32000,1).unwrap()).is_some());assert!(probe(&config(32000,3).unwrap()).is_none());
 let dat=mono(0,0x77);let r=predictor(&dat,1).unwrap();assert_eq!(r,[28672i16.to_le_bytes();28].concat());
 let mut stereo=28u32.to_le_bytes().to_vec();stereo.extend([0;8]);stereo.extend([0,0]);stereo.extend([0x78;28]);let pcm=predictor(&stereo,2).unwrap();assert_eq!(pcm,[28672i16.to_le_bytes(),(-32768i16).to_le_bytes()].concat().repeat(28));
 assert!(predictor(&mono(0xee,0),1).is_err());assert!(predictor(&dat[..dat.len()-1],1).is_err());
 }
}
