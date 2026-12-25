//! Native RoQ DPCM encoder, exact 22050 Hz mono/stereo; first chunk up to eight 735-frame blocks, continuation 735. Signed square deltas, no padded partial frames.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Encoder, PullOutcome, SubmitStatus, PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,EncodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use fm_core::stream::StreamOptions;

const ID:&str="native.roq_dpcm.encode";
const MAX_BLOCKS:usize=64;
const UNIT:usize=735;
pub const MAX_FIXTURE_BYTES:usize=MAX_BLOCKS*UNIT*4;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}

fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked RoQ rate")}
fn probe(c:&OpenConfig)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="roq_dpcm"||c.direction()!=Direction::Encode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|*r==22050)?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&matches!(a.channels,Some(1|2))&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,ch:u16,budget:MemoryBudget,hist:[i32;2],out:Option<Packet>,next:Option<(StreamId,Epoch,i64)>,drain:bool,short_first:bool}
impl Session{fn new(rate:u32,ch:u16,budget:MemoryBudget)->Self{Self{rate,ch,budget,hist:[0;2],out:None,next:None,drain:false,short_first:false}}}
fn encode_block(pcm:&[u8],ch:usize,mut h:[i32;2])->([i32;2],Vec<u8>){
 let anchor=if ch==1{h[0] as i16 as u16}else{
  h[0]&=!255;h[1]&=!255;
  ((h[0] as u16)&0xff00)|((h[1] as u16)>>8)
 };
 let mut wire=Vec::with_capacity(pcm.len()/2+8);
 wire.extend((0x101f+ch as u16).to_le_bytes());wire.extend((pcm.len() as u32/2).to_le_bytes());wire.extend(anchor.to_le_bytes());
 for(i,v)in pcm.chunks_exact(2).enumerate(){
  let target=i32::from(i16::from_le_bytes([v[0],v[1]]));
  let p=&mut h[i%ch];let d=target-*p;let mag=d.abs();let sign=if d<0{-1}else{1};
  let mut q=0i32;
  // Midpoints between adjacent integer squares are half-integers:
  // binary search nearest square (there is no tie).
  let mut hi=127;
  while q<hi{let m=(q+hi)/2;if mag>m*m+m{q=m+1}else{hi=m}}
  if !(-32768..=32767).contains(&(*p+sign*q*q)){q-=1}
  *p+=sign*q*q;wire.push(q as u8|if d<0{128}else{0});
 }
 (h,wire)
}
impl CodecBackend<Frame,Packet> for Session{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.drain{return Err(state("RoQ encoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let Frame::Audio(a)=f else{return Err(no("RoQ host audio required"))};
  let d=a.desc();
  let ch=usize::from(self.ch);let n=d.samples_per_channel;
  if self.short_first||d.rate!=self.rate||d.channels!=if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}||n==0||n%UNIT!=0||n>8*UNIT||(self.next.is_some()&&n!=UNIT)||d.packing!=PcmLayout::Interleaved||a.format()!=SampleId::S16Le||a.bytes().len()!=n*ch*2{return Err(no("RoQ PCM geometry"))}
  if !f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("RoQ frame annotations"))}
  let pts=f.pts().ok_or_else(||bad("RoQ PTS required"))?;
  if pts.base()!=clock(self.rate)||f.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(f.stream(),f.epoch(),pts.ticks())){return Err(bad("RoQ clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("RoQ clock overflow"))?;
  if n*ch+8>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("RoQ packet quota"))}
  let(hist,wire)=encode_block(a.bytes(),ch,self.hist);
  self.out=Some(Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&wire)?,
   PacketHeader{pts:Some(pts),dts:Some(pts),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
  self.short_first=self.next.is_none()&&n<8*UNIT;self.hist=hist;self.next=Some((f.stream(),f.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.ch,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let (rate,ch)=probe(c).ok_or_else(||no("RoQ profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"roq_dpcm".into(),vec![],MediaKind::Audio,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"roq_dpcm",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)
}

fn frame(b:&MemoryBudget,rate:u32,ch:u16,t:i64,bytes:&[u8])->Result<Frame>{
 let pts=Some(Timestamp::new(t,clock(rate)));let n=bytes.len()/usize::from(ch)/2;
 Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),pts,
  AudioDesc{rate,channels:if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved},
  SampleId::S16Le,SharedBytes::copy_from_slice(b,bytes)?,FrameAnnotations::new(Some(Timestamp::new(n as i64,clock(rate))),Default::default())?)?))
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if rate!=22050||!matches!(channels,1|2){return Err(no("RoQ fixed mono/stereo 22050"))}
 let ch=usize::from(channels);let unit=UNIT*ch*2;
 if input.is_empty()||input.len()%unit!=0||input.len()/unit>MAX_BLOCKS{return Err(bad("RoQ whole bounded PCM units required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("RoQ fixture wrong provider"))}
 let Instance::Encode(mut enc)=chosen.open()?.instance else{return Err(state("RoQ encoder missing"))};
 let mut raw=Vec::new();
 let mut left=input;let mut t=pts;let mut first=true;
 while !left.is_empty(){
  let size=left.len().min(if first{unit*8}else{unit});first=false;
  let (b,rest)=left.split_at(size);left=rest;
  let n=b.len()/ch/2;
  match enc.push(frame(&budget,rate,channels,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("RoQ unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(pkt)=enc.pull()?else{return Err(state("RoQ missing coded packet"))};
  if pkt.pts()!=Some(Timestamp::new(t,clock(rate)))||pkt.dts()!=pkt.pts()||pkt.duration()!=Some(Timestamp::new(n as i64,clock(rate)))||pkt.stream()!=StreamId(0)||pkt.epoch()!=Epoch(0)||!pkt.flags().key||pkt.payload().len()!=8+n*ch{return Err(state("RoQ coded packet contract mismatch"))}
  raw.extend_from_slice(pkt.payload().as_slice());t=t.checked_add(n as i64).ok_or_else(||bad("RoQ PTS overflow"))?;
  if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("RoQ unexpected output"))}
 }
 enc.finish()?;if !matches!(enc.pull()?,PullOutcome::Eof){return Err(state("RoQ unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_quota_and_reset(){
 let b=MemoryBudget::new(8+8*UNIT);let i=MemoryBudget::new(64*1024);let mut s=Session::new(22050,1,b.clone());
 let dat:Vec<_>=(0..8*UNIT).flat_map(|x|((x*2178) as i16).to_le_bytes()).collect();
 let p=|t|frame(&i,22050,1,t,&dat).unwrap();s.submit(&p(0)).unwrap();
 assert!(matches!(s.submit(&p(8*UNIT as i64)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(pkt)=s.receive().unwrap()else{panic!()};let first=pkt.payload().as_slice().to_vec();
 let q=|t|frame(&i,22050,1,t,&dat[..2*UNIT]).unwrap();
 assert!(s.submit(&q(8*UNIT as i64)).is_err());drop(pkt);assert!(s.submit(&q(8*UNIT as i64+1)).is_err());s.submit(&q(8*UNIT as i64)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&p(100)).unwrap();let PullOutcome::Item(q)=s.receive().unwrap()else{panic!()};assert_eq!(q.payload().as_slice(),first);
 }
 #[test]fn anchor_and_limits(){
 let(h,b)=encode_block(&[0;4],2,[1628,-30]);assert_eq!(&b[..8],&[0x21,0x10,2,0,0,0,0xff,0x06]);assert!(h[0].abs()<50);assert!(h[1].abs()<50);
 let(h,_)=encode_block(&i16::MIN.to_le_bytes(),1,[-17940,0]);assert!(h[0]>=-32768);
 assert!(probe(&config(22050,2).unwrap()).is_some());assert!(probe(&config(22051,2).unwrap()).is_none());
 }
}
