//! Raw concatenated baseline sequential JPEG pictures (one complete scan each).
//! SOI, marker lengths and escaped entropy bytes define exact picture boundaries.
//! No AVI1 abbreviated pictures, progressive/restarts, arbitrary extensions,
//! corruption recovery, entropy decoding or inferred timestamps.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=8<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"MJPEG baseline elementary framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"MJPEG parser cap")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or failed MJPEG parser")}
fn size(b:&[u8])->Result<usize>{let a=b.get(..2).ok_or_else(bad)?;Ok(u16::from_be_bytes([a[0],a[1]])as usize)}
#[derive(Clone,Copy)]enum Phase{Start,Marker,Segment(u8,usize),Entropy}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,phase:Phase,at:usize,shape:Option<Vec<u8>>,seen:Option<Vec<u8>>,q:u8,h:[u8;2],pos:u64,entropy_start:usize}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:vec![],phase:Phase::Start,at:0,shape:None,seen:None,q:0,h:[0;2],pos:0,entropy_start:0}}
 fn segment(&mut self,m:u8,n:usize)->Result<()>{
  let b=&self.buf[self.at+4..self.at+n+2];
  match m{
   0xe0..=0xef|0xfe=>{if b.starts_with(b"AVI1"){return Err(bad())}},
   0xdb if self.seen.is_none()=>{if b.is_empty()||b.len()%65!=0{return Err(bad())}for t in b.chunks_exact(65){if t[0]>3||self.q&(1<<t[0])!=0||t[1..].contains(&0){return Err(bad())}self.q|=1<<t[0]}},
   0xc4=>{let mut p=b;if p.is_empty(){return Err(bad())}while !p.is_empty(){if p.len()<17{return Err(bad())}let typ=usize::from(p[0]>>4);let id=p[0]&15;if typ>1||id>3||self.h[typ]&(1<<id)!=0{return Err(bad())}
    let mut left=1i32;let mut count=0;for &v in &p[1..17]{left=left*2-i32::from(v);if left<0{return Err(bad())}count+=usize::from(v)}if count==0||count>256||p.len()<17+count{return Err(bad())}self.h[typ]|=1<<id;p=&p[17+count..]}},
   0xc0 if self.seen.is_none()=>{if b.len()<6||b[0]!=8||!(1..=4096).contains(&size(&b[1..])?)||!(1..=4096).contains(&size(&b[3..])?){return Err(bad())}
    let c=usize::from(b[5]);if !matches!(c,1|3)||b.len()!=6+3*c{return Err(bad())}
    let mut ids=[false;256];for p in b[6..].chunks_exact(3){if ids[usize::from(p[0])]||p[2]>3||!matches!(p[1],0x11|0x12|0x21|0x22){return Err(bad())}ids[usize::from(p[0])]=true}
    if self.shape.as_ref().is_some_and(|x|x.as_slice()!=b){return Err(bad())}self.seen=Some(b.to_vec())},
   0xda=>{let sof=self.seen.as_ref().ok_or_else(bad)?;let c=usize::from(sof[5]);if b.len()!=4+c*2||usize::from(b[0])!=c||b[b.len()-3..]!=[0,63,0]{return Err(bad())}
    for (p,s) in b[1..1+c*2].chunks_exact(2).zip(sof[6..].chunks_exact(3)){let dc=p[1]>>4;let ac=p[1]&15;if p[0]!=s[0]||dc>3||ac>3||self.q&(1<<s[2])==0||self.h[0]&(1<<dc)==0||self.h[1]&(1<<ac)==0{return Err(bad())}}
    self.entropy_start=self.at+n+2;self.phase=Phase::Entropy;return Ok(())},
   _=>return Err(bad())
  }self.phase=Phase::Marker;Ok(())
 }
 fn inner(&mut self,b:&[u8])->Result<Vec<Packet>>{
  if b.len()>65536{return Err(cap())}self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);let mut out=vec![];
  loop{if self.at>CAP{return Err(cap())}match self.phase{
   Phase::Start=>{if self.buf.len()<2{break}if self.buf[..2]!=[255,216]{return Err(bad())}self.at=2;self.phase=Phase::Marker},
   Phase::Marker=>{let Some(h)=self.buf.get(self.at..self.at+4)else{break};if h[0]!=255{return Err(bad())}let n=size(&h[2..])?;if n<2{return Err(bad())}self.phase=Phase::Segment(h[1],n)},
   Phase::Segment(m,n)=>{let end=self.at+2+n;if self.buf.len()<end{break}self.segment(m,n)?;self.at=end},
   Phase::Entropy=>{if self.at>=self.buf.len(){break}if self.buf[self.at]!=255{self.at+=1;continue}let Some(&m)=self.buf.get(self.at+1)else{break};
    if m==0{self.at+=2;continue}if m!=217||self.at==self.entropy_start{return Err(bad())}let end=self.at+2;if end>CAP{return Err(cap())}
    out.push(Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..end])?,PacketHeader{position:Some(self.pos),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
    self.pos=self.pos.checked_add(end as u64).ok_or_else(cap)?;self.shape=self.seen.take();self.q=0;self.h=[0;2];self.buf.drain(..end);self.at=0;self.phase=Phase::Start
   }
  }}if self.buf.len()>CAP{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.pos==0||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture_parser(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_mjpeg("mjpeg",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;let mut pos=0;let mut out=vec![];
 for b in input.chunks(chunk){for q in p.feed(b)?{if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}let d=q.payload().as_slice();pos+=d.len()as u64;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(d)}}
 p.finish()?;Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn truncated_state(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(32));assert!(p.feed(&[255,216,255,224,0,16]).unwrap().is_empty());assert!(p.finish().is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(b"xx").is_err());assert!(p.reset(Epoch(1)).is_err())}}
