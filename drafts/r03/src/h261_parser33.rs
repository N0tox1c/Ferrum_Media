//! H.261 elementary picture framing: octet-aligned PSCs, fixed QCIF/CIF,
//! no PEI/GEI extensions, all GOB headers present. No entropy, temporal
//! recovery or intra/key classification (PTYPE does not prove a keyframe).
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::PacketHeader;
const CAP:usize=512*1024;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"H261 picture/GOB framing")}
fn no()->MediaError{MediaError::new(ErrorKind::Unsupported,"H261 aligned full-GOB profile")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"H261 picture cap")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed H261 parser")}
fn psc(b:&[u8])->bool{b.len()>=3&&b[..2]==[0,1]&&b[2]>>4==0}
fn bits(b:&[u8],i:usize,n:usize)->usize{(i..i+n).fold(0,|v,k|(v<<1)|usize::from((b[k/8]>>(7-k%8))&1))}
fn inspect(b:&[u8])->Result<bool>{
 if b.len()<9||!psc(b){return Err(bad())}if b[3]&1!=0{return Err(no())}
 let cif=b[3]&8!=0;let groups=if cif{12}else{3};
 let end=b.len()*8;let mut found=0;let mut last=0;
 // A 16-bit GOB start is not generally byte aligned, even when PSC is.
 let mut reg=0xffffu16;
 for k in 32..end{reg=(reg<<1)|u16::from((b[k/8]>>(7-k%8))&1);if reg!=1{continue}
  let i=k-15;if k+11>=end{return Err(bad())}
  let gn=bits(b,k+1,4);let q=bits(b,k+5,5);if found>=groups||gn!=if cif{found+1}else{found*2+1}||q==0||bits(b,k+10,1)!=0{return Err(no())}
  if (found==0&&i!=32)||(found>0&&i<last+27){return Err(bad())}found+=1;last=i
 }
 if found!=groups||end<last+27{return Err(bad())}Ok(cif)
}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,scan:usize,pos:u64,shape:Option<bool>}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:vec![],scan:1,pos:0,shape:None}}
 fn packet(&mut self,n:usize)->Result<Packet>{if n>CAP{return Err(cap())}let b=&self.buf[..n];let shape=inspect(b)?;if self.shape.is_some_and(|x|x!=shape){return Err(no())}
  let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,b)?,PacketHeader{position:Some(self.pos),..Default::default()},Default::default())?;
  self.shape=Some(shape);self.pos=self.pos.checked_add(n as u64).ok_or_else(cap)?;Ok(q)
 }
 fn inner(&mut self,chunk:&[u8])->Result<Vec<Packet>>{
  if chunk.len()>65536{return Err(cap())}self.buf.try_reserve(chunk.len()).map_err(|_|cap())?;self.buf.extend_from_slice(chunk);
  if self.buf.len()>=3&&!psc(&self.buf){return Err(bad())}let mut out=vec![];
  while self.scan+3<=self.buf.len(){if psc(&self.buf[self.scan..]){let n=self.scan;out.push(self.packet(n)?);self.buf.drain(..n);self.scan=1}else{self.scan+=1}}
  if self.buf.len()>CAP+2{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<Packet>{if self.closed{return Err(state())}self.closed=true;self.packet(self.buf.len())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture_parser(chunk:usize,b:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||b.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_h261("h261",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;
 let mut out=vec![];let mut pos=0;let mut append=|q:Packet|->Result<()>{if q.position()!=Some(pos)||q.flags().key||q.pts().is_some()||q.dts().is_some()||q.duration().is_some(){return Err(bad())}let d=q.payload().as_slice();pos+=d.len()as u64;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(d);Ok(())};
 for v in b.chunks(chunk){for q in p.feed(v)?{append(q)?}}append(p.finish()?)?;Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn state_transitions(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(64));assert!(p.feed(b"raw").is_err());assert!(p.finish().is_err());p.reset(Epoch(1)).unwrap();assert!(p.finish().is_err());assert!(p.reset(Epoch(1)).is_err())}}
