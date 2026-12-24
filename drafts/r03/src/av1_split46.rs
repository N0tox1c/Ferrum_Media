//! Low-overhead base-layer AV1 frame split from one complete regular-sequence
//! temporal unit. Preserve the exact OBU bytes (TD/sequence only on first part).
//! Hidden complete frame OBUs precede one shown frame or show-existing header.
//! Timing is explicitly inherited on every part; no tile assembly, entropy,
//! frame-header conformance, scalable layers or decode timestamp inference.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=512<<10;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"AV1 temporal-unit frame split")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AV1 frame split cap")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale AV1 split")}
struct Split<'a>{seq:Option<&'a[u8]>,frames:Vec<(usize,usize,bool)>}
fn inspect(b:&[u8])->Result<Split<'_>>{
 if b.is_empty()||b.len()>CAP{return Err(bad())}
 let mut pos=0;let mut start=0;let mut seq=None;let mut frames=vec![];let mut shown=false;let mut count=0;
 while pos<b.len(){
  let h=b[pos];if h&0x87!=2{return Err(bad())}let ty=(h>>3)&15;let mut i=pos+1;let mut size=0usize;let mut shift=0;
  loop{let v=*b.get(i).ok_or_else(bad)?;if shift>21{return Err(bad())}size|=usize::from(v&127)<<shift;i+=1;if v<128{if shift>0&&v==0{return Err(bad())}break}shift+=7}
  let end=i.checked_add(size).ok_or_else(cap)?;let body=b.get(i..end).ok_or_else(bad)?;
  match ty{
   2 if pos==0&&size==0=>{},
   1 if count==1&&b[0]==0x12&&size>=4&&size<=1024&&body[0]&0x18==0&&body[0]>>5<=2=>seq=Some(body),
   6|3 if b.starts_with(&[0x12,0])&&!shown&&frames.len()<16=>{
    let (visible,key)=if ty==6&&!body.is_empty()&&body[0]&0x80==0{let ft=(body[0]>>5)&3;let visible=body[0]&0x10!=0;if ft>1||ft==0&&!visible{return Err(bad())}(visible,ft==0)}
      else if ty==3&&size==1&&body[0]&0x80!=0{(true,false)}else{return Err(bad())};
    if key&&!frames.is_empty()||frames.is_empty()&&seq.is_some()&&!key{return Err(bad())}
    frames.push((start,end,key));start=end;shown=visible;
   },
   _=>return Err(bad())
  }
  pos=end;count+=1;
 }
 if !shown||frames.is_empty()||start!=b.len(){return Err(bad())}
 Ok(Split{seq,frames})
}
pub struct Filter{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,seq:Option<Vec<u8>>}
impl Filter{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{budget,stream,epoch,closed:false,seq:None}}
 pub fn transform(&mut self,p:&Packet)->Result<Vec<Packet>>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  let b=p.payload().as_slice();let info=inspect(b)?;
  if p.flags().corrupt||p.flags().discard||p.flags().key!=info.frames[0].2||!p.side_data().is_empty()||!p.metadata().is_empty(){return Err(bad())}
  let pts=p.pts().ok_or_else(bad)?;let dts=p.dts().ok_or_else(bad)?;let dur=p.duration().ok_or_else(bad)?;
  if pts.base()!=dts.base()||pts.base()!=dur.base()||dur.ticks()<=0||pts.ticks().checked_add(dur.ticks()).is_none(){return Err(bad())}
  if self.seq.is_none()&&(info.seq.is_none()||!info.frames[0].2){return Err(bad())}
  if info.seq.is_some_and(|s|self.seq.as_ref().is_some_and(|t|t.as_slice()!=s)){return Err(bad())}
  let mut out=vec![];out.try_reserve_exact(info.frames.len()).map_err(|_|cap())?;
  for (start,end,key) in info.frames{
    let position=match p.position(){Some(x)=>Some(x.checked_add(start as u64).ok_or_else(cap)?),None=>None};
    out.push(Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&b[start..end])?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position,flags:PacketFlags{key,..Default::default()}},Default::default())?)
  }
  if self.seq.is_none(){self.seq=info.seq.map(|x|x.to_vec())}Ok(out)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.budget.clone(),self.stream,e);Ok(())}
}
pub fn fixture(mut input:&[u8])->Result<Vec<u8>>{
 if input.is_empty()||input.len()>16<<20{return Err(cap())}
 let budget=MemoryBudget::new(4<<20);let s=StreamId(0);let e=Epoch(0);let tb=TimeBase::new(1,25)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_av1_split("av1_frame_split",budget.clone(),s,e)?;let mut out=vec![];
 while !input.is_empty(){let h=input.get(..12).ok_or_else(bad)?;let tick=i64::from_le_bytes(h[..8].try_into().unwrap());let n=u32::from_le_bytes(h[8..].try_into().unwrap())as usize;input=&input[12..];let b=input.get(..n).ok_or_else(bad)?;input=&input[n..];let info=inspect(b)?;
  let t=Some(Timestamp::new(tick,tb));let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new(1,tb)),flags:PacketFlags{key:info.frames[0].2,..Default::default()},..Default::default()},Default::default())?;
  for q in f.transform(&p)?{if q.pts()!=t||q.dts()!=t||q.duration()!=p.duration(){return Err(bad())}let b=q.payload().as_slice();out.extend_from_slice(&tick.to_le_bytes());out.extend_from_slice(&(b.len()as u32).to_le_bytes());out.extend_from_slice(b)}
 }
 f.finish()?;Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn delimiters_and_bounds(){assert_eq!(inspect(&[0x12,0,0x32,1,0x20,0x1a,1,0x80]).unwrap().frames,[(0,5,false),(5,8,false)]);assert!(inspect(&[0x12,0,0x32,1,0x20]).is_err());assert!(inspect(&[0x12,0,0x32,1,0x10,0x1a,1,0x80]).is_err());let mut f=Filter::new(MemoryBudget::new(1),StreamId(0),Epoch(0));assert!(f.finish().is_ok());assert!(f.finish().is_err());assert!(f.reset(Epoch(1)).is_ok())}}
