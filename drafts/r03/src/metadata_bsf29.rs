//! Narrow metadata-only OpusHead gain and VP9 profile-0 shown keyframe
//! colour changes. Neither rewrites media samples nor decodes entropy.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketAnnotations,SideDataKind};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"unsupported or invalid metadata profile")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale metadata filter")}
pub struct OpusGain{head:SharedBytes,stream:StreamId,epoch:Epoch,closed:bool}
impl OpusGain{
 pub fn new(head:&[u8],gain:i16,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Result<Self>{
  if head.len()!=19||&head[..8]!=b"OpusHead"||head[8]!=1||!matches!(head[9],1|2)||head[18]!=0{return Err(bad());}
  let mut h=[0;19];h.copy_from_slice(head);h[16..18].copy_from_slice(&gain.to_le_bytes());
  Ok(Self{head:SharedBytes::copy_from_slice(&budget,&h)?,stream,epoch,closed:false})
 }
 pub fn configuration(&self)->&[u8]{self.head.as_slice()}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state());}
  if p.flags().corrupt||p.flags().discard||p.side_data().iter().any(|d|d.kind==SideDataKind::CodecConfiguration){return Err(bad());}
  crate::opus_parser25::Header::parse(p.payload().as_slice())?;
  Ok(p.clone())
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state());}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state());}self.epoch=e;self.closed=false;Ok(())}
}
pub struct Vp9Color{color:u8,full:bool,budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl Vp9Color{
 pub fn new(color:u8,full:bool,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Result<Self>{
  if color>5{return Err(bad());}Ok(Self{color,full,budget,stream,epoch,closed:false})
 }
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state());}
  let b=p.payload().as_slice();
  if b.len()<16||b.len()>4*1024*1024||!matches!(b[0],0x82|0x83)||b[1..4]!=[0x49,0x83,0x42]||b[4]>>5>5||!p.flags().key||p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad());}
  let m=b[b.len()-1];if m&0xe0==0xc0{let n=2+usize::from((m&7)+1)*usize::from(((m>>3)&3)+1);if b.len()>=n&&b[b.len()-n]==m{return Err(bad());}}
  // Fixed profile 0, 8 bit 4:2:0 and non-RGB; nibble is length preserving.
  if b.len()>self.budget.limit().saturating_sub(self.budget.used()){return Err(MediaError::new(ErrorKind::ResourceLimit,"VP9 metadata output quota"));}
  let mut bytes=Vec::new();bytes.try_reserve_exact(b.len()).map_err(|_|MediaError::new(ErrorKind::ResourceLimit,"VP9 metadata temporary allocation"))?;bytes.extend_from_slice(b);bytes[4]=(bytes[4]&15)|(self.color<<5)|(u8::from(self.full)<<4);
  let mut a=PacketAnnotations::default();for tag in p.metadata(){a.push_tag(tag.clone())?;}
  Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&bytes)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},a)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state());}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state());}self.epoch=e;self.closed=false;Ok(())}
}
fn packet(b:&[u8],budget:&MemoryBudget)->Result<Packet>{
 let t=Some(fm_core::Timestamp::new(-7,fm_core::TimeBase::new(1,1000)?));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(budget,b)?,PacketHeader{pts:t,dts:t,flags:fm_core::packet::PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())
}
pub fn fixture_opus(gain:i16,b:&[u8])->Result<Vec<u8>>{
 let h=b.get(..19).ok_or_else(bad)?;let budget=MemoryBudget::new(8*1024*1024);let p=packet(&b[19..],&budget)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_opus_gain("opus_metadata",h,gain,budget,StreamId(0),Epoch(0))?;
 let q=f.transform(&p)?;if q.pts()!=p.pts()||q.payload().as_slice().as_ptr()!=p.payload().as_slice().as_ptr(){return Err(bad());}
 let mut v=f.configuration().to_vec();v.extend_from_slice(q.payload().as_slice());f.finish()?;Ok(v)
}
pub fn fixture_vp9(color:u8,full:bool,b:&[u8])->Result<Vec<u8>>{
 let budget=MemoryBudget::new(16*1024*1024);let p=packet(b,&budget)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_vp9_color("vp9_metadata",color,full,budget,StreamId(0),Epoch(0))?;
 let q=f.transform(&p)?;if q.pts()!=p.pts()||q.dts()!=p.dts()||q.flags()!=p.flags(){return Err(bad());}f.finish()?;Ok(q.payload().as_slice().to_vec())
}
#[cfg(test)]
mod tests{
use super::*;
#[test]fn config_and_epoch(){
 let budget=MemoryBudget::new(128);let mut h=*b"OpusHead\x01\x01\0\0\x80\xbb\0\0\x01\x02\0";
 let mut f=OpusGain::new(&h,-512,budget.clone(),StreamId(0),Epoch(0)).unwrap();
 assert_eq!(&f.configuration()[16..18],&(-512i16).to_le_bytes());assert_eq!(&f.configuration()[..16],&h[..16]);
 let p=packet(&[0xf8,0xff,0xfe],&budget).unwrap();assert_eq!(f.transform(&p).unwrap().pts(),p.pts());f.finish().unwrap();assert!(f.transform(&p).is_err());f.reset(Epoch(1)).unwrap();assert!(f.transform(&p).is_err());
 h[18]=1;assert!(OpusGain::new(&h,0,budget,StreamId(0),Epoch(0)).is_err());
}
}
