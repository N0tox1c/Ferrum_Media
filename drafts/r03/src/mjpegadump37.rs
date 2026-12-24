//! QuickTime MJPEG-A field offset header insertion, one complete baseline picture.
//! Strict marker structure via the native MJPEG parser. No interlaced pairs,
//! duplicate structural tables or existing APP1.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketAnnotations,PacketFlags};
const CAP:usize=8<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"MJPEG-A baseline single picture")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"MJPEG-A extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed MJPEG-A BSF")}
fn inspect(b:&[u8])->Result<[u32;5]>{
 if b.len()>CAP{return Err(cap())}
 let mut p=crate::mjpeg_parser35::Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(CAP));let mut count=0;for c in b.chunks(65536){count+=p.feed(c)?.len()}p.finish()?;if count!=1{return Err(bad())}
 let mut i=2;let mut offs=[0u32;5];loop{
 let h=b.get(i..i+4).ok_or_else(bad)?;let n=u16::from_be_bytes([h[2],h[3]])as usize;
 let slot=match h[1]{0xdb=>Some(0),0xc4=>Some(1),0xc0=>Some(2),0xda=>Some(3),0xe1=>return Err(bad()),_=>None};
 if let Some(s)=slot{if offs[s]!=0{return Err(bad())}offs[s]=(i+46)as u32}
 if h[1]==0xda{offs[4]=(i+46+n)as u32;break}
 i+=2+n;
 }if offs.contains(&0){return Err(bad())}Ok(offs)
}
pub struct Filter{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl Filter{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{budget,stream,epoch,closed:false}}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  if !p.flags().key||p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}let b=p.payload().as_slice();let offs=inspect(b)?;
  let len=b.len().checked_add(44).ok_or_else(cap)?;if len>CAP||len>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap())}
  let mut v=Vec::new();v.try_reserve_exact(len).map_err(|_|cap())?;v.extend_from_slice(&[255,216,255,225,0,42,0,0,0,0]);v.extend_from_slice(b"mjpg");for n in [len as u32,len as u32,0,offs[0],offs[1],offs[2],offs[3],offs[4]]{v.extend_from_slice(&n.to_be_bytes())}v.extend_from_slice(&b[2..]);let mut a=PacketAnnotations::default();for tag in p.metadata(){a.push_tag(tag.clone())?;}
  Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&v)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},a)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}self.epoch=e;self.closed=false;Ok(())}
}
pub fn fixture(b:&[u8])->Result<Vec<u8>>{
 let budget=MemoryBudget::new(24<<20);let t=Some(fm_core::Timestamp::new(-7,fm_core::TimeBase::new(1,25)?));
 let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:t,dts:t,duration:Some(fm_core::Timestamp::new(1,fm_core::TimeBase::new(1,25)?)),position:Some(19),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_mjpegadump("mjpegadump",budget,StreamId(0),Epoch(0))?;let q=f.transform(&p)?;if q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.position()!=p.position()||q.flags()!=p.flags(){return Err(bad())}f.finish()?;Ok(q.payload().as_slice().to_vec())
}
