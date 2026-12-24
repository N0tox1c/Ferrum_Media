//! Nintendo AFC 4-bit stereo elementary ADPCM (AFC 0x10 extradata).
//! Each channel occupies a 9-byte block yielding 16 samples. No file/container support.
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

const ID:&str="native.adpcm_afc.decode";
const MAX_GROUPS:usize=64;
pub const MAX_FIXTURE_BYTES:usize=18*1024;
const COEFF:[(i32,i32);16]=[(0,0),(2048,0),(0,2048),(1024,1024),(4096,-2048),(3584,-1536),(3072,-1024),(4608,-2560),(4200,-2248),(4800,-2300),(5120,-3072),(2048,-2048),(1024,-1024),(-1024,1024),(-1024,0),(-2048,0)];
type History=[[i32;2];2];
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,8000|16000|22050|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked AFC rate")}
fn probe(c:&OpenConfig)->Option<u32>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="adpcm_afc"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().map(SharedBytes::as_slice)!=Some(&[16])||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&a.channels==Some(2)&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some(r)
}
struct Session{rate:u32,budget:MemoryBudget,hist:History,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,budget:MemoryBudget)->Self{Self{rate,budget,hist:Default::default(),out:None,next:None,drain:false}}}
fn predictor(b:&[u8],mut hist:History)->Result<(History,Vec<u8>)>{
 if b.is_empty()||b.len()%18!=0||b.len()/18>MAX_GROUPS{return Err(bad("AFC exact bounded stereo groups required"))}
 let mut raw=vec![0;b.len()/18*64];
 for (group,g) in b.chunks_exact(18).enumerate(){
  for (lane,p) in g.chunks_exact(9).enumerate(){
   let (a,c)=COEFF[usize::from(p[0]&15)];let shift=p[0]>>4;
   for(i,d)in p[1..].iter().enumerate(){for(j,v)in [d>>4,d&15].into_iter().enumerate(){
    let delta=i32::from((v as i8)<<4>>4)<<shift;
    let [x,y]=hist[lane];
    let sample=(delta+((x*a+y*c)>>11)).clamp(-32768,32767);
    hist[lane]=[sample,x];
    let off=(group*16+i*2+j)*4+lane*2;
    raw[off..off+2].copy_from_slice(&(sample as i16).to_le_bytes());
   }}
  }
 }
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("AFC decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();if b.is_empty()||b.len()%18!=0||b.len()/18>MAX_GROUPS{return Err(bad("AFC packet geometry"))}
  let n=b.len()/18*16;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("AFC packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("AFC PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("AFC clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("AFC clock overflow"))?;
  if n*4>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("AFC PCM quota"))}
  let (hist,raw)=predictor(b,self.hist)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:ChannelLayout::Stereo,samples_per_channel:n,packing:PcmLayout::Interleaved},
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
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(Session::new(probe(c).ok_or_else(||no("AFC profile required"))?,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"adpcm_afc".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(b:&MemoryBudget,rate:u32,extra:u8)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"adpcm_afc",StreamOptions{time_base:Some(clock(rate)),extradata:Some(SharedBytes::copy_from_slice(b,&[extra])?),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(2),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new((bytes.len()/18*16) as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,groups:usize,extra:u8,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||channels!=2{return Err(no("AFC stereo and fixed sample rates only"))}
 if groups==0||groups>MAX_GROUPS||input.is_empty()||input.len()%18!=0||input.len()>MAX_FIXTURE_BYTES{return Err(bad("AFC fixture exact whole groups required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(&budget,rate,extra)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("AFC fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("AFC decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 for b in input.chunks(18*groups){
  match dec.push(packet(&budget,rate,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("AFC unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("AFC missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  let n=b.len()/18*16;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("AFC decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("AFC PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("AFC unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("AFC PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("AFC unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_and_reset() {
 let b=MemoryBudget::new(64);let i=MemoryBudget::new(1024);let mut s=Session::new(32000,b.clone());
 let mut dat=[0;18];dat[0]=0x71;dat[1..9].fill(0x87);dat[9]=0xf4;dat[10..].fill(0x78);
 let p=|t|packet(&i,32000,t,&dat).unwrap();s.submit(&p(0)).unwrap();
 assert!(matches!(s.submit(&p(16)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(s.submit(&p(16)).is_err());drop(a);assert!(s.submit(&p(17)).is_err());assert!(s.submit(&packet(&i,32000,16,&dat[..17]).unwrap()).is_err());s.submit(&p(16)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&p(100)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
 #[test]fn strict_extradata_and_group_extent(){
 let b=MemoryBudget::new(4096);
 assert!(probe(&config(&b,32000,16).unwrap()).is_some());assert!(probe(&config(&b,32000,4).unwrap()).is_none());
 assert!(predictor(&vec![0;18*65],Default::default()).is_err());
 let mut x=[0;18];x[0]=0x00;x[1]=0x12;x[9]=0x10;x[10]=0x76;
 let (_,r)=predictor(&x,Default::default()).unwrap();assert_eq!(&r[..8],&[1,0,14,0,2,0,12,0]);
 }
}
