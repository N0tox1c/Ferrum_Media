//! Raw GSM Full Rate (33 octets/160 mono 8 kHz samples), aligned framing.
//! No WAV/WAV49, magic resynchronization, DTX, transport or entropy decode.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"GSM full rate aligned raw framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"GSM framing quota")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"GSM parser terminal state")}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:[u8;33],n:usize,index:u64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:[0;33],n:0,index:0}}
 fn inner(&mut self,mut b:&[u8])->Result<Vec<Packet>>{
  if b.len()>65536{return Err(cap())}let mut out=vec![];
  while !b.is_empty(){if self.n==0&&b[0]>>4!=13{return Err(bad())}let k=(33-self.n).min(b.len());self.buf[self.n..self.n+k].copy_from_slice(&b[..k]);self.n+=k;b=&b[k..];
   if self.n!=33{continue}let base=TimeBase::new(1,8000)?;let t=Some(Timestamp::new(i64::try_from(self.index.checked_mul(160).ok_or_else(cap)?).map_err(|_|cap())?,base));
   out.push(Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf)?,PacketHeader{position:Some(self.index.checked_mul(33).ok_or_else(cap)?),pts:t,dts:t,duration:Some(Timestamp::new(160,base)),flags:PacketFlags{key:self.index==0,..Default::default()},..Default::default()},Default::default())?);
   self.index=self.index.checked_add(1).ok_or_else(cap)?;self.n=0;
  }Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.n!=0||self.index==0{return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture_parser(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_gsm("gsm",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;let mut index=0u64;let mut out=vec![];let base=TimeBase::new(1,8000)?;
 for b in input.chunks(chunk){for q in p.feed(b)?{let t=Some(Timestamp::new(index as i64*160,base));if q.position()!=Some(index*33)||q.pts()!=t||q.dts()!=t||q.duration()!=Some(Timestamp::new(160,base))||q.flags().key!=(index==0){return Err(bad())}let d=q.payload().as_slice();index+=1;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(d)}}
 p.finish()?;Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn state_and_partial(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(34));let mut b=[0;33];b[0]=0xd0;assert!(p.feed(&b[..17]).unwrap().is_empty());let q=p.feed(&b[17..]).unwrap();assert_eq!(q.len(),1);assert!(p.feed(&b).is_err());assert!(p.finish().is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[0x0d]).is_err());assert!(p.reset(Epoch(1)).is_err())}}
