//! JPEG single APP record sidecar insertion immediately following SOI (jpegapp compatible).
//! Strict baseline single-scan JPEG marker framing; no entropy decode,
//! EXIF interpretation, APP0 rewriting, multiple JPEGs or progressive scans.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketAnnotations,PacketFlags};
const CAP:usize=8<<20;
const APP_CAP:usize=64<<10;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"JPEG APP sidecar or baseline frame framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"JPEG APP output quota")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale JPEG APP filter")}
fn size(b:&[u8])->Result<usize>{let a=b.get(..2).ok_or_else(bad)?;Ok(u16::from_be_bytes([a[0],a[1]])as usize)}
fn inspect(b:&[u8])->Result<()>{
 if b.len()>CAP{return Err(cap())}if !b.starts_with(&[255,216])||!b.ends_with(&[255,217]){return Err(bad())}
 let mut i=2;let mut sof=false;let mut dqt=false;let mut dht=false;let mut comps=0;
 loop{
  let h=b.get(i..i+4).ok_or_else(bad)?;if h[0]!=255{return Err(bad())}let n=size(&h[2..])?;if n<2{return Err(bad())}let end=i+2+n;let body=b.get(i+4..end).ok_or_else(bad)?;
  match h[1]{
   0xe0..=0xef|0xfe=>{},
   0xdb=>{if n<67{return Err(bad())}dqt=true},
   0xc4=>{if n<20{return Err(bad())}dht=true},
   0xc0 if !sof=>{if body.len()<6||body[0]!=8||size(&body[1..])?==0||size(&body[3..])?==0{return Err(bad())}
    comps=usize::from(body[5]);if !matches!(comps,1|3)||body.len()!=6+3*comps{return Err(bad())}sof=true},
   0xda if sof&&dqt&&dht=>{if body.len()!=4+2*comps||usize::from(body[0])!=comps||body[body.len()-3..]!=[0,63,0]{return Err(bad())}
    i=end;let tail=b.len()-2;if i>=tail{return Err(bad())}while i<tail{if b[i]==255{if i+1>=tail||b[i+1]!=0{return Err(bad())}i+=2}else{i+=1}}return Ok(())},
   _=>return Err(bad())
  }i=end
 }
}
pub struct AppFilter{apps:Vec<u8>,budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl AppFilter{
 pub fn new(sidecar:&[u8],budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Result<Self>{
  if sidecar.is_empty()||sidecar.len()>APP_CAP{return Err(cap())}
  let mut i=0;let mut apps=Vec::new();apps.try_reserve_exact(sidecar.len()).map_err(|_|cap())?;
  while i<sidecar.len(){let h=sidecar.get(i..i+4).ok_or_else(bad)?;let n=u32::from_be_bytes(h.try_into().unwrap())as usize;i+=4;
   if !(4..=65537).contains(&n){return Err(bad())}let a=sidecar.get(i..i+n).ok_or_else(bad)?;if a[0]!=255||!(0xe1..=0xef).contains(&a[1])||size(&a[2..])?!=n-2{return Err(bad())}
   apps.extend_from_slice(a);i+=n;if i!=sidecar.len(){return Err(bad())}
  }
  Ok(Self{apps,budget,stream,epoch,closed:false})
 }
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  if !p.flags().key||p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}let b=p.payload().as_slice();inspect(b)?;
  let len=b.len().checked_add(self.apps.len()).ok_or_else(cap)?;if len>CAP||len>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap())}
  let mut v=Vec::new();v.try_reserve_exact(len).map_err(|_|cap())?;v.extend_from_slice(&b[..2]);v.extend_from_slice(&self.apps);v.extend_from_slice(&b[2..]);let mut a=PacketAnnotations::default();for tag in p.metadata(){a.push_tag(tag.clone())?;}
  Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&v)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},a)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}self.epoch=e;self.closed=false;Ok(())}
}
pub fn fixture_hex(h:&str,b:&[u8])->Result<Vec<u8>>{
 fn hex(x:u8)->Result<u8>{match x{b'0'..=b'9'=>Ok(x-b'0'),b'a'..=b'f'=>Ok(x-b'a'+10),b'A'..=b'F'=>Ok(x-b'A'+10),_=>Err(bad())}}
 if h.len()%2!=0||h.len()>APP_CAP*2{return Err(bad())}let mut s=vec![];for p in h.as_bytes().chunks_exact(2){s.push(hex(p[0])?*16+hex(p[1])?)}
 let budget=MemoryBudget::new(24<<20);let t=Some(fm_core::Timestamp::new(-7,fm_core::TimeBase::new(1,25)?));
 let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:t,dts:t,position:Some(19),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_jpegapp("jpegapp",&s,budget,StreamId(0),Epoch(0))?;let q=f.transform(&p)?;if q.pts()!=p.pts()||q.dts()!=p.dts()||q.position()!=p.position()||q.flags()!=p.flags(){return Err(bad())}f.finish()?;Ok(q.payload().as_slice().to_vec())
}
#[cfg(test)]mod tests{use super::*;#[test]fn sidecar_validation(){let b=MemoryBudget::new(128);let s=StreamId(0);let e=Epoch(0);assert!(AppFilter::new(&[0,0,0,4,255,225,0,2],b.clone(),s,e).is_ok());assert!(AppFilter::new(&[0,0,0,4,255,224,0,2],b.clone(),s,e).is_err());assert!(AppFilter::new(&[0,0,0,4,255,225,0,3],b,s,e).is_err())}}
