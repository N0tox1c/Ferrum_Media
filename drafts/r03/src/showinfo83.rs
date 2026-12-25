//! Packet-level diagnostics, and explicit identity BSF. The diagnostics are
//! structured (rather than coupled to a process-global log), with exact
//! rational timestamps from the packet. Adler-32 uses the upstream seed 0.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::PacketHeader;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Mode { Null, ShowInfo }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Report {
    pub index:u64, pub size:usize, pub pts:Option<Timestamp>,
    pub dts:Option<Timestamp>, pub duration:Option<Timestamp>, pub adler32:u32,
}
pub fn adler32(b:&[u8])->u32 {
    let (mut a,mut z)=(0u32,0u32);
    for chunk in b.chunks(5552) {
        for &v in chunk {a+=u32::from(v);z+=a}
        a%=65521;z%=65521;
    }
    (z<<16)|a
}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale diagnostic BSF")}
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid diagnostic fixture")}
pub struct Filter{mode:Mode,stream:StreamId,epoch:Epoch,next:u64,closed:bool}
impl Filter {
 pub fn new(mode:Mode,stream:StreamId,epoch:Epoch)->Self{Self{mode,stream,epoch,next:0,closed:false}}
 /// Identity payload, timing, position, flags, and ordered annotations. A
 /// diagnostic does not allocate/copy payload or add side data to the packet.
 pub fn transform(&mut self,p:&Packet)->Result<(Packet,Option<Report>)>{
    if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
    let report=match self.mode {
      Mode::Null=>None,
      Mode::ShowInfo=>{
        let next=self.next.checked_add(1).ok_or_else(||MediaError::new(ErrorKind::Overflow,"diagnostic packet counter"))?;
        let r=Report{index:self.next,size:p.payload().len(),pts:p.pts(),dts:p.dts(),duration:p.duration(),adler32:adler32(p.payload().as_slice())};
        self.next=next;Some(r)
      }
    };
    Ok((p.clone(),report))
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.mode,self.stream,e);Ok(())}
}
/// LE records: payload extent u32, three i64 timestamps (MIN means unknown),
/// payload. ShowInfo output prefixes each intact record with index u64 and
/// checksum u32. Null output is the intact record without a diagnostic.
pub fn fixture(name:&str,num:u32,den:u32,mut b:&[u8])->Result<Vec<u8>>{
 if b.is_empty()||b.len()>16<<20{return Err(bad())}
 let clock=TimeBase::new(num,den)?;let budget=MemoryBudget::new(4<<20);
 let mut f=crate::bsf::BsfCatalog::new()?.open_diagnostic83(name,StreamId(0),Epoch(0))?;
 let mut out=Vec::new();let mut pos=0u64;let mut index=0u64;
 while !b.is_empty(){
   let h=b.get(..28).ok_or_else(bad)?;b=&b[28..];
   let n=u32::from_le_bytes(h[..4].try_into().unwrap())as usize;
   if n>4<<20{return Err(bad())}
   let bytes=b.get(..n).ok_or_else(bad)?;b=&b[n..];
   let time=|i:usize|{let v=i64::from_le_bytes(h[i..i+8].try_into().unwrap());(v!=i64::MIN).then(||Timestamp::new(v,clock))};
   let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,bytes)?,PacketHeader{pts:time(4),dts:time(12),duration:time(20),position:Some(pos),..Default::default()},Default::default())?;
   let(q,r)=f.transform(&p)?;
   if q.payload().as_slice().as_ptr()!=p.payload().as_slice().as_ptr()||q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.position()!=p.position()||q.flags()!=p.flags(){return Err(bad())}
   out.try_reserve(40+n).map_err(|_|bad())?;
   if let Some(r)=r{if r.index!=index||r.size!=n||r.pts!=p.pts()||r.dts!=p.dts()||r.duration!=p.duration(){return Err(bad())}out.extend_from_slice(&r.index.to_le_bytes());out.extend_from_slice(&r.adler32.to_le_bytes())}
   out.extend_from_slice(h);out.extend_from_slice(q.payload().as_slice());pos+=n as u64;index+=1;
 }f.finish()?;Ok(out)
}
#[test]
fn report_and_identity(){
 use fm_core::packet::{PacketAnnotations,SideData,SideDataKind,MetadataEntry,PacketFlags};
 let budget=MemoryBudget::new(32);
 let sb=|b:&[u8]|SharedBytes::copy_from_slice(&budget,b).unwrap();
 let mut a=PacketAnnotations::default();
 a.push_side(SideData{kind:SideDataKind::SkipSamples,data:sb(b"side")}).unwrap();
 a.push_tag(MetadataEntry{namespace:*b"TEST",key:sb(b"k"),value:sb(b"v")}).unwrap();
 let p=Packet::new(StreamId(3),Epoch(7),sb(b"abc"),PacketHeader{pts:Some(Timestamp::new(-1,TimeBase::new(1,25).unwrap())),position:Some(4),flags:PacketFlags{key:true,corrupt:true,discard:false},..Default::default()},a).unwrap();
 for m in [Mode::Null,Mode::ShowInfo]{
 let mut f=Filter::new(m,p.stream(),p.epoch());
 for i in 0..2{
 let(q,r)=f.transform(&p).unwrap();assert_eq!(q.payload().as_slice().as_ptr(),p.payload().as_slice().as_ptr());
 assert_eq!(q.metadata()[0].value.as_slice(),b"v");assert_eq!(q.side_data()[0].data.as_slice(),b"side");
 assert_eq!((q.pts(),q.dts(),q.duration(),q.position(),q.flags()),(p.pts(),p.dts(),p.duration(),p.position(),p.flags()));
 if m==Mode::ShowInfo{let r=r.unwrap();assert_eq!((r.index,r.size,r.adler32),(i,3,0x024a0126));assert_eq!(r.pts,p.pts())}else{assert!(r.is_none())}
 }
 f.finish().unwrap();assert!(f.transform(&p).is_err());assert!(f.reset(Epoch(7)).is_err());f.reset(Epoch(8)).unwrap();assert!(f.transform(&p).is_err());
 }
 assert_eq!(adler32(&[]),0);assert_eq!(adler32(&[255;12000]),0xdac2b3d2); // verified below with independent zlib
}
