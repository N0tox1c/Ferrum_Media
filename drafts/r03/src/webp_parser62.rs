//! Aligned concatenated WebP still-image RIFF framing. Fixed geometry and
//! form per epoch: simple VP8, simple VP8L (alpha hint not authoritative),
//! or VP8X alpha-only + ALPH + VP8. Checks chunk extents, zero RIFF padding,
//! image headers and canvas match. No animation, metadata or entropy decode.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=8<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported WebP picture framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"WebP parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale WebP parser")}
fn le32(b:&[u8])->u32{u32::from_le_bytes(b.try_into().unwrap())}
fn le24(b:&[u8])->u32{u32::from(b[0])|(u32::from(b[1])<<8)|(u32::from(b[2])<<16)}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Header{pub width:u32,pub height:u32,pub form:u8}
fn chunk<'a>(b:&mut &'a[u8],tag:&[u8;4])->Result<&'a[u8]>{
 let h=b.get(..8).ok_or_else(bad)?;if &h[..4]!=tag{return Err(bad())}
 let n=le32(&h[4..])as usize;let end=8usize.checked_add(n).and_then(|v|v.checked_add(n&1)).ok_or_else(cap)?;
 let raw=b.get(..end).ok_or_else(bad)?;
 if n&1!=0&&raw[end-1]!=0{return Err(bad())}
 *b=&b[end..];Ok(&raw[8..8+n])
}
fn vp8(b:&[u8])->Result<(u32,u32)>{
 if b.len()<11||b[3..6]!=[0x9d,1,0x2a]{return Err(bad())}
 let f=le24(&b[..3]);let part=(f>>5)as usize;
 if f&1!=0||(f>>1)&7>3||f&16==0||part==0||part>b.len()-10{return Err(bad())}
 let w=u32::from(u16::from_le_bytes([b[6],b[7]]));let h=u32::from(u16::from_le_bytes([b[8],b[9]]));
 if w>0x3fff||h>0x3fff{return Err(bad())}Ok((w,h))
}
fn vp8l(b:&[u8])->Result<(u32,u32)>{
 if b.len()<6||b[0]!=0x2f{return Err(bad())}
 let x=le32(&b[1..5]);if x>>29!=0{return Err(bad())}
 Ok(((x&0x3fff)+1,((x>>14)&0x3fff)+1))
}
fn inspect(mut b:&[u8])->Result<Header>{
 let tag=b.get(..4).ok_or_else(bad)?;
 let (w,h,form)=match tag{
  b"VP8 "=>{let(w,h)=vp8(chunk(&mut b,b"VP8 ")?)?;(w,h,0)},
  b"VP8L"=>{let(w,h)=vp8l(chunk(&mut b,b"VP8L")?)?;(w,h,1)},
  b"VP8X"=>{
   let x=chunk(&mut b,b"VP8X")?;
   if x.len()!=10||x[..4]!=[0x10,0,0,0]{return Err(bad())}
   let w=le24(&x[4..7])+1;let h=le24(&x[7..10])+1;
   let a=chunk(&mut b,b"ALPH")?;
   if a.len()<2||a[0]>>6!=0||(a[0]>>4)&3>1||a[0]&3>1{return Err(bad())}
   if a[0]&3==0&&u64::from(w)*u64::from(h)+1!=a.len()as u64{return Err(bad())}
   if vp8(chunk(&mut b,b"VP8 ")?)?!=(w,h){return Err(bad())}(w,h,2)
  },
  _=>return Err(bad())
 };
 if !b.is_empty()||!(1..=4096).contains(&w)||!(1..=4096).contains(&h){return Err(bad())}
 Ok(Header{width:w,height:h,form})
}
#[derive(Debug)]
pub struct AccessUnit{pub packet:Packet,pub header:Header}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,format:Option<Header>,pending:Option<usize>,offset:u64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:Vec::new(),format:None,pending:None,offset:0}}
 fn inner(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{
  if b.len()>65536{return Err(cap())}
  self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);let mut out=Vec::new();
  loop{
   if self.pending.is_none(){if self.buf.len()<12{break}if self.buf[..4]!=*b"RIFF"||self.buf[8..12]!=*b"WEBP"{return Err(bad())}
    let n=(le32(&self.buf[4..8])as usize).checked_add(8).ok_or_else(cap)?;
    if !(26..=CAP).contains(&n)||n&1!=0{return Err(bad())}self.pending=Some(n)
   }
   let n=self.pending.ok_or_else(state)?;if self.buf.len()<n{break}
   let h=inspect(&self.buf[12..n])?;if self.format.is_some_and(|p|p!=h){return Err(bad())}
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
 let mut p=crate::parser::ParserCatalog::new()?.open_webp("webp",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;
 let mut pos=0;let mut out=Vec::new();
 for b in input.chunks(chunk){for a in p.feed(b)?{
  let q=a.packet;if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}
  let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(13+d.len()).map_err(|_|cap())?;
  out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&a.header.width.to_le_bytes());out.extend_from_slice(&a.header.height.to_le_bytes());out.push(a.header.form);out.extend_from_slice(d)
 }}
 p.finish()?;Ok(out)
}
#[test]fn state_and_truncation(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(128));assert!(p.feed(b"RIFF").unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[0;12]).is_err());assert!(p.reset(Epoch(1)).is_err())}
