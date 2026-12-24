//! EA XAS 4-bit ADPCM: 76 bytes/channel ->128 samples; 4 separately anchored 32-sample groups.
//! Strict four predictors, all 16 shifts, high nibble first; no cross-block state, no container or encoder.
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

const ID:&str="native.adpcm_ea_xas.decode";
const MAX_PACKET:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
const COEFF:[(i32,i32);4]=[(0,0),(60,0),(115,-52),(98,-55)];
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,8000|16000|22050|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked EA XAS rate")}
fn probe(c:&OpenConfig)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="adpcm_ea_xas"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&matches!(a.channels,Some(1|2))&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,budget:MemoryBudget,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,out:None,next:None,drain:false}}}
fn predictor(b:&[u8],ch:usize)->Result<Vec<u8>>{
 if !matches!(ch,1|2)||b.is_empty()||b.len()%(76*ch)!=0||b.len()>MAX_PACKET{return Err(bad("EA XAS bounded whole channel blocks required"))}
 let mut raw=vec![0;b.len()/76*256];
 for (block,g) in b.chunks_exact(76*ch).enumerate(){
  for (lane,p) in g.chunks_exact(76).enumerate(){
   for group in 0..4{
    let off=group*4;
    let hx=u16::from_le_bytes([p[off],p[off+1]]);
    let hy=u16::from_le_bytes([p[off+2],p[off+3]]);
    let filter=usize::from(hx&15);let shift=hy&15;
    if filter>3{return Err(bad("EA XAS unsupported predictor"))}
    let mut x=i32::from((hx&0xfff0) as i16);let mut y=i32::from((hy&0xfff0) as i16);
    let at=|sample:usize|((block*128+group*32+sample)*ch+lane)*2;
    raw[at(0)..at(0)+2].copy_from_slice(&(x as i16).to_le_bytes());
    raw[at(1)..at(1)+2].copy_from_slice(&(y as i16).to_le_bytes());
    let (a,c)=COEFF[filter];
    for i in 0..15{
     let d=p[16+i*4+group];
     for(j,v)in [d>>4,d&15].into_iter().enumerate(){
      let delta=i32::from((v as i8)<<4>>4)<<(18-shift);
      let sample=((y*a+x*c+delta+32)>>6).clamp(-32768,32767);
      x=y;y=sample;
      let pos=at(2+i*2+j);raw[pos..pos+2].copy_from_slice(&(sample as i16).to_le_bytes());
     }
    }
   }
  }
 }
 Ok(raw)
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("EA XAS decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);if b.is_empty()||b.len()%(76*ch)!=0||b.len()>MAX_PACKET{return Err(bad("EA XAS packet geometry"))}
  let n=b.len()/(76*ch)*128;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("EA XAS packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("EA XAS PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("EA XAS clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("EA XAS clock overflow"))?;
  if n*ch*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("EA XAS PCM quota"))}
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
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=probe(c).ok_or_else(||no("EA XAS profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"adpcm_ea_xas".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"adpcm_ea_xas",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,ch:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new((bytes.len()/(76*ch)*128) as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,groups:usize,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||!matches!(channels,1|2){return Err(no("EA XAS mono/stereo and fixed sample rates only"))}
 let ch=channels as usize;if groups==0||groups>MAX_PACKET/(76*ch)||input.is_empty()||input.len()%(76*ch)!=0||input.len()>MAX_FIXTURE_BYTES{return Err(bad("EA XAS fixture exact whole packet groups required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("EA XAS fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("EA XAS decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 for b in input.chunks(groups*76*ch){
  match dec.push(packet(&budget,rate,ch,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("EA XAS unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("EA XAS missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  let n=b.len()/(76*ch)*128;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("EA XAS decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("EA XAS PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("EA XAS unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("EA XAS PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("EA XAS unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_and_reset() {
 let b=MemoryBudget::new(512);let i=MemoryBudget::new(1024);let mut s=Session::new(32000,2,b.clone());
 let mut dat=[0;152];dat[0]=0x10;dat[2]=0x20;dat[16..76].fill(0x87);dat[76]=0x31;dat[78]=0x42;dat[92..].fill(0x78);
 let p=|t|packet(&i,32000,2,t,&dat).unwrap();s.submit(&p(0)).unwrap();
 assert!(matches!(s.submit(&p(128)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(s.submit(&p(128)).is_err());drop(a);assert!(s.submit(&p(129)).is_err());assert!(s.submit(&packet(&i,32000,2,128,&dat[..151]).unwrap()).is_err());
 let mut bad=dat;bad[0]=0x14;assert!(s.submit(&packet(&i,32000,2,128,&bad).unwrap()).is_err());s.submit(&p(128)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&p(100)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
 #[test]fn geometry_and_known_samples(){
 assert!(probe(&config(32000,2).unwrap()).is_some());assert!(probe(&config(32000,3).unwrap()).is_none());
 assert!(predictor(&vec![0;76*2*27],2).is_err());assert!(predictor(&[0;75],1).is_err());
 let mut x=[0;76];x[0]=0x10;x[2]=0x20;x[16]=0x78;x[17]=0x12;x[20]=0x03;
 let r=predictor(&x,1).unwrap();let samples:Vec<_>=r.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
 assert_eq!(&samples[..6],&[16,32,28672,-32768,0,12288]);assert_eq!(&samples[32..36],&[0,0,4096,8192]);
 }
}
