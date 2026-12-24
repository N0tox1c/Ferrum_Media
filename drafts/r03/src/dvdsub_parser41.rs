//! Aligned DVD subpicture packet framing using the ordinary 16-bit SPU size.
//! Validates control-section extent, not command semantics/RLE, palette,
//! MPEG-PS/PES, timestamp recovery, or extended (>65535-byte) SPU syntax.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"DVD SPU aligned framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"DVD SPU framing quota")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or failed DVD SPU parser")}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,pos:u64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:vec![],pos:0}}
 fn append(&mut self,b:&[u8])->Result<()>{self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);Ok(())}
 fn inner(&mut self,mut b:&[u8])->Result<Vec<Packet>>{
  if b.len()>65536{return Err(cap())}let mut out=vec![];
  while !b.is_empty(){
   if self.buf.len()<4{let n=(4-self.buf.len()).min(b.len());self.append(&b[..n])?;b=&b[n..];if self.buf.len()<4{break}}
   let size=u16::from_be_bytes([self.buf[0],self.buf[1]])as usize;
   let control=u16::from_be_bytes([self.buf[2],self.buf[3]])as usize;
   if size<9||control<4||control+5>size{return Err(bad())}
   let n=(size-self.buf.len()).min(b.len());self.append(&b[..n])?;b=&b[n..];
   if self.buf.len()!=size{continue}
   out.push(Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf)?,PacketHeader{position:Some(self.pos),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
   self.pos=self.pos.checked_add(size as u64).ok_or_else(cap)?;self.buf.clear();
  }Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.pos==0||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture_parser(chunk:usize,raw:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||raw.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_dvdsub("dvdsub",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;
 let mut pos=0;let mut out=vec![];
 for b in raw.chunks(chunk){for q in p.feed(b)?{if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}let d=q.payload().as_slice();pos+=d.len()as u64;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(d)}}
 p.finish()?;Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn state_and_partial(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(9));let b=[0,9,0,4,0,0,0,4,255];assert!(p.feed(&b[..3]).unwrap().is_empty());let q=p.feed(&b[3..]).unwrap();assert_eq!(q.len(),1);assert!(p.feed(&b).is_err());assert!(p.finish().is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[0,0,0,4]).is_err());assert!(p.reset(Epoch(1)).is_err())}}
