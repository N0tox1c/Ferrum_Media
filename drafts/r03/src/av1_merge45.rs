//! Low-overhead AV1 temporal-unit merge from caller-aligned complete frame
//! OBUs: leading TD with optional regular sequence header, then hidden frame
//! packets followed by one shown frame (or one-byte show-existing header).
//! Does not parse entropy, general frame header/tile groups or scalability.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=512<<10;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"AV1 temporal-unit packet merge")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AV1 frame merge cap")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale AV1 merge")}
struct Part<'a>{td:bool,seq:Option<&'a[u8]>,shown:bool,key:bool}
fn inspect(mut b:&[u8])->Result<Part<'_>>{
 if b.is_empty()||b.len()>CAP{return Err(bad())}
 let mut td=false;let mut seq=None;let mut picture=None;let mut count=0;
 while !b.is_empty(){let h=b[0];if h&0x87!=2{return Err(bad())}let ty=(h>>3)&15;let mut i=1;let mut size=0usize;let mut shift=0;
  loop{let v=*b.get(i).ok_or_else(bad)?;if shift>21{return Err(bad())}size|=usize::from(v&127)<<shift;i+=1;if v<128{if shift>0&&v==0{return Err(bad())}break}shift+=7}
  let body=b.get(i..i.checked_add(size).ok_or_else(cap)?).ok_or_else(bad)?;b=&b[i+size..];
  match ty{
   2 if count==0&&size==0=>td=true,
   1 if td&&count==1&&size>=4&&size<=1024&&body[0]&0x18==0&&body[0]>>5<=2=>seq=Some(body),
   6 if picture.is_none()&&!body.is_empty()&&body[0]&0x80==0=>{let ft=(body[0]>>5)&3;let shown=body[0]&0x10!=0;if ft>1||ft==0&&!shown{return Err(bad())}picture=Some((shown,ft==0))},
   3 if picture.is_none()&&size==1&&body[0]&0x80!=0=>picture=Some((true,false)),
   _=>return Err(bad())
  }
  count+=1;if picture.is_some()&&!b.is_empty(){return Err(bad())}
 }
 let (shown,key)=picture.ok_or_else(bad)?;if seq.is_some()&&!key{return Err(bad())}
 Ok(Part{td,seq,shown,key})
}
pub struct Merge{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,seq:Option<Vec<u8>>,parts:Vec<Packet>,bytes:usize,shown:bool}
impl Merge{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{budget,stream,epoch,closed:false,seq:None,parts:vec![],bytes:0,shown:false}}
 fn emit(&mut self)->Result<Packet>{
  if !self.shown||self.parts.is_empty(){return Err(bad())}
  let p=&self.parts[0];let mut bytes=Vec::new();bytes.try_reserve_exact(self.bytes).map_err(|_|cap())?;
  for q in &self.parts{bytes.extend_from_slice(q.payload().as_slice())}
  let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&bytes)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},Default::default())?;
  self.parts.clear();self.bytes=0;self.shown=false;Ok(q)
 }
 pub fn transform(&mut self,p:&Packet)->Result<Option<Packet>>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  let b=p.payload().as_slice();let info=inspect(b)?;
  if p.flags().corrupt||p.flags().discard||p.flags().key!=info.key||!p.side_data().is_empty()||!p.metadata().is_empty(){return Err(bad())}
  let pts=p.pts().ok_or_else(bad)?;let dts=p.dts().ok_or_else(bad)?;let dur=p.duration().ok_or_else(bad)?;
  if pts.base()!=dts.base()||pts.base()!=dur.base()||dur.ticks()<=0||pts.ticks().checked_add(dur.ticks()).is_none(){return Err(bad())}
  if self.seq.is_none()&&(!info.td||info.seq.is_none()||!info.key){return Err(bad())}
  if info.seq.is_some_and(|s|self.seq.as_ref().is_some_and(|t|t.as_slice()!=s)){return Err(bad())}
  if !info.td{let a=self.parts.first().ok_or_else(bad)?;if self.shown||info.key||a.pts()!=p.pts()||a.dts()!=p.dts()||a.duration()!=p.duration(){return Err(bad())}}
  let n=if info.td{b.len()}else{self.bytes.checked_add(b.len()).ok_or_else(cap)?};
  if n>CAP||!info.td&&self.parts.len()>=16{return Err(cap())}
  let mut output=None;
  // Copy new packet before mutating retained unit, so quota errors are retry-safe.
  let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,b)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},Default::default())?;
  if info.td&&!self.parts.is_empty(){output=Some(self.emit()?)}
  if self.seq.is_none(){self.seq=info.seq.map(|x|x.to_vec())}
  self.parts.push(q);self.bytes=n;self.shown=info.shown;Ok(output)
 }
 pub fn finish(&mut self)->Result<Option<Packet>>{if self.closed{return Err(state())}let out=if self.parts.is_empty(){None}else{Some(self.emit()?)};self.closed=true;Ok(out)}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.budget.clone(),self.stream,e);Ok(())}
}
pub fn fixture(mut input:&[u8])->Result<Vec<u8>>{
 if input.is_empty()||input.len()>16<<20{return Err(cap())}
 let budget=MemoryBudget::new(4<<20);let s=StreamId(0);let e=Epoch(0);let tb=TimeBase::new(1,25)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_av1_merge("av1_frame_merge",budget.clone(),s,e)?;let mut out=vec![];
 let mut append=|q:Packet|->Result<()>{let b=q.payload().as_slice();let pts=q.pts().ok_or_else(bad)?;if q.dts()!=Some(pts)||q.duration()!=Some(Timestamp::new(1,tb)){return Err(bad())}out.extend_from_slice(&pts.ticks().to_le_bytes());out.extend_from_slice(&(b.len()as u32).to_le_bytes());out.extend_from_slice(b);Ok(())};
 while !input.is_empty(){let h=input.get(..12).ok_or_else(bad)?;let tick=i64::from_le_bytes(h[..8].try_into().unwrap());let n=u32::from_le_bytes(h[8..].try_into().unwrap())as usize;input=&input[12..];let b=input.get(..n).ok_or_else(bad)?;input=&input[n..];let info=inspect(b)?;
  let t=Some(Timestamp::new(tick,tb));let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new(1,tb)),flags:PacketFlags{key:info.key,..Default::default()},..Default::default()},Default::default())?;
  if let Some(q)=f.transform(&p)?{append(q)?}
 }
 if let Some(q)=f.finish()?{append(q)?}Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn delimiters_and_bounds(){assert!(inspect(&[0x12,0,0x32,1,0x10]).unwrap().key);assert!(inspect(&[0x12,0,0x32,1,0x20]).is_ok());assert!(inspect(&[0x1a,1,0x80]).unwrap().shown);assert!(inspect(&[0x12,0]).is_err());assert!(inspect(&[0x12,0,0x32,1,0x10,0x12,0]).is_err());let mut f=Merge::new(MemoryBudget::new(1),StreamId(0),Epoch(0));assert!(f.finish().unwrap().is_none());assert!(f.finish().is_err());assert!(f.reset(Epoch(1)).is_ok())}}
