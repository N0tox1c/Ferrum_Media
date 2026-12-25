//! DTS BE16 core extraction with optional single short EXSS substream 0.
//! Checks declared framing only; does not parse EXSS assets, validate
//! CRC, or imply any capability to decode DTS-HD extensions.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketAnnotations};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid DTS core/EXSS framing")}
fn core_len(b:&[u8])->Result<usize>{
 let h=crate::dts_parser25::DtsHeader::parse(b)?;
 let n=h.frame_bytes;
 if n>b.len(){return Err(bad())}
 let ext=&b[n..];
 if ext.is_empty(){return Ok(n)}
 if ext.len()<12||ext[..4]!=[0x64,0x58,0x20,0x25]{return Err(bad())}
 let mut p=40usize;
 let mut get=|n:usize| {let mut v=0usize;for _ in 0..n{v=v*2+usize::from((ext[p/8]>>(7-p%8))&1);p+=1;}v};
 if get(2)!=0||get(1)!=0{return Err(bad())}
 let header=get(8)+1;let size=get(16)+1;
 if !(12..=size).contains(&header)||size!=ext.len(){return Err(bad())}
 Ok(n)
}
pub struct Filter{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl Filter{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{budget,stream,epoch,closed:false}}
 pub fn transform(&self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(MediaError::new(ErrorKind::InvalidState,"closed or stale DTS filter"))}
  if p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}
  let b=p.payload().as_slice();let n=core_len(b)?;
  if n==b.len(){return Ok(p.clone())}
  let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
  Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&b[..n])?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(bad())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(bad())}self.closed=false;self.epoch=e;Ok(())}
}
#[test]fn truncated_framing(){assert!(core_len(&[0x7f,0xfe,0x80,1]).is_err());}
