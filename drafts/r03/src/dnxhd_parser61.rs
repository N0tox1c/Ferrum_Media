//! Aligned VC-3 / DNxHD progressive picture framing with fixed per-epoch
//! CID. The seven qualified 1080p/720p 8/10-bit 4:2:2 CIDs have fixed
//! byte sizes, dimensions and depth. No DNxHR/interlaced/entropy decoding,
//! resync, CRC or inferred timeline.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=917504;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported progressive DNxHD frame")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"DNxHD parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale DNxHD parser")}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Header{pub cid:u32,pub width:u16,pub height:u16,pub bit_depth:u8,pub frame_bytes:usize}
impl Header{
 pub fn parse(b:&[u8])->Result<Self>{
  let b=b.get(..44).ok_or_else(bad)?;
  if b[..6]!=[0,0,2,128,1,1]{return Err(bad())}
  let cid=u32::from_be_bytes(b[40..44].try_into().unwrap());
  let (width,height,bit_depth,frame_bytes)=match cid{
   1235=>(1920,1080,10,917504),1237=>(1920,1080,8,606208),1238=>(1920,1080,8,917504),1253=>(1920,1080,8,188416),
   1250=>(1280,720,10,458752),1251=>(1280,720,8,458752),1252=>(1280,720,8,303104),_=>return Err(bad())
  };
  if u16::from_be_bytes([b[24],b[25]])!=height||u16::from_be_bytes([b[26],b[27]])!=width||b[33]>>5!=if bit_depth==8{1}else{2}{return Err(bad())}
  Ok(Self{cid,width,height,bit_depth,frame_bytes})
 }
}
#[derive(Debug)]
pub struct AccessUnit{pub packet:Packet,pub header:Header}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,format:Option<Header>,pending:Option<Header>,offset:u64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:Vec::new(),format:None,pending:None,offset:0}}
 fn inner(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{
  if b.len()>65536{return Err(cap())}
  self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);
  let mut out=Vec::new();
  loop{
   if self.pending.is_none(){if self.buf.len()<44{break}let h=Header::parse(&self.buf)?;if self.format.is_some_and(|p|p!=h){return Err(bad())}self.pending=Some(h)}
   let h=self.pending.ok_or_else(state)?;let n=h.frame_bytes;
   if self.buf.len()<n{break}
   if self.buf[n-4..n]!=[0x60,0x0d,0xc0,0xde]{return Err(bad())}
   let next=self.offset.checked_add(n as u64).ok_or_else(cap)?;
   let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..n])?,PacketHeader{position:Some(self.offset),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
   out.push(AccessUnit{packet:q,header:h});
   self.format=Some(h);self.pending=None;self.offset=next;self.buf.drain(..n);
  }
  if self.buf.len()>CAP{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.offset==0||self.pending.is_some()||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_dnxhd("dnxhd",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;
 let mut pos=0;let mut out=Vec::new();
 for b in input.chunks(chunk){for a in p.feed(b)?{
  let q=a.packet;if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}
  let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(13+d.len()).map_err(|_|cap())?;
  out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&a.header.cid.to_le_bytes());out.extend_from_slice(&a.header.width.to_le_bytes());out.extend_from_slice(&a.header.height.to_le_bytes());out.push(a.header.bit_depth);out.extend_from_slice(d)
 }}
 p.finish()?;Ok(out)
}
#[test]fn state_and_truncation(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(128));assert!(p.feed(&[0,0,2,128,1,1]).unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[0;44]).is_err());assert!(p.reset(Epoch(1)).is_err())}
