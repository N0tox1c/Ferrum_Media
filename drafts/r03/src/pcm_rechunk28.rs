//! Bounded PCM rechunk (no pad), contiguous explicit sample clock.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"PCM rechunk unsupported clock, shape or metadata")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale PCM rechunk")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"PCM rechunk extent")}
pub struct Rechunk{stride:usize,n:usize,base:TimeBase,budget:MemoryBudget,stream:StreamId,epoch:Epoch,next:Option<i64>,tail:Option<SharedBytes>,closed:bool}
impl Rechunk{
 pub fn new(channels:u16,rate:u32,samples:usize,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Result<Self>{
  if !matches!(channels,1|2)||!(6000..=192000).contains(&rate)||!(1..=8192).contains(&samples){return Err(bad());}
  Ok(Self{stride:usize::from(channels)*2,n:samples,base:TimeBase::new(1,rate)?,budget,stream,epoch,next:None,tail:None,closed:false})
 }
 fn packet(&self,b:&[u8],pts:i64)->Result<Packet>{
  let t=Some(Timestamp::new(pts,self.base));
  Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,b)?,PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new((b.len()/self.stride) as i64,self.base)),position:None,flags:PacketFlags{key:true,..Default::default()}},Default::default())
 }
 pub fn transform(&mut self,p:&Packet)->Result<Vec<Packet>>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state());}
  let b=p.payload().as_slice();if b.is_empty()||b.len()>65536||b.len()%self.stride!=0||p.flags().corrupt||p.flags().discard||!p.flags().key||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(bad());}
  let pts=p.pts().ok_or_else(bad)?;let n=(b.len()/self.stride) as i64;
  if pts.base()!=self.base||p.dts()!=Some(pts)||p.duration()!=Some(Timestamp::new(n,self.base))||self.next.is_some_and(|x|x!=pts.ticks()){return Err(bad());}
  let next=pts.ticks().checked_add(n).ok_or_else(limit)?;
  let t=self.tail.as_ref().map_or(&[][..],|x|x.as_slice());
  let mut start=pts.ticks().checked_sub((t.len()/self.stride) as i64).ok_or_else(limit)?;
  let unit=self.n*self.stride;let extent=t.len()+b.len();if extent/unit>4096{return Err(limit());}
  let mut all=Vec::with_capacity(extent);all.extend_from_slice(t);all.extend_from_slice(b);
  let mut chunks=all.chunks_exact(unit);let mut out=Vec::with_capacity(extent/unit);
  for x in &mut chunks{out.push(self.packet(x,start)?);start=start.checked_add(self.n as i64).ok_or_else(limit)?;}
  let tail=chunks.remainder();let new=if tail.is_empty(){None}else{Some(SharedBytes::copy_from_slice(&self.budget,tail)?)};
  self.tail=new;self.next=Some(next);Ok(out)
 }
 pub fn finish(&mut self)->Result<Option<Packet>>{
  if self.closed{return Err(state());}
  let out=if let Some(t)=&self.tail{Some(self.packet(t.as_slice(),self.next.unwrap().checked_sub((t.len()/self.stride) as i64).ok_or_else(limit)?)?)}else{None};
  self.tail=None;self.closed=true;Ok(out)
 }
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state());}self.epoch=e;self.next=None;self.closed=false;self.tail=None;Ok(())}
}
pub fn fixture(rate:u32,channels:u16,samples:usize,mut input:&[u8])->Result<Vec<u8>>{
 let budget=MemoryBudget::new(8*1024*1024);let s=StreamId(0);let e=Epoch(0);let mut f=crate::bsf::BsfCatalog::new()?.open_pcm_rechunk("pcm_rechunk",channels,rate,samples,budget.clone(),s,e)?;let base=TimeBase::new(1,rate)?;
 let mut result=Vec::new();let mut input_pts=0i64;let mut output_pts=0i64;
 let mut emit=|p:Packet|->Result<()>{
  let b=p.payload().as_slice();let n=(b.len()/(usize::from(channels)*2)) as i64;
  if p.pts()!=Some(Timestamp::new(output_pts,base))||p.dts()!=p.pts()||p.duration()!=Some(Timestamp::new(n,base)){return Err(bad());}
  output_pts+=n;result.extend_from_slice(&(b.len() as u32).to_le_bytes());result.extend_from_slice(b);Ok(())
 };
 if input.is_empty()||input.len()>2*1024*1024{return Err(limit());}
 while !input.is_empty(){let hdr=input.get(..4).ok_or_else(bad)?;let len=u32::from_le_bytes(hdr.try_into().unwrap()) as usize;input=&input[4..];let b=input.get(..len).ok_or_else(bad)?;input=&input[len..];
 let n=(b.len()/(usize::from(channels)*2)) as i64;let t=Some(Timestamp::new(input_pts,base));
 let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new(n,base)),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 for q in f.transform(&p)?{emit(q)?;} input_pts+=n;
 }
 if let Some(q)=f.finish()?{emit(q)?;}if input_pts!=output_pts{return Err(bad());}Ok(result)
}
#[cfg(test)]
mod tests{
use super::*;
#[test]fn carry_gap_reset(){let budget=MemoryBudget::new(128);let s=StreamId(0);let e=Epoch(0);let base=TimeBase::new(1,8000).unwrap();
 let p=|pts:i64| Packet::new(s,e,SharedBytes::copy_from_slice(&budget,&[1,2,3,4]).unwrap(),PacketHeader{pts:Some(Timestamp::new(pts,base)),dts:Some(Timestamp::new(pts,base)),duration:Some(Timestamp::new(2,base)),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default()).unwrap();
 let mut f=Rechunk::new(1,8000,3,budget.clone(),s,e).unwrap();assert!(f.transform(&p(-5)).unwrap().is_empty());assert!(f.transform(&p(9)).is_err());let a=f.transform(&p(-3)).unwrap();assert_eq!(a[0].pts(),Some(Timestamp::new(-5,base)));assert_eq!(a[0].payload().as_slice(),[1,2,3,4,1,2]);let o=f.finish().unwrap().unwrap();assert_eq!(o.payload().as_slice(),[3,4]);assert_eq!(o.pts(),Some(Timestamp::new(-2,base)));assert!(f.finish().is_err());f.reset(Epoch(1)).unwrap();assert!(f.transform(&p(1)).is_err());}
}
