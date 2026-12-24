//! Strict DVB subtitle data-field framing: one complete display set per
//! data_identifier 0x20 / stream-id 0x00 / segment list / 0xff terminator.
//! One page ID, page-composition first, end-of-display-set last, segment
//! extent only; no rendering, object decode, timestamp inference, PES/TS,
//! fragmented display sets or multiple-page acquisition.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=65535;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"DVB subtitle complete display-set data field")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"DVB subtitle framing quota")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or failed DVB subtitle parser")}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,pos:u64,at:usize,end:usize,count:usize,page:Option<[u8;2]>,finished:bool}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:vec![],pos:0,at:0,end:2,count:0,page:None,finished:false}}
 fn inner(&mut self,mut b:&[u8])->Result<Vec<Packet>>{
  if b.len()>65536{return Err(cap())}let mut out=vec![];
  while !b.is_empty(){
   if self.end>CAP{return Err(cap())}
   let n=(self.end-self.buf.len()).min(b.len());self.buf.try_reserve(n).map_err(|_|cap())?;self.buf.extend_from_slice(&b[..n]);b=&b[n..];
   if self.buf.len()<self.end{continue}
   if self.at==0{if self.buf!=[0x20,0]{return Err(bad())}self.at=2;self.end=8;continue}
   if self.finished{
    if self.buf[self.at]!=0xff{return Err(bad())}
    out.push(Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[2..self.at])?,PacketHeader{position:Some(self.pos.checked_add(2).ok_or_else(cap)?),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
    self.pos=self.pos.checked_add(self.buf.len()as u64).ok_or_else(cap)?;self.buf.clear();self.at=0;self.end=2;self.count=0;self.page=None;self.finished=false;continue
   }
   if self.end==self.at+6{
    let h=&self.buf[self.at..self.end];if h[0]!=0x0f{return Err(bad())}let ty=h[1];let page=[h[2],h[3]];let size=u16::from_be_bytes([h[4],h[5]])as usize;
    if self.count==0{if ty!=0x10||size<2||size%6!=2{return Err(bad())}self.page=Some(page)}else if self.page!=Some(page)||ty==0x10{return Err(bad())}
    if self.count>=128{return Err(cap())}self.count+=1;
    match ty{0x10..=0x16=>{if size==0{return Err(bad())}},0x80 if size==0=>{self.finished=true;self.at=self.end;self.end+=1;continue},_=>return Err(bad())}
    self.end+=size;
   }else{self.at=self.end;self.end+=6}
  }Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.pos==0||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture_parser(chunk:usize,raw:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||raw.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_dvbsub("dvbsub",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;
 let mut pos=2;let mut out=vec![];
 for b in raw.chunks(chunk){for q in p.feed(b)?{if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}let d=q.payload().as_slice();pos+=d.len()as u64+3;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(d)}}
 p.finish()?;Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn state_and_partial(){let b=[0x20,0,0x0f,0x10,0,1,0,2,1,3,0x0f,0x80,0,1,0,0,0xff];let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(14));assert!(p.feed(&b[..7]).unwrap().is_empty());let q=p.feed(&b[7..]).unwrap();assert_eq!(q.len(),1);assert!(p.feed(&b).is_err());assert!(p.finish().is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[0x20,1]).is_err());assert!(p.reset(Epoch(1)).is_err())}}
