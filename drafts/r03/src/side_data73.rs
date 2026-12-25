//! Packet skip-samples side-data removal profile. Preserves packet payload,
//! timestamps, flags, position, all unrelated annotations and their order.
//! No implicit gapless adjustment or codec-specific payload rewrite.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketAnnotations,SideData,SideDataKind};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid skip-samples removal fixture")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale side-data BSF")}
pub struct Filter{stream:StreamId,epoch:Epoch,closed:bool}
impl Filter{
 pub fn new(stream:StreamId,epoch:Epoch)->Self{Self{stream,epoch,closed:false}}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
 if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
 if !p.side_data().iter().any(|d|d.kind==SideDataKind::SkipSamples){return Ok(p.clone())}
 let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}for sd in p.side_data(){if sd.kind!=SideDataKind::SkipSamples{tags.push_side(sd.clone())?}}
 Packet::new(self.stream,self.epoch,p.payload().clone(),PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e);Ok(())}
}
/// LE u32 payload extent, LE i64 pts/dts/duration, u8 side count (0/1),
/// optional 10-byte skip-samples block, payload. Output retains record
/// structure with side count reduced to zero, payload unchanged.
pub fn fixture(mut b:&[u8])->Result<Vec<u8>>{
 if b.is_empty()||b.len()>16<<20{return Err(bad())}let budget=MemoryBudget::new(8<<20);let s=StreamId(0);let e=Epoch(0);let clock=TimeBase::new(1,48000)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_skip_samples73("side_data",s,e)?;let mut pos=0u64;let mut out=Vec::new();
 while !b.is_empty(){let h=b.get(..29).ok_or_else(bad)?;b=&b[29..];let n=u32::from_le_bytes(h[..4].try_into().unwrap())as usize;let stamp=|i:usize|Some(Timestamp::new(i64::from_le_bytes(h[i..i+8].try_into().unwrap()),clock));let mut tags=PacketAnnotations::default();
 match h[28]{0=>{},1=>{let side=b.get(..10).ok_or_else(bad)?;b=&b[10..];tags.push_side(SideData{kind:SideDataKind::SkipSamples,data:SharedBytes::copy_from_slice(&budget,side)?})?},_=>return Err(bad())}
 if n==0||n>4<<20{return Err(bad())}let raw=b.get(..n).ok_or_else(bad)?;b=&b[n..];
 let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,raw)?,PacketHeader{pts:stamp(4),dts:stamp(12),duration:stamp(20),position:Some(pos),..Default::default()},tags)?;
 let q=f.transform(&p)?;if q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.position()!=p.position()||!q.side_data().is_empty()||q.payload().as_slice().as_ptr()!=p.payload().as_slice().as_ptr(){return Err(bad())}
 out.try_reserve(29+n).map_err(|_|bad())?;out.extend_from_slice(&h[..28]);out.push(0);out.extend_from_slice(q.payload().as_slice());pos+=n as u64;
 }f.finish()?;Ok(out)
}
#[test]fn ordered_preservation_and_epoch(){
 use fm_core::packet::MetadataEntry;let b=MemoryBudget::new(64);let sb=|v:&[u8]|SharedBytes::copy_from_slice(&b,v).unwrap();let mut t=PacketAnnotations::default();
 for (kind,v) in [(SideDataKind::SkipSamples,&[0;10][..]),(SideDataKind::DisplayMatrix,&[1;3][..]),(SideDataKind::SkipSamples,&[2;10][..]),(SideDataKind::CodecConfiguration,&[3;2][..])]{t.push_side(SideData{kind,data:sb(v)}).unwrap()}
 t.push_tag(MetadataEntry{namespace:*b"TEST",key:sb(b"k"),value:sb(b"v")}).unwrap();let p=Packet::new(StreamId(7),Epoch(0),sb(b"abc"),Default::default(),t).unwrap();let mut f=Filter::new(p.stream(),p.epoch());let q=f.transform(&p).unwrap();assert_eq!(q.side_data().iter().map(|d|d.kind).collect::<Vec<_>>(),[SideDataKind::DisplayMatrix,SideDataKind::CodecConfiguration]);assert_eq!(q.metadata()[0].value.as_slice(),b"v");assert_eq!(q.payload().as_slice().as_ptr(),p.payload().as_slice().as_ptr());f.finish().unwrap();assert!(f.transform(&p).is_err());assert!(f.reset(Epoch(0)).is_err());f.reset(Epoch(1)).unwrap();assert!(f.transform(&p).is_err())
}
