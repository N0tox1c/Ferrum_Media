//! Sound Blaster Pro mono 2-, 2.6-, and 4-bit ADPCM. Independently derived
//! bounded bit unpacking and persistent scale/predictor against FFmpeg 9.1.
//! No stereo, VOC container, encoding, or normative conformance claim.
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

const MAX_PACKET_BYTES:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]enum Wire{Two,Three,Four}
impl Wire{fn from(k:u8)->Option<Self>{match k{2=>Some(Self::Two),3=>Some(Self::Three),4=>Some(Self::Four),_=>None}}
 fn codec(self)->&'static str{match self{Self::Two=>"adpcm_sbpro_2",Self::Three=>"adpcm_sbpro_3",Self::Four=>"adpcm_sbpro_4"}}
 fn id(self)->String{format!("native.{}.decode",self.codec())}
 fn samples(self)->usize{match self{Self::Two=>4,Self::Three=>3,Self::Four=>2}}
 fn count(self,len:usize,first:bool)->usize{if first{1+(len-1)*self.samples()}else{len*self.samples()}}
}
#[derive(Clone,Copy,Debug,Default,Eq,PartialEq)]struct History{sample:i32,index:u8,started:bool}
impl History{fn advance(&mut self,code:u8,bits:u8,boost:u8)->i16{
 let sign=1<<(bits-1);let mag=code&(sign-1);
 let delta=i32::from(mag)<<(7+self.index+boost);
 self.sample=(self.sample+if code&sign==0{delta}else{-delta}).clamp(-16384,16256);
 let threshold=match bits{2=>1,3=>3,4=>5,_=>unreachable!()};
 if mag>=threshold{self.index=(self.index+1).min(3)}else if mag==0{self.index=self.index.saturating_sub(1)}
 self.sample as i16
}}
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,8000|16000|22050|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked SBPro rate")}
fn probe(c:&OpenConfig,wire:Wire)->Option<u32>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!=wire.codec()||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&a.channels==Some(1)&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some(r)
}
struct Session{rate:u32,wire:Wire,budget:MemoryBudget,hist:History,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,wire:Wire,budget:MemoryBudget)->Self{Self{rate,wire,budget,hist:Default::default(),out:None,next:None,drain:false}}}
fn predictor(b:&[u8],wire:Wire,mut hist:History)->Result<(History,Vec<u8>)>{
 if b.is_empty()||b.len()>MAX_PACKET_BYTES{return Err(bad("SBPro exact bounded packet required"))}
 let mut raw=Vec::with_capacity(wire.count(b.len(),!hist.started)*2);
 let bytes=if !hist.started{
  // Initial byte represents one literal sample, but does not initialize the
  // differential predictor in the observed FFmpeg 9.1 decoder.
  raw.extend_from_slice(&((i16::from(b[0])-128)*128).to_le_bytes());hist.started=true;&b[1..]
 }else{b};
 for &d in bytes{
  match wire{
   Wire::Two=>for shift in [6,4,2,0]{raw.extend_from_slice(&hist.advance((d>>shift)&3,2,2).to_le_bytes())},
   Wire::Three=>for (shift,width) in [(5,3),(2,3),(0,2)]{raw.extend_from_slice(&hist.advance((d>>shift)&((1<<width)-1),width,0).to_le_bytes())},
   Wire::Four=>for shift in [4,0]{raw.extend_from_slice(&hist.advance((d>>shift)&15,4,0).to_le_bytes())},
  }
 }
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("SBPro decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();if b.is_empty()||b.len()>MAX_PACKET_BYTES{return Err(bad("SBPro packet geometry"))}
  let n=self.wire.count(b.len(),!self.hist.started);
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("SBPro packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("SBPro PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("SBPro clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("SBPro clock overflow"))?;
  if n*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("SBPro PCM quota"))}
  let (hist,raw)=predictor(b,self.wire,self.hist)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:ChannelLayout::Mono,samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::S16Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.hist=hist;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.wire,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget,Wire);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c,self.1).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let rate=probe(c,self.1).ok_or_else(||no("SBPro profile required"))?;Ok(Box::new(Session::new(rate,self.1,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 for wire in [Wire::Two,Wire::Three,Wire::Four]{b.register(Capability::new(wire.id(),wire.codec().into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone(),wire))))?;}Ok(())
}
fn config(rate:u32,ch:u16,wire:Wire)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,wire.codec(),StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,n:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(n as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(mode:u8,rate:u32,channels:u16,pts:i64,packet_bytes:usize,input:&[u8])->Result<Vec<u8>>{
 let wire=Wire::from(mode).ok_or_else(||no("SBPro 2/2.6/4-bit modes only"))?;
 if !admitted_rate(rate)||channels!=1{return Err(no("SBPro mono and fixed sample rates only"))}
 if packet_bytes==0||packet_bytes>MAX_PACKET_BYTES||input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("SBPro fixture packet bound"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels,wire)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=wire.id(){return Err(state("SBPro fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("SBPro decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 for (i,b) in input.chunks(packet_bytes).enumerate(){
  let n=wire.count(b.len(),i==0);
  match dec.push(packet(&budget,rate,n,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("SBPro unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("SBPro missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("SBPro decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("SBPro PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("SBPro unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("SBPro PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("SBPro unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_and_reset() {
 let b=MemoryBudget::new(32);let i=MemoryBudget::new(1024);let mut s=Session::new(32000,Wire::Four,b.clone());
 let dat=[0x01,0x23,0x45,0x67,0xfe,0xdc,0xba,0x98];
 let p=|t,n|packet(&i,32000,n,t,&dat).unwrap();s.submit(&p(0,15)).unwrap();
 assert!(matches!(s.submit(&p(15,16)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(s.submit(&p(15,16)).is_err());drop(a);assert!(s.submit(&p(16,16)).is_err());assert!(s.submit(&p(15,15)).is_err());s.submit(&p(15,16)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&p(100,15)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
 #[test]fn known_samples_and_partition(){
 for wire in [Wire::Two,Wire::Three,Wire::Four]{
 assert!(probe(&config(32000,1,wire).unwrap(),wire).is_some());assert!(probe(&config(32000,2,wire).unwrap(),wire).is_none());
 assert!(predictor(&vec![0;4097],wire,Default::default()).is_err());
 let dat=[0,0x12,0x34,0x56,0x78];
 let (h,r)=predictor(&dat,wire,Default::default()).unwrap();let (h0,mut p)=predictor(&dat[..1],wire,Default::default()).unwrap();
 let (h1,p1)=predictor(&dat[1..],wire,h0).unwrap();p.extend(p1);assert_eq!((h,r.clone()),(h1,p));
 let samples:Vec<_>=r.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
 let expected:&[i16]=match wire{Wire::Two=>&[-16384,0,512,512,512,512,0,1024,1024,2048,4096,8192,8192,10240,6144,6144,6144],Wire::Three=>&[-16384,0,0,0,128,0,0,256,128,128,512,0,0],Wire::Four=>&[-16384,128,384,768,1280,1920,3456,7040,7040]};
 assert_eq!(samples,expected);
 }
 }
}
