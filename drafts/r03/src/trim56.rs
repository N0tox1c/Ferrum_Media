//! Whole-packet trim BSF on a monotonic, non-reordered, all-key video stream.
//! Half-open absolute ranges in packet index or timestamp ticks; exact
//! millisecond conversion when integral in the clock. No packet rewriting,
//! relative positions, preroll, non-key pictures or container trim claims.
use fm_core::{Epoch,ErrorKind,MediaError,MemoryBudget,Packet,Result,SharedBytes,StreamId,TimeBase,Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub enum Mode{Index,Pts,Dts,MillisecondsPts,MillisecondsDts}
const CAP:usize=16<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"trim requires whole-key monotonic packets and an exact half-open range")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale trim filter")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"trim fixture extent")}
fn ms(v:i64,c:TimeBase)->Result<i64>{
 let n=i128::from(v)*i128::from(c.den());let d=1000*i128::from(c.num());
 if n%d!=0{return Err(bad())}i64::try_from(n/d).map_err(|_|bad())
}
pub struct Filter{start:i64,end:i64,mode:Mode,clock:TimeBase,stream:StreamId,epoch:Epoch,index:i64,last_end:Option<i64>,closed:bool}
impl Filter{
 pub fn new(mode:Mode,start:i64,end:i64,clock:TimeBase,stream:StreamId,epoch:Epoch)->Result<Self>{
  if start>=end||mode==Mode::Index&&start<0{return Err(bad())}
  let (start,end)=if matches!(mode,Mode::MillisecondsPts|Mode::MillisecondsDts){(ms(start,clock)?,ms(end,clock)?)}else{(start,end)};
  Ok(Self{start,end,mode,clock,stream,epoch,index:0,last_end:None,closed:false})
 }
 pub fn transform(&mut self,p:&Packet)->Result<Option<Packet>>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  if !p.flags().key||p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}
  let (pts,dts,duration)=(p.pts().ok_or_else(bad)?,p.dts().ok_or_else(bad)?,p.duration().ok_or_else(bad)?);
  if pts.base()!=self.clock||dts.base()!=self.clock||duration.base()!=self.clock||pts!=dts||duration.ticks()<=0||self.last_end.is_some_and(|x|pts.ticks()<x){return Err(bad())}
  let next_end=pts.ticks().checked_add(duration.ticks()).ok_or_else(bad)?;
  let idx=self.index.checked_add(1).ok_or_else(bad)?;
  let value=if self.mode==Mode::Index{self.index}else{pts.ticks()};
  let keep=value>=self.start&&value<self.end;
  self.index=idx;self.last_end=Some(next_end);
  Ok(if keep{Some(p.clone())}else{None})
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}self.epoch=e;self.closed=false;self.index=0;self.last_end=None;Ok(())}
}
/// Repeated LE i64 pts,dts,duration + LE u32 size + u8 key + payload.
pub fn fixture(mode:Mode,start:i64,end:i64,num:u32,den:u32,mut b:&[u8])->Result<Vec<u8>>{
 if b.is_empty()||b.len()>CAP{return Err(cap())}
 let clock=TimeBase::new(num,den)?;let s=StreamId(0);let e=Epoch(0);let budget=MemoryBudget::new(CAP);let mut pos=0u64;let mut output=Vec::new();output.try_reserve_exact(b.len()).map_err(|_|cap())?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_trim("trim",mode,start,end,clock,s,e)?;
 while !b.is_empty(){
  let h=b.get(..29).ok_or_else(bad)?;
  let t=|i:usize| i64::from_le_bytes(h[i..i+8].try_into().unwrap());
  let stamp=|i:usize|{let v=t(i);if v==i64::MIN{None}else{Some(Timestamp::new(v,clock))}};
  let n=u32::from_le_bytes(h[24..28].try_into().unwrap())as usize;
  if h[28]>1||n==0{return Err(bad())}
  b=&b[29..];let raw=b.get(..n).ok_or_else(bad)?;b=&b[n..];
  let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,raw)?,PacketHeader{pts:stamp(0),dts:stamp(8),duration:stamp(16),position:Some(pos),flags:PacketFlags{key:h[28]!=0,..Default::default()}},Default::default())?;
  if let Some(q)=f.transform(&p)?{
   if q.payload().as_slice().as_ptr()!=p.payload().as_slice().as_ptr()||q.position()!=p.position()||q.flags()!=p.flags()||q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration(){return Err(bad())}
   output.extend_from_slice(h);output.extend_from_slice(q.payload().as_slice());
  }pos+=n as u64;
 }
 f.finish()?;Ok(output)
}
#[cfg(test)]mod tests{use super::*;
 fn pack(pts:i64,key:bool,e:Epoch)->Packet{let c=TimeBase::new(1,1000).unwrap();let t=Some(Timestamp::new(pts,c));Packet::new(StreamId(0),e,SharedBytes::copy_from_slice(&MemoryBudget::new(1),&[7]).unwrap(),PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new(10,c)),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default()).unwrap()}
 #[test]fn ranges_atomic_fail_and_reset(){
  let c=TimeBase::new(1,1000).unwrap();let mut f=Filter::new(Mode::Index,1,3,c,StreamId(0),Epoch(0)).unwrap();
  assert!(f.transform(&pack(0,true,Epoch(0))).unwrap().is_none());
  assert!(f.transform(&pack(9,true,Epoch(0))).is_err());assert!(f.transform(&pack(10,false,Epoch(0))).is_err());
  let p=pack(10,true,Epoch(0));let q=f.transform(&p).unwrap().unwrap();assert_eq!(q.payload().as_slice().as_ptr(),p.payload().as_slice().as_ptr());
  assert!(f.transform(&pack(20,true,Epoch(0))).unwrap().is_some());assert!(f.transform(&pack(30,true,Epoch(0))).unwrap().is_none());
  f.finish().unwrap();assert!(f.transform(&p).is_err());assert!(f.reset(Epoch(0)).is_err());f.reset(Epoch(1)).unwrap();assert!(f.transform(&p).is_err());assert!(f.transform(&pack(-10,true,Epoch(1))).unwrap().is_none());
 }
 #[test]fn exact_msec_range_and_straddling_packets(){
  let c=TimeBase::new(1,1000).unwrap();let mut f=Filter::new(Mode::MillisecondsPts,1,21,c,StreamId(0),Epoch(0)).unwrap();
  for t in [0,10,20,30]{assert_eq!(f.transform(&pack(t,true,Epoch(0))).unwrap().is_some(),matches!(t,10|20))}
  assert!(Filter::new(Mode::MillisecondsPts,1,21,TimeBase::new(1,25).unwrap(),StreamId(0),Epoch(0)).is_err());
 }
}
