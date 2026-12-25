//! AVS3 elementary start-code access-unit framing, with opaque sequence and
//! picture bodies (no sequence geometry or entropy claim). Fixed in-epoch
//! sequence bytes; I/PB picture boundary, one or more slice units, optional
//! user/extension and final sequence end. Verified against FFprobe AVS3.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=4<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported AVS3 start-code envelope")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AVS3 parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale AVS3 parser")}
pub struct Parser{
 budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,at:usize,look:usize,offset:u64,
 sequence:Option<Vec<u8>>,frame:Option<bool>,seq_pending:bool,eos:bool,slices:usize,
}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:Vec::new(),at:0,look:4,offset:0,sequence:None,frame:None,seq_pending:false,eos:false,slices:0}}
 fn segment(&mut self,end:usize)->Result<()>{
  let h=self.buf.get(self.at..self.at+4).ok_or_else(bad)?;if h[..3]!=[0,0,1]||end<self.at+4||self.eos{return Err(bad())}
  let body=&self.buf[self.at+4..end];
  match h[3]{
   0xb0 if self.frame.is_none()&&!self.seq_pending&&(4..=4096).contains(&body.len())=>{
    if self.sequence.as_ref().is_some_and(|s|s.as_slice()!=body){return Err(bad())}
    if self.sequence.is_none(){let mut s=Vec::new();s.try_reserve_exact(body.len()).map_err(|_|cap())?;s.extend_from_slice(body);self.sequence=Some(s);}
    self.seq_pending=true;
   }
   0xb3|0xb6 if self.frame.is_none()&&self.sequence.is_some()&&body.len()>=3=>{
    let key=h[3]==0xb3;if self.seq_pending&&!key{return Err(bad())}self.frame=Some(key);self.seq_pending=false;
   }
   0x00..=0xaf if self.frame.is_some()&&!body.is_empty()=>{self.slices=self.slices.checked_add(1).ok_or_else(cap)?;}
   0xb2|0xb5 if self.sequence.is_some()&&!body.is_empty()=>{}
   0xb1 if self.frame.is_some()&&self.slices>0&&body.is_empty()=>{self.eos=true}
   _=>return Err(bad())
  }Ok(())
 }
 fn emit(&mut self,n:usize)->Result<Packet>{
  if n>CAP{return Err(cap())}if self.slices==0{return Err(bad())}let key=self.frame.ok_or_else(bad)?;
  let next=self.offset.checked_add(n as u64).ok_or_else(cap)?;
  let p=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..n])?,PacketHeader{position:Some(self.offset),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
  self.buf.drain(..n);self.offset=next;self.at=0;self.look=4;self.frame=None;self.slices=0;Ok(p)
 }
 fn inner(&mut self,b:&[u8])->Result<Vec<Packet>>{
  if b.len()>65536||self.buf.len()+b.len()>CAP+65536{return Err(cap())}
  self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);let mut out=Vec::new();
  if self.buf.len()>=3&&self.buf[..3]!=[0,0,1]{return Err(bad())}
  loop{
   if self.look>self.buf.len(){break}
   let Some(rel)=self.buf[self.look..].windows(3).position(|w|w==[0,0,1])else{self.look=self.look.max(self.buf.len().saturating_sub(2));break};
   let end=self.look+rel;if end+4>self.buf.len(){self.look=end;break}
   self.segment(end)?;let next=self.buf[end+3];
   if self.frame.is_some()&&matches!(next,0xb0|0xb3|0xb6){if self.eos{return Err(bad())}out.try_reserve(1).map_err(|_|cap())?;out.push(self.emit(end)?);}
   else{self.at=end;self.look=end+4;}
  }
  if self.buf.len()>CAP{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<Packet>{if self.closed{return Err(state())}self.closed=true;if self.buf.is_empty()||self.buf.ends_with(&[0,0,1]){return Err(bad())}let n=self.buf.len();self.segment(n)?;self.emit(n)}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_avs3_87("avs3",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;let mut pos=0;let mut out=Vec::new();
 let mut append=|q:Packet|->Result<()>{if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some(){return Err(bad())}
 let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(5+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.push(u8::from(q.flags().key));out.extend_from_slice(d);Ok(())};
 for b in input.chunks(chunk){for q in p.feed(b)?{append(q)?}}
 append(p.finish()?)?;Ok(out)
}
#[test]
fn split_and_epoch(){
 let seq=[0,0,1,0xb0,0x22,0x20,0x55,0x80];let i=[0,0,1,0xb3,0x55,0x55,0x80,0,0,1,0,0x80];
 let pb=[0,0,1,0xb6,0x55,0x55,0x80,0,0,1,0,0x80];
 let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(128));
 for v in seq.into_iter().chain(i){assert!(p.feed(&[v]).unwrap().is_empty())}
 let q=p.feed(&pb).unwrap().pop().unwrap();assert_eq!(q.position(),Some(0));assert!(q.flags().key);let q=p.finish().unwrap();assert!(!q.flags().key);
 assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&pb).is_err());assert!(p.reset(Epoch(1)).is_err());
}
