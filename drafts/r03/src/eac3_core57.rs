//! E-AC-3 structural core extraction. One independent substream-zero
//! syncframe, optionally followed by one dependent substream-zero frame
//! with the same block count and sample rate. No entropy/CRC validation.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketAnnotations};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported E-AC-3 access unit")}
fn frame(b:&[u8],ty:u8)->Result<(usize,u8)>{
 let h=b.get(..6).ok_or_else(bad)?;
 if h[..2]!=[11,119]||h[2]>>3!=ty<<3||h[5]>>3!=16||h[4]>>6==3{return Err(bad())}
 let n=2*(1+((usize::from(h[2]&7)<<8)|usize::from(h[3])));
 if n<8||n>b.len(){return Err(bad())}Ok((n,h[4]>>4))
}
pub struct Filter{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl Filter{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{budget,stream,epoch,closed:false}}
 pub fn transform(&self,p:&Packet)->Result<Packet>{
 if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(MediaError::new(ErrorKind::InvalidState,"closed or stale E-AC-3 filter"))}
 if p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}
 let b=p.payload().as_slice();let(n,clock)=frame(b,0)?;
 if n==b.len(){return Ok(p.clone())}
 let(m,depclock)=frame(&b[n..],1)?;
 if m!=b.len()-n||clock!=depclock{return Err(bad())}
 let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
 Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&b[..n])?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(bad())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(bad())}self.closed=false;self.epoch=e;Ok(())}
}
#[test]fn framing(){let h=[11,119,0,3,48,128,0,0];assert_eq!(frame(&h,0).unwrap(),(8,3));assert!(frame(&h[..7],0).is_err());assert!(frame(&h,1).is_err());}
