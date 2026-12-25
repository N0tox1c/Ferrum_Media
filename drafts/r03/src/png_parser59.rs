//! Concatenated non-interlaced PNG elementary picture framing: fixed
//! IHDR per epoch, grayscale/RGB/RGBA 8/16bit; CRC-checked chunks,
//! consecutive IDAT, optional pre-IDAT pHYs, IEND. No inflate, pixel,
//! color-management, APNG or general ancillary metadata validation.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=8<<20;
const SIG:&[u8;8]=b"\x89PNG\r\n\x1a\n";
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported PNG elementary picture")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"PNG frame exceeds bounded parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale PNG parser")}
fn u32b(b:&[u8])->u32{u32::from_be_bytes(b.try_into().unwrap())}
#[derive(Clone,Copy,PartialEq,Eq)]enum Phase{Signature,Header,BeforeData,Data}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,phase:Phase,at:usize,shape:Option<[u8;13]>,phys:bool,bytes:u64,count:u64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:Vec::new(),phase:Phase::Signature,at:0,shape:None,phys:false,bytes:0,count:0}}
 fn inner(&mut self,b:&[u8])->Result<Vec<Packet>>{
  if b.len()>65536{return Err(cap())}
  self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);
  let mut out=Vec::new();
  loop{
   if self.phase==Phase::Signature{
    let Some(sig)=self.buf.get(..8)else{break};
    if sig!=SIG{return Err(bad())}self.at=8;self.phase=Phase::Header;
   }
   let Some(h)=self.buf.get(self.at..self.at+8)else{break};
   let n=u32b(&h[..4])as usize;
   let end=self.at.checked_add(12).and_then(|v|v.checked_add(n)).ok_or_else(cap)?;
   if end>CAP{return Err(cap())}
   let Some(chunk)=self.buf.get(self.at+4..end)else{break};
   let data=&chunk[4..4+n];let tag=&chunk[..4];
   if crate::png::crc(&chunk[..4+n])!=u32b(&chunk[4+n..]){return Err(bad())}
   match (self.phase,tag){
    (Phase::Header,b"IHDR")=>{
     let ihdr:[u8;13]=data.try_into().map_err(|_|bad())?;
     if !(1..=4096).contains(&u32b(&ihdr[..4]))||!(1..=4096).contains(&u32b(&ihdr[4..8]))||!matches!(ihdr[8],8|16)||!matches!(ihdr[9],0|2|6)||ihdr[10..]!=[0,0,0]||self.shape.is_some_and(|s|s!=ihdr){return Err(bad())}
     self.shape=Some(ihdr);self.phase=Phase::BeforeData;
    },
    (Phase::BeforeData,b"pHYs") if !self.phys&&n==9&&data[8]<=1=>{self.phys=true},
    (Phase::BeforeData|Phase::Data,b"IDAT") if n>0=>{self.phase=Phase::Data},
    (Phase::Data,b"IEND") if n==0=>{
     let next=self.bytes.checked_add(end as u64).ok_or_else(cap)?;
     let count=self.count.checked_add(1).ok_or_else(cap)?;
     out.push(Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..end])?,PacketHeader{position:Some(self.bytes),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
     self.bytes=next;self.count=count;self.buf.drain(..end);self.at=0;self.phase=Phase::Signature;self.phys=false;continue
    },
    _=>return Err(bad())
   }
   self.at=end;
  }
  if self.buf.len()>CAP{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.count==0||self.phase!=Phase::Signature||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_png("png",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;
 let mut pos=0;let mut out=Vec::new();
 for b in input.chunks(chunk){for q in p.feed(b)?{
  if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}
  let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(4+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(d)
 }}
 p.finish()?;Ok(out)
}
#[test]fn state_and_truncation(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(128));assert!(p.feed(SIG).unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(b"bad data").is_err());assert!(p.reset(Epoch(1)).is_err())}
