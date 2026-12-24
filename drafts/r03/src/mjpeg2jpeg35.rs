//! AVI1 abbreviated baseline MJPEG to JFIF with fixed standard Huffman tables.
//! Profile: zero-filled 16-byte AVI1 APP0 (one progressive frame), 8-bit three
//! components, standard table selectors, no existing DHT, no restart/scans.
//! The fixed JPEG Annex K tables are normative data, verified byte-for-byte
//! against an independently encoded default-Huffman JPEG from FFmpeg 9.1.
//! No entropy decode, arbitrary AVI headers, field pairs or optimized tables.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketAnnotations,PacketFlags};
const CAP:usize=8<<20;
const AVI1:[u8;20]=[255,216,255,224,0,16,65,86,73,49,0,0,0,0,0,0,0,0,0,0];
const JFIF:[u8;20]=[255,216,255,224,0,16,74,70,73,70,0,1,1,0,0,0,0,0,0,0];
const DHT:[u8;420]=[
 255,196,1,162,0,0,1,5,1,1,1,1,1,1,0,0,0,0,0,0,
 0,0,1,2,3,4,5,6,7,8,9,10,11,1,0,3,1,1,1,1,
 1,1,1,1,1,0,0,0,0,0,0,1,2,3,4,5,6,7,8,9,
 10,11,16,0,2,1,3,3,2,4,3,5,5,4,4,0,0,1,125,1,
 2,3,0,4,17,5,18,33,49,65,6,19,81,97,7,34,113,20,50,129,
 145,161,8,35,66,177,193,21,82,209,240,36,51,98,114,130,9,10,22,23,
 24,25,26,37,38,39,40,41,42,52,53,54,55,56,57,58,67,68,69,70,
 71,72,73,74,83,84,85,86,87,88,89,90,99,100,101,102,103,104,105,106,
 115,116,117,118,119,120,121,122,131,132,133,134,135,136,137,138,146,147,148,149,
 150,151,152,153,154,162,163,164,165,166,167,168,169,170,178,179,180,181,182,183,
 184,185,186,194,195,196,197,198,199,200,201,202,210,211,212,213,214,215,216,217,
 218,225,226,227,228,229,230,231,232,233,234,241,242,243,244,245,246,247,248,249,
 250,17,0,2,1,2,4,4,3,4,7,5,4,4,0,1,2,119,0,1,
 2,3,17,4,5,33,49,6,18,65,81,7,97,113,19,34,50,129,8,20,
 66,145,161,177,193,9,35,51,82,240,21,98,114,209,10,22,36,52,225,37,
 241,23,24,25,26,38,39,40,41,42,53,54,55,56,57,58,67,68,69,70,
 71,72,73,74,83,84,85,86,87,88,89,90,99,100,101,102,103,104,105,106,
 115,116,117,118,119,120,121,122,130,131,132,133,134,135,136,137,138,146,147,148,
 149,150,151,152,153,154,162,163,164,165,166,167,168,169,170,178,179,180,181,182,
 183,184,185,186,194,195,196,197,198,199,200,201,202,210,211,212,213,214,215,216,
 217,218,226,227,228,229,230,231,232,233,234,242,243,244,245,246,247,248,249,250,
];
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"AVI1 abbreviated baseline JPEG profile")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"mjpeg2jpeg output quota")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale MJPEG filter")}
fn size(b:&[u8])->Result<usize>{let a=b.get(..2).ok_or_else(bad)?;Ok(u16::from_be_bytes([a[0],a[1]])as usize)}
fn inspect(b:&[u8])->Result<()>{
 if b.len()>CAP{return Err(cap())}if !b.starts_with(&AVI1)||!b.ends_with(&[255,217]){return Err(bad())}
 let mut i=AVI1.len();let mut sof=false;let mut tables=0u8;let mut selectors=0u8;
 loop{
  let h=b.get(i..i+4).ok_or_else(bad)?;if h[0]!=255{return Err(bad())}let n=size(&h[2..])?;if n<2{return Err(bad())}let end=i+2+n;let body=b.get(i+4..end).ok_or_else(bad)?;
  match h[1]{
   0xdb if !sof=>{if body.is_empty()||body.len()%65!=0{return Err(bad())}for t in body.chunks_exact(65){if t[0]>1||tables&(1<<t[0])!=0||t[1..].contains(&0){return Err(bad())}tables|=1<<t[0]}},
   0xc0 if !sof=>{if body.len()!=15||body[0]!=8||size(&body[1..])?==0||size(&body[3..])?==0||body[5]!=3{return Err(bad())}
    for (j,p) in body[6..].chunks_exact(3).enumerate(){if p[0]!=j as u8+1||p[2]>1||!matches!(p[1],0x11|0x21|0x22|0x12){return Err(bad())}selectors|=1<<p[2]}
    sof=true},
   0xda if sof&&tables&selectors==selectors=>{if body!=[3,1,0x00,2,0x11,3,0x11,0,63,0]{return Err(bad())}
    i=end;let tail=b.len()-2;if i>=tail{return Err(bad())}while i<tail{if b[i]==255{if i+1>=tail||b[i+1]!=0{return Err(bad())}i+=2}else{i+=1}}return Ok(())},
   _=>return Err(bad())
  }i=end
 }
}
pub struct Filter{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl Filter{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{budget,stream,epoch,closed:false}}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  if !p.flags().key||p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}let b=p.payload().as_slice();inspect(b)?;
  let len=b.len().checked_add(DHT.len()).ok_or_else(cap)?;if len>CAP||len>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap())}
  let mut v=Vec::new();v.try_reserve_exact(len).map_err(|_|cap())?;v.extend_from_slice(&JFIF);v.extend_from_slice(&DHT);v.extend_from_slice(&b[AVI1.len()..]);let mut a=PacketAnnotations::default();for tag in p.metadata(){a.push_tag(tag.clone())?;}
  Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&v)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},a)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}self.epoch=e;self.closed=false;Ok(())}
}
pub fn fixture(b:&[u8])->Result<Vec<u8>>{
 let budget=MemoryBudget::new(24<<20);let t=Some(fm_core::Timestamp::new(-7,fm_core::TimeBase::new(1,25)?));
 let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:t,dts:t,duration:Some(fm_core::Timestamp::new(1,fm_core::TimeBase::new(1,25)?)),position:Some(19),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_mjpeg2jpeg("mjpeg2jpeg",budget,StreamId(0),Epoch(0))?;let q=f.transform(&p)?;if q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.position()!=p.position()||q.flags()!=p.flags(){return Err(bad())}f.finish()?;Ok(q.payload().as_slice().to_vec())
}
#[cfg(test)]mod tests{use super::*;#[test]fn normative_table_extent(){assert_eq!(size(&DHT[2..]).unwrap()+2,DHT.len());let mut i=4;let mut ids=vec![];while i<DHT.len(){ids.push(DHT[i]);i+=17+DHT[i+1..i+17].iter().map(|x|usize::from(*x)).sum::<usize>()}assert_eq!(i,DHT.len());assert_eq!(ids,[0,1,16,17]);let mut f=Filter::new(MemoryBudget::new(1),StreamId(0),Epoch(0));f.finish().unwrap();assert!(f.finish().is_err());assert!(f.reset(Epoch(0)).is_err());f.reset(Epoch(1)).unwrap();}}
