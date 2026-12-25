//! Sony IPU elementary picture envelope: opaque nonempty picture body and
//! terminal 00 00 01 B0 marker. No container header/probe, geometry, sample
//! reconstruction or entropy conformance claim. FFmpeg 9.1 oracle uses the
//! raw IPU demuxer's 16-byte ipum wrapper only in synthetic fixtures.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=4<<20;
const END:[u8;4]=[0,0,1,0xb0];
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or truncated IPU picture envelope")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"IPU picture framing quota")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale IPU parser")}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,pos:u64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:Vec::new(),pos:0}}
 fn inner(&mut self,b:&[u8])->Result<Vec<Packet>>{
  if b.len()>65536{return Err(cap())}let mut out=Vec::new();
  for &v in b{
   if self.buf.len()>=CAP{return Err(cap())}self.buf.try_reserve(1).map_err(|_|cap())?;self.buf.push(v);
   if self.buf.ends_with(&END){
    if self.buf.len()<=4{return Err(bad())}let next=self.pos.checked_add(self.buf.len()as u64).ok_or_else(cap)?;
    let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf)?,PacketHeader{
     position:Some(self.pos),flags:PacketFlags{key:true,..Default::default()},..Default::default()
    },Default::default())?;
    out.try_reserve(1).map_err(|_|cap())?;out.push(q);self.pos=next;self.buf.clear();
   }
  }Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.pos==0||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_ipu88("ipu",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;let mut pos=0;let mut out=Vec::new();
 for b in input.chunks(chunk){for q in p.feed(b)?{let d=q.payload().as_slice();if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}
 out.try_reserve(4+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(d);pos+=d.len()as u64;}}
 p.finish()?;Ok(out)
}
#[test]
fn split_end_and_epoch(){
 let b=[0x55,0x33,0x80,0,0,1,0xb0];let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(b.len()));
 for &v in &b[..b.len()-1]{assert!(p.feed(&[v]).unwrap().is_empty())}
 let q=p.feed(&b[b.len()-1..]).unwrap().pop().unwrap();assert_eq!(q.payload().as_slice(),&b);assert_eq!(q.position(),Some(0));assert!(p.feed(&b).is_err());drop(q);
 p.reset(Epoch(1)).unwrap();assert!(p.feed(&END).is_err());p.reset(Epoch(2)).unwrap();assert!(p.feed(&b[..b.len()-1]).unwrap().is_empty());assert!(p.finish().is_err());
}
