//! Strict unstyled UTF-8 subtitle framing. No text conversion or style loss.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketAnnotations,PacketHeader};
pub struct TextFilter{encode:bool,budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid plain subtitle payload or extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed subtitle BSF or stale stream/epoch")}
impl TextFilter{
 pub fn new(encode:bool,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{encode,budget,stream,epoch,closed:false}}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state());}
  if p.flags().corrupt||p.flags().discard||p.side_data().iter().next().is_some(){return Err(MediaError::new(ErrorKind::Unsupported,"subtitle framing refuses corrupt/discard or side data"));}
  let b=p.payload().as_slice();let t=if self.encode{b}else{
   if b.len()<2||usize::from(u16::from_be_bytes([b[0],b[1]]))!=b.len()-2{return Err(bad());}
   &b[2..]
  };
  if t.is_empty()||t.len()>65535||t.contains(&0)||std::str::from_utf8(t).is_err(){return Err(bad());}
  let bytes=if self.encode{let mut buf=Vec::with_capacity(t.len()+2);buf.extend_from_slice(&(t.len() as u16).to_be_bytes());buf.extend_from_slice(t);SharedBytes::copy_from_slice(&self.budget,&buf)?}else{p.payload().slice(2..b.len())?};
  let mut a=PacketAnnotations::default();for tag in p.metadata(){a.push_tag(tag.clone())?;}
  Packet::new(self.stream,self.epoch,bytes,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},a)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e.0<=self.epoch.0{return Err(state())}self.epoch=e;self.closed=false;Ok(())}
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn timing_view_and_close(){let budget=MemoryBudget::new(32);let stream=StreamId(2);let e=Epoch(8);
 let pts=Some(fm_core::Timestamp::new(-2,fm_core::TimeBase::new(1,1000).unwrap()));
 let p=Packet::new(stream,e,SharedBytes::copy_from_slice(&budget,b"\x00\x02ok").unwrap(),PacketHeader{pts,..Default::default()},Default::default()).unwrap();
 let mut f=TextFilter::new(false,budget,stream,e);let o=f.transform(&p).unwrap();assert_eq!(o.pts(),pts);assert_eq!(o.payload().as_slice().as_ptr(),p.payload().as_slice()[2..].as_ptr());f.finish().unwrap();assert!(f.transform(&p).is_err());assert!(f.reset(e).is_err());f.reset(Epoch(9)).unwrap();assert!(f.transform(&p).is_err());}
}

/// Replace only aspect_ratio_information in a single progressive MPEG-2
/// sequence-header/GOP/I-picture AU with no display extensions. This is a
/// header operation, not an entropy-stream validator.
pub struct AspectFilter{wide:bool,budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl AspectFilter{
 pub fn new(wide:bool,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{wide,budget,stream,epoch,closed:false}}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state());}
  let b=p.payload().as_slice();let reject=||MediaError::new(ErrorKind::Unsupported,"MPEG2 aspect needs bounded progressive headered GOP/I picture");
  if p.flags().corrupt||p.flags().discard||p.side_data().iter().next().is_some()||b.len()<49||b.len()>2*1024*1024{return Err(reject());}
  let mut codes=b.windows(3).enumerate().filter(|(_,x)|*x==[0,0,1]).map(|(i,_)|(i,b.get(i+3).copied()));
  for (i,c) in [(0,0xb3),(12,0xb5),(22,0xb8),(30,0),(38,0xb5)]{if codes.next()!=Some((i,Some(c))){return Err(reject());}}
  let h=(usize::from(b[5]&15)<<8)|usize::from(b[6]);let w=(usize::from(b[4])<<4)|usize::from(b[5]>>4);
  if !(16..=320).contains(&w)||!(16..=240).contains(&h)||!(1..=4).contains(&(b[7]>>4))||b[16]>>4!=1||b[17]&8==0||b[17]&7!=2||b[18]&0xe0!=0||b[35]&0x38!=8||b[42]>>4!=8||b[44]&3!=3||b[46]&0x80==0{return Err(reject());}
  for row in 1..=h.div_ceil(16){match codes.next(){Some((i,Some(c))) if usize::from(c)==row&&(row!=1||i==47)&&i+5<b.len()=>(),_=>return Err(reject())}}
  if codes.next().is_some(){return Err(reject());}
  let mut buf=b.to_vec();buf[7]=(buf[7]&15)|if self.wide{0x30}else{0x20};let mut a=PacketAnnotations::default();for tag in p.metadata(){a.push_tag(tag.clone())?;}
  Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&buf)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},a)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e.0<=self.epoch.0{return Err(state())}self.epoch=e;self.closed=false;Ok(())}
}
