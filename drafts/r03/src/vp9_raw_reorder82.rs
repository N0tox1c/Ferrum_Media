//! VP9 Profile-0 raw single-frame reorder: one hidden inter ALTREF with
//! a future PTS and exactly one refreshed slot, then contiguous shown
//! pictures which must not overwrite that slot. Emit a show-existing
//! packet when its display tick is reached. No superframes, explicit
//! incoming show-existing, B-like multiple pending references or entropy.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=512<<10;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported VP9 raw reorder profile")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"VP9 raw reorder extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale VP9 raw reorder")}
struct Bits<'a>{b:&'a[u8],p:usize}
impl Bits<'_>{fn read(&mut self,n:usize)->Result<u32>{let mut r=0u32;for _ in 0..n{let x=*self.b.get(self.p/8).ok_or_else(bad)?;r=(r<<1)|u32::from((x>>(7-self.p%8))&1);self.p+=1}Ok(r)}}
fn inspect(b:&[u8])->Result<(bool,bool,u8)>{
 if b.len()<3||b.len()>CAP{return Err(bad())}
 let m=b[b.len()-1];if m&0xe0==0xc0{let n=2+usize::from((m&7)+1)*usize::from(((m>>3)&3)+1);if b.len()>=n&&b[b.len()-n]==m{return Err(bad())}}
 let mut r=Bits{b,p:0};if r.read(2)?!=2||r.read(2)?!=0||r.read(1)?!=0{return Err(bad())}
 let key=r.read(1)?==0;let show=r.read(1)?!=0;let err=r.read(1)?!=0;
 if key{if !show||r.read(24)?!=0x498342{return Err(bad())}return Ok((true,true,255))}
 if !show&&r.read(1)?!=0{return Err(bad())}if !err{r.read(2)?;}
 let mask=r.read(8)?as u8;if r.p>=b.len()*8{return Err(bad())}Ok((false,show,mask))
}
pub struct Filter{budget:MemoryBudget,stream:StreamId,epoch:Epoch,clock:TimeBase,closed:bool,next:Option<i64>,pending:Option<(i64,u8)>}
impl Filter{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch,clock:TimeBase)->Self{Self{budget,stream,epoch,clock,closed:false,next:None,pending:None}}
 pub fn transform(&mut self,p:&Packet)->Result<Vec<Packet>>{
 if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
 if p.flags().corrupt||p.flags().discard||!p.side_data().is_empty()||p.duration()!=Some(Timestamp::new(1,self.clock)){return Err(bad())}
 let t=p.pts().ok_or_else(bad)?;if t.base()!=self.clock||p.dts().is_some_and(|v|v.base()!=self.clock){return Err(bad())}
 let (key,show,mask)=inspect(p.payload().as_slice())?;
 if p.flags().key!=key||key!=self.next.is_none(){return Err(bad())}
 let mut next=self.next.unwrap_or(t.ticks());let mut pending=self.pending;
 let mut out=Vec::new();out.try_reserve_exact(2).map_err(|_|cap())?;
 if !show{
 if pending.is_some()||mask.count_ones()!=1||t.ticks()<=next||t.ticks().checked_sub(next).is_none_or(|v|v>7){return Err(bad())}
 pending=Some((t.ticks(),mask.trailing_zeros()as u8));out.push(p.clone());
 }else{
 if t.ticks()!=next||pending.is_some_and(|(_,slot)|mask&(1<<slot)!=0){return Err(bad())}
 next=next.checked_add(1).ok_or_else(cap)?;out.push(p.clone());
 if let Some((pts,slot))=pending{if pts<next{return Err(bad())}if pts==next{
 let stamp=Timestamp::new(pts,self.clock);
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&[0x88|slot,0])?,PacketHeader{pts:Some(stamp),dts:Some(stamp),duration:Some(Timestamp::new(0,self.clock)),..Default::default()},Default::default())?;
 out.push(q);pending=None;next=next.checked_add(1).ok_or_else(cap)?;
 }}
 }
 self.next=Some(next);self.pending=pending;Ok(out)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.next.is_none()||self.pending.is_some(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.budget.clone(),self.stream,e,self.clock);Ok(())}
}
/// Repeated LE i64 PTS + LE u32 size + key u8 + raw frame; same record
/// structure for outputs, with synthesized packets explicitly key=false.
pub fn fixture(mut input:&[u8])->Result<Vec<u8>>{
 if input.is_empty()||input.len()>16<<20{return Err(cap())}let budget=MemoryBudget::new(CAP*2);let s=StreamId(0);let e=Epoch(0);let clock=TimeBase::new(1,25)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_vp9_raw82("vp9_raw_reorder",budget.clone(),s,e,clock)?;let mut pos=0u64;let mut out=Vec::new();
 while !input.is_empty(){let h=input.get(..13).ok_or_else(bad)?;input=&input[13..];let pts=i64::from_le_bytes(h[..8].try_into().unwrap());let n=u32::from_le_bytes(h[8..12].try_into().unwrap())as usize;if h[12]>1{return Err(bad())}
 let b=input.get(..n).ok_or_else(bad)?;input=&input[n..];let t=Timestamp::new(pts,clock);
 let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:Some(t),dts:Some(t),duration:Some(Timestamp::new(1,clock)),position:Some(pos),flags:PacketFlags{key:h[12]!=0,..Default::default()}},Default::default())?;
 for q in f.transform(&p)?{let d=q.payload().as_slice();out.try_reserve(13+d.len()).map_err(|_|cap())?;out.extend_from_slice(&q.pts().ok_or_else(bad)?.ticks().to_le_bytes());out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.push(u8::from(q.flags().key));out.extend_from_slice(d)}pos+=n as u64;
 }f.finish()?;Ok(out)
}
#[test]fn prefix_and_epoch(){
 let c=TimeBase::new(1,25).unwrap();let s=StreamId(0);let e=Epoch(0);let budget=MemoryBudget::new(128);
 let p=|v:&[u8],t:i64,key:bool|Packet::new(s,e,SharedBytes::copy_from_slice(&budget,v).unwrap(),PacketHeader{pts:Some(Timestamp::new(t,c)),dts:Some(Timestamp::new(t,c)),duration:Some(Timestamp::new(1,c)),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default()).unwrap();
 let mut f=Filter::new(budget.clone(),s,e,c);assert_eq!(f.transform(&p(&[0x82,0x49,0x83,0x42,1],0,true)).unwrap().len(),1);
 assert_eq!(f.transform(&p(&[0x84,0,0x80,0x68],2,false)).unwrap().len(),1);
 let q=f.transform(&p(&[0x86,0,0x40,0x94],1,false)).unwrap();assert_eq!(q.len(),2);assert_eq!(q[1].payload().as_slice(),[0x8a,0]);assert_eq!(q[1].duration().unwrap().ticks(),0);assert_eq!(q[1].pts().unwrap().ticks(),2);f.finish().unwrap();assert!(f.reset(e).is_err());f.reset(Epoch(1)).unwrap();assert!(f.transform(&p(&[0x82,0x49,0x83,0x42,1],0,true)).is_err())
}
