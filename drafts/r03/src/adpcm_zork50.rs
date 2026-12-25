//! Zork 8-bit ADPCM, sign bit and seven weighted magnitude bits; persistent
//! predictor and IMA-scale index, interleaved lanes. Independently derived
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

const ID:&str="native.adpcm_zork.decode";
const MAX_PACKET_BYTES:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]struct Channel{sample:i32,index:i32}
impl Default for Channel{fn default()->Self{Self{sample:0,index:0}}}
impl Channel{fn advance(&mut self,code:u8)->i16{
 let mag=code&127;
 let step=crate::ima::STEP[self.index as usize];
 // Truncate each binary weight individually; unlike DVI IMA, no
 // half-step bias is added to the signed 7-bit magnitude.
 let delta=(0..7).filter(|&j|mag&(64>>j)!=0).map(|j|step>>j).sum::<i32>();
 self.sample=(self.sample+if code&128!=0{-delta}else{delta}).clamp(-32768,32767);
 self.index=(self.index+[-1,-1,-1,1,4,7,10,12][usize::from(mag>>4)]).clamp(0,88);
 self.sample as i16
}}
type History=[Channel;2];
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,8000|16000|22050|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked Zork rate")}
fn probe(c:&OpenConfig)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="adpcm_zork"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&matches!(a.channels,Some(1|2))&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,budget:MemoryBudget,hist:History,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,hist:Default::default(),out:None,next:None,drain:false}}}
fn predictor(b:&[u8],ch:usize,mut hist:History)->Result<(History,Vec<u8>)>{
 if !matches!(ch,1|2)||b.is_empty()||b.len()%ch!=0||b.len()>MAX_PACKET_BYTES{return Err(bad("Zork exact bounded interleaved channel bytes required"))}
 let mut raw=Vec::with_capacity(b.len()*2);
 for (i,&code) in b.iter().enumerate(){raw.extend_from_slice(&hist[i%ch].advance(code).to_le_bytes());}
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("Zork decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);if b.is_empty()||b.len()%ch!=0||b.len()>MAX_PACKET_BYTES{return Err(bad("Zork packet geometry"))}
  let n=b.len()/ch;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("Zork packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("Zork PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("Zork clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("Zork clock overflow"))?;
  if n*ch*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("Zork PCM quota"))}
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
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=probe(c).ok_or_else(||no("Zork profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"adpcm_zork".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"adpcm_zork",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,ch:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new((bytes.len()/ch) as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,packet_bytes:usize,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||!matches!(channels,1|2){return Err(no("Zork mono/stereo and fixed sample rates only"))}
 let ch=channels as usize;if packet_bytes==0||packet_bytes>MAX_PACKET_BYTES||packet_bytes%ch!=0||input.is_empty()||input.len()%ch!=0||input.len()>MAX_FIXTURE_BYTES{return Err(bad("Zork fixture exact whole interleaved channel samples required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("Zork fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("Zork decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 for b in input.chunks(packet_bytes){
  match dec.push(packet(&budget,rate,ch,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("Zork unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("Zork missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  let n=b.len()/ch;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("Zork decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("Zork PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("Zork unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("Zork PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("Zork unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_and_reset() {
 let b=MemoryBudget::new(16);let i=MemoryBudget::new(1024);let mut s=Session::new(32000,2,b.clone());
 let dat=[0x01,0x23,0x45,0x67,0xfe,0xdc,0xba,0x98];
 let p=|t|packet(&i,32000,2,t,&dat).unwrap();s.submit(&p(0)).unwrap();
 assert!(matches!(s.submit(&p(4)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(s.submit(&p(4)).is_err());drop(a);assert!(s.submit(&p(5)).is_err());assert!(s.submit(&packet(&i,32000,2,4,&dat[..7]).unwrap()).is_err());s.submit(&p(4)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&p(100)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
 #[test]fn all_weights_and_partition(){
 assert!(probe(&config(32000,2).unwrap()).is_some());assert!(probe(&config(32000,3).unwrap()).is_none());
 assert!(predictor(&vec![0;4098],2,Default::default()).is_err());assert!(predictor(&[0],2,Default::default()).is_err());
 let (_,r)=predictor(&[0x7f;8],1,Default::default()).unwrap();let samples:Vec<_>=r.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
 assert_eq!(samples,[11,53,196,650,2085,6593,20743,32767]);
 let dat=[0x7f,0xff,0x3f,0xbf,0x01,0x81,0x00,0x80];
 let (h,r)=predictor(&dat,2,Default::default()).unwrap();let (h0,mut p)=predictor(&dat[..2],2,Default::default()).unwrap();
 let (h1,p1)=predictor(&dat[2..],2,h0).unwrap();p.extend(p1);assert_eq!((h,r),(h1,p));
 }
}
