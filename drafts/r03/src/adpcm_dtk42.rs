//! Nintendo DTK elementary stereo ADPCM: 32-byte blocks with mirrored predictor/scale controls.
//! Each block decodes 28 stereo samples, low nibble left, high nibble right; persistent Q6 history.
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

const ID:&str="native.adpcm_dtk.decode";
const MAX_GROUPS:usize=64;
pub const MAX_FIXTURE_BYTES:usize=32*1024;
const COEFF:[(i64,i64);4]=[(0,0),(60,0),(115,-52),(98,-55)];
type History=[[i64;2];2];
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,8000|16000|22050|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked DTK rate")}
fn probe(c:&OpenConfig)->Option<u32>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="adpcm_dtk"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&a.channels==Some(2)&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some(r)
}
struct Session{rate:u32,budget:MemoryBudget,hist:History,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,budget:MemoryBudget)->Self{Self{rate,budget,hist:Default::default(),out:None,next:None,drain:false}}}
fn predictor(b:&[u8],mut hist:History)->Result<(History,Vec<u8>)>{
 if b.is_empty()||b.len()%32!=0||b.len()/32>MAX_GROUPS{return Err(bad("DTK exact bounded stereo groups required"))}
 let mut raw=vec![0;b.len()/32*112];
 for (group,g) in b.chunks_exact(32).enumerate(){
  if g[0]!=g[2]||g[1]!=g[3]||g[0]>>4>3||g[1]>>4>3{return Err(bad("DTK noncanonical control bytes"))}
  for (i,d) in g[4..].iter().enumerate(){for(lane,v)in [d&15,d>>4].into_iter().enumerate(){
    let (a,c)=COEFF[usize::from(g[lane]>>4)];let shift=g[lane]&15;
    let delta=(i64::from((v as i8)<<4>>4)<<12)>>shift;
    let [x,y]=hist[lane];
    let pred=((x*a+y*c+32)>>6).clamp(-0x200000,0x1fffff);
    let next=(delta<<6)+pred;hist[lane]=[next,x];
    let sample=(next>>6).clamp(-32768,32767) as i16;
    let off=(group*28+i)*4+lane*2;
    raw[off..off+2].copy_from_slice(&sample.to_le_bytes());
  }}
 }
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("DTK decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();if b.is_empty()||b.len()%32!=0||b.len()/32>MAX_GROUPS{return Err(bad("DTK packet geometry"))}
  let n=b.len()/32*28;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("DTK packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("DTK PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("DTK clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("DTK clock overflow"))?;
  if n*4>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("DTK PCM quota"))}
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
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(Session::new(probe(c).ok_or_else(||no("DTK profile required"))?,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"adpcm_dtk".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"adpcm_dtk",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(2),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new((bytes.len()/32*28) as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,groups:usize,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||channels!=2{return Err(no("DTK stereo and fixed sample rates only"))}
 if groups==0||groups>MAX_GROUPS||input.is_empty()||input.len()%32!=0||input.len()>MAX_FIXTURE_BYTES{return Err(bad("DTK fixture exact whole groups required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("DTK fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("DTK decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 for b in input.chunks(32*groups){
  match dec.push(packet(&budget,rate,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("DTK unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("DTK missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  let n=b.len()/32*28;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("DTK decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("DTK PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("DTK unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("DTK PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("DTK unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_and_reset() {
 let b=MemoryBudget::new(112);let i=MemoryBudget::new(1024);let mut s=Session::new(32000,b.clone());
 let mut dat=[0;32];dat[..4].copy_from_slice(&[0x10,0x20,0x10,0x20]);dat[4..].fill(0x87);
 let p=|t|packet(&i,32000,t,&dat).unwrap();s.submit(&p(0)).unwrap();
 assert!(matches!(s.submit(&p(28)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(s.submit(&p(28)).is_err());drop(a);assert!(s.submit(&p(29)).is_err());assert!(s.submit(&packet(&i,32000,28,&dat[..31]).unwrap()).is_err());
 let mut bad=dat;bad[2]^=1;assert!(s.submit(&packet(&i,32000,28,&bad).unwrap()).is_err());s.submit(&p(28)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&p(100)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
 #[test]fn known_predictor_clip_and_control_validation(){
 let mut x=[0;32];x[..4].copy_from_slice(&[0x10,0x20,0x10,0x20]);x[4..8].copy_from_slice(&[0x12,0x34,0x56,0x78]);let (_,r)=predictor(&x,Default::default()).unwrap();let pcm:Vec<_>=r.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
 assert_eq!(&pcm[..8],&[8192,4096,24064,19648,32767,32767,-1,32767]);
 x[2]^=1;assert!(predictor(&x,Default::default()).is_err());x[0]=0x40;x[2]=0x40;assert!(predictor(&x,Default::default()).is_err());
 assert!(predictor(&vec![0;32*65],Default::default()).is_err());
 }
}
