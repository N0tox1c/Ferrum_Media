//! Video timestamp correction, the bounded setts expression profile
//! pts=PTS*K+B:dts=DTS*K+B:duration=DURATION*K. Native exact integral
//! arithmetic, same negotiated clock on every packet. No expression engine,
//! floating rounding, inferred timing, timebase change or dependent side-data.
use fm_core::{Epoch,ErrorKind,MediaError,MemoryBudget,Packet,Result,SharedBytes,StreamId,TimeBase,Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags,PacketAnnotations};
const INPUT_LIMIT:i64=1<<47;
const CAP:usize=16<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"setts explicit known integral packet timing or options")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale setts filter")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"setts fixture extent")}
pub struct Filter{scale:i64,offset:i64,clock:TimeBase,stream:StreamId,epoch:Epoch,closed:bool}
impl Filter{
 pub fn new(scale:i64,offset:i64,clock:TimeBase,stream:StreamId,epoch:Epoch)->Result<Self>{
  if !(1..=16).contains(&scale)||i32::try_from(offset).is_err(){return Err(bad())}
  Ok(Self{scale,offset,clock,stream,epoch,closed:false})
 }
 fn map(&self,t:Option<Timestamp>,add:i64)->Result<Timestamp>{
  let t=t.ok_or_else(bad)?;
  if t.base()!=self.clock||t.ticks() < -INPUT_LIMIT || t.ticks()>INPUT_LIMIT{return Err(bad())}
  // The range and integer scale bound intermediates below 2^53, exactly
  // representable in both Rust integer arithmetic and the FFmpeg evaluator.
  Ok(Timestamp::new(t.ticks()*self.scale+add,self.clock))
 }
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  if p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}
  let pts=Some(self.map(p.pts(),self.offset)?);let dts=Some(self.map(p.dts(),self.offset)?);let duration=Some(self.map(p.duration(),0)?);
  let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
  Packet::new(self.stream,self.epoch,p.payload().clone(),PacketHeader{pts,dts,duration,position:p.position(),flags:p.flags()},tags)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}self.epoch=e;self.closed=false;Ok(())}
}
/// Repeated LE i64 pts,dts,duration + LE u32 size + u8 key + payload.
pub fn fixture(scale:i64,offset:i64,num:u32,den:u32,mut b:&[u8])->Result<Vec<u8>>{
 if b.is_empty()||b.len()>CAP{return Err(cap())}
 let clock=TimeBase::new(num,den)?;let s=StreamId(0);let e=Epoch(0);let budget=MemoryBudget::new(CAP);let mut pos=0u64;let mut output=Vec::new();output.try_reserve_exact(b.len()).map_err(|_|cap())?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_setts("setts",scale,offset,clock,s,e)?;
 while !b.is_empty(){
  let h=b.get(..29).ok_or_else(bad)?;
  let t=|i:usize| i64::from_le_bytes(h[i..i+8].try_into().unwrap());
  let stamp=|i:usize|{let v=t(i);if v==i64::MIN{None}else{Some(Timestamp::new(v,clock))}};
  let n=u32::from_le_bytes(h[24..28].try_into().unwrap())as usize;
  if h[28]>1||n==0{return Err(bad())}
  b=&b[29..];let raw=b.get(..n).ok_or_else(bad)?;b=&b[n..];
  let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,raw)?,PacketHeader{pts:stamp(0),dts:stamp(8),duration:stamp(16),position:Some(pos),flags:PacketFlags{key:h[28]!=0,..Default::default()}},Default::default())?;
  let q=f.transform(&p)?;
  if q.payload().as_slice().as_ptr()!=p.payload().as_slice().as_ptr()||q.position()!=p.position()||q.flags()!=p.flags(){return Err(bad())}
  for t in [q.pts(),q.dts(),q.duration()]{let t=t.ok_or_else(bad)?;if t.base()!=clock{return Err(bad())}output.extend_from_slice(&t.ticks().to_le_bytes())}
  output.extend_from_slice(&h[24..]);output.extend_from_slice(q.payload().as_slice());pos+=n as u64;
 }
 f.finish()?;Ok(output)
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn exact_bounded_signed_and_zero_duration(){
  let c=TimeBase::new(1,1000).unwrap();
  let stamp=|x|Some(Timestamp::new(x,c));
  let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&MemoryBudget::new(1),&[7]).unwrap(),PacketHeader{pts:stamp(3),dts:stamp(-2),duration:stamp(0),..Default::default()},Default::default()).unwrap();
  let mut f=Filter::new(3,-5,c,StreamId(0),Epoch(0)).unwrap();
  let q=f.transform(&p).unwrap();assert_eq!((q.pts(),q.dts(),q.duration()),(stamp(4),stamp(-11),stamp(0)));assert_eq!(q.payload().as_slice().as_ptr(),p.payload().as_slice().as_ptr());
  f.finish().unwrap();assert!(f.transform(&p).is_err());assert!(f.reset(Epoch(0)).is_err());f.reset(Epoch(1)).unwrap();assert!(f.transform(&p).is_err());
  assert!(Filter::new(17,0,c,StreamId(0),Epoch(0)).is_err());
 }
 #[test]fn rejects_unknown_mixed_side_data_and_outside_exact_range(){
  let c=TimeBase::new(1,1000).unwrap();let mut f=Filter::new(16,i32::MAX as i64,c,StreamId(0),Epoch(0)).unwrap();
  let h=PacketHeader{pts:Some(Timestamp::new(1,c)),dts:Some(Timestamp::new(-1,c)),duration:Some(Timestamp::new(1,c)),..Default::default()};
  let p=|h,a|Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&MemoryBudget::new(1),&[7]).unwrap(),h,a).unwrap();
  for head in [PacketHeader{pts:None,..h},PacketHeader{dts:Some(Timestamp::new(1,TimeBase::new(1,25).unwrap())),..h},PacketHeader{pts:Some(Timestamp::new(INPUT_LIMIT+1,c)),..h}] {
   assert!(f.transform(&p(head,Default::default())).is_err());
  }
  let mut a=PacketAnnotations::default();a.push_side(fm_core::packet::SideData{kind:fm_core::packet::SideDataKind::SkipSamples,data:SharedBytes::copy_from_slice(&MemoryBudget::new(1),&[0]).unwrap()}).unwrap();
  assert!(f.transform(&p(h,a)).is_err());
 }
}
