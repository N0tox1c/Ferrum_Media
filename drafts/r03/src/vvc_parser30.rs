//! Exact Wave29 VVC Annex B header profile framing. No parsing of slice
//! entropy, dimensions outside the fixed configuration, or invented timing.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=16*1024;
pub(crate) const PREFIX:&[u8]=&[
    0,0,0,1,0,0x71,0x10,0,0,3,2,0x5a,0x80,0,0x40,
    0,0,0,1,0,0x79,0,0x0c,0,0x82,4,0x11,0x88,0x0b,0x70,0xf4,0xc0,0xc0,0x41,0,0,0x80,
    0,0,0,1,0,0x81,0,0,0x41,2,8,0x98,0x60,0x80,
    0,0,0,1,0,0x99,0x88,0,0xb8,
    0,0,0,1,0,0x41,
];
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"VVC canonical IDR Annex B framing")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"VVC parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or failed VVC parser")}
pub struct Parser{stream:StreamId,epoch:Epoch,budget:MemoryBudget,buf:Vec<u8>,scan:usize,offset:u64,closed:bool,failed:bool}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{stream,epoch,budget,buf:Vec::new(),scan:PREFIX.len(),offset:0,closed:false,failed:false}}
 fn packet(&self,b:&[u8])->Result<Packet>{
  if b.len()<PREFIX.len()+4||b.len()>CAP||!b.starts_with(PREFIX){return Err(bad());}
  Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,b)?,PacketHeader{position:Some(self.offset),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())
 }
 fn feed_inner(&mut self,chunk:&[u8])->Result<Vec<Packet>>{
  if chunk.len()>65536{return Err(limit());}
  self.buf.extend_from_slice(chunk);let mut out=vec![];
  loop{
   let n=self.buf.len().min(PREFIX.len());if self.buf[..n]!=PREFIX[..n]{return Err(bad());}
   if self.buf.len()<PREFIX.len(){break;}
   let mut boundary=None;
   while self.scan+3<=self.buf.len(){
    // Prefer exact four-byte prefix; wait for its remaining bytes on next feed.
    if self.buf[self.scan..].starts_with(&[0,0,1]){return Err(bad());}
    if self.buf[self.scan..].starts_with(&[0,0,0]){
     if self.scan+4>self.buf.len(){break;}
     if self.buf[self.scan+3]==1{boundary=Some(self.scan);break;}
    }
    self.scan+=1;
   }
   if let Some(i)=boundary{
    let remaining=&self.buf[i..];let m=remaining.len().min(PREFIX.len());if remaining[..m]!=PREFIX[..m]{return Err(bad());}
    if m<PREFIX.len(){if i>CAP{return Err(limit());}break;}
    out.push(self.packet(&self.buf[..i])?);self.offset=self.offset.checked_add(i as u64).ok_or_else(limit)?;
    self.buf.drain(..i);self.scan=PREFIX.len();continue;
   }
   break;
  }
  if self.buf.len()>CAP+PREFIX.len(){return Err(limit());}Ok(out)
 }
 pub fn feed(&mut self,chunk:&[u8])->Result<Vec<Packet>>{if self.closed||self.failed{return Err(state());}let r=self.feed_inner(chunk);if r.is_err(){self.failed=true;}r}
 pub fn finish(&mut self)->Result<Packet>{
  if self.closed||self.failed{return Err(state());}
  // A partially received next header must not be reclassified as slice data.
  if self.scan+4<=self.buf.len()&&self.buf[self.scan..].starts_with(&[0,0,0,1]){self.failed=true;return Err(bad());}
  let r=self.packet(&self.buf);if r.is_ok(){self.closed=true;self.buf.clear();}else{self.failed=true;}r
 }
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state());}self.epoch=e;self.buf.clear();self.scan=PREFIX.len();self.offset=0;self.closed=false;self.failed=false;Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.is_empty()||input.len()>4*1024*1024{return Err(limit());}
 let mut p=crate::parser::ParserCatalog::new()?.open_vvc("vvc",StreamId(0),Epoch(0),MemoryBudget::new(4*1024*1024))?;
 let mut out=vec![];let mut pos=0u64;let mut emit=|q:Packet|->Result<()>{if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||!q.flags().key{return Err(bad());}let b=q.payload().as_slice();pos+=b.len()as u64;out.extend_from_slice(&(b.len()as u32).to_le_bytes());out.extend_from_slice(b);Ok(())};
 for c in input.chunks(chunk){for q in p.feed(c)?{emit(q)?;}}emit(p.finish()?)?;if pos!=input.len()as u64{return Err(bad());}Ok(out)
}
#[cfg(test)]mod tests{
use super::*;
#[test]fn arbitrary_boundary_and_reset(){
 let mut unit=PREFIX.to_vec();unit.extend_from_slice(&[0xc0,0x12,0x34,0x80]);let both=[unit.clone(),unit.clone()].concat();
 for chunk in 1..both.len(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(1000));let mut out=vec![];for c in both.chunks(chunk){out.extend(p.feed(c).unwrap());}out.push(p.finish().unwrap());assert_eq!(out.len(),2);assert_eq!(out[1].position(),Some(unit.len() as u64));assert_eq!(out[0].payload().as_slice(),unit);assert_eq!(out[1].payload().as_slice(),unit);assert!(p.feed(&unit).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[5]).is_err());}
}
}
