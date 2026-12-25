//! Annex-B Dolby Vision dual-layer NAL demultiplexing. Four modes:
//! base layer or wrapped enhancement layer, each with optional opaque
//! RPU NAL retention. Layer-zero HEVC only, explicit packet boundaries.
//! Does not parse Dolby Vision RPU contents, modify DOVI configuration,
//! combine layers, or decode a picture.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketAnnotations};
const CAP:usize=4<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported HEVC dual-layer Annex-B framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"dual-layer Annex-B extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale dual-layer filter")}
#[derive(Clone,Copy,Debug)]pub enum Mode{Bl,BlRpu,El,ElRpu}
impl Mode{fn base(self)->bool{matches!(self,Self::Bl|Self::BlRpu)}fn keep_rpu(self)->bool{matches!(self,Self::BlRpu|Self::ElRpu)}}
fn ty(nal:&[u8])->Result<u8>{
 let b=nal.get(..3).ok_or_else(bad)?;
 if b[0]&0x81!=0||b[1]&0xf8!=0||b[1]&7==0{return Err(bad())}let t=b[0]>>1;
 if !(t<=40||t==62||t==63){return Err(bad())}Ok(t)
}
fn next(b:&[u8],start:usize)->Option<usize>{b.get(start..)?.windows(3).position(|w|w==[0,0,1]).map(|v|v+start)}
fn split(mode:Mode,b:&[u8])->Result<Vec<u8>>{
 if b.len()>CAP{return Err(cap())}
 let start=next(b,0).ok_or_else(bad)?;
 if start>1||b[..start].iter().any(|&v|v!=0){return Err(bad())}
 let mut at=start+3;let mut out=Vec::new();let mut count=0usize;
 loop{
 let end=next(b,at).unwrap_or(b.len());let n=b.get(at..end).ok_or_else(bad)?;let t=ty(n)?;
 let selected=match t{
 62=>if mode.keep_rpu(){Some(n)}else{None},
 63=>{let inner=n.get(2..).ok_or_else(bad)?;if ty(inner)?>40{return Err(bad())}if mode.base(){None}else{Some(inner)}},
 _=>if mode.base(){Some(n)}else{None}
 };
 count+=1;if count>4096{return Err(cap())}
 if let Some(v)=selected{
 let n=out.len().checked_add(4+v.len()).filter(|&v|v<=CAP).ok_or_else(cap)?;
 out.try_reserve(n-out.len()).map_err(|_|cap())?;
 // FFmpeg CBS recognizes the three-byte delimiter and preserves any
 // preceding zero as the previous opaque NAL's trailing byte. Canonical
 // output always uses a four-byte delimiter.
 out.extend_from_slice(&[0,0,0,1]);out.extend_from_slice(v);
 }
 if end==b.len(){break}at=end+3;
 }Ok(out)
}
pub struct Filter{mode:Mode,budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl Filter{
 pub fn new(mode:Mode,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{mode,budget,stream,epoch,closed:false}}
 pub fn transform(&mut self,p:&Packet)->Result<Option<Packet>>{
 if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
 if p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}
 let b=split(self.mode,p.payload().as_slice())?;if b.is_empty(){return Ok(None)}
 let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
 Ok(Some(Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&b)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)?))
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}self.epoch=e;self.closed=false;Ok(())}
}
/// Repeated LE u32 size + Annex-B packet, returns LE u64 source index,
/// LE u32 output extent and transformed payload for each retained packet.
pub fn fixture(mode:Mode,mut input:&[u8])->Result<Vec<u8>>{
 if input.is_empty()||input.len()>16<<20{return Err(cap())}let budget=MemoryBudget::new(CAP*2);let s=StreamId(0);let e=Epoch(0);let clock=TimeBase::new(1,25)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_dovi_split75("dovi_split",mode,budget.clone(),s,e)?;let mut i=0u64;let mut pos=0u64;let mut out=Vec::new();
 while !input.is_empty(){let h=input.get(..4).ok_or_else(bad)?;let n=u32::from_le_bytes(h.try_into().unwrap())as usize;input=&input[4..];let b=input.get(..n).ok_or_else(bad)?;input=&input[n..];let t=Some(Timestamp::new(i as i64,clock));
 let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new(1,clock)),position:Some(pos),..Default::default()},Default::default())?;
 if let Some(q)=f.transform(&p)?{if q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.position()!=p.position()||q.flags()!=p.flags(){return Err(bad())}let d=q.payload().as_slice();out.try_reserve(12+d.len()).map_err(|_|cap())?;out.extend_from_slice(&i.to_le_bytes());out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(d)}
 i+=1;pos+=n as u64;
 }f.finish()?;Ok(out)
}
#[test]fn wrapper_and_epoch(){let b=[0,0,0,1,2,1,0x80,0,0,0,1,0x7e,1,2,1,0x81,0,0,1,0x7c,1,0x82];
 assert_eq!(split(Mode::Bl,&b).unwrap(),[0,0,0,1,2,1,0x80,0]);
 assert_eq!(split(Mode::ElRpu,&b).unwrap(),[0,0,0,1,2,1,0x81,0,0,0,1,0x7c,1,0x82]);
 let budget=MemoryBudget::new(128);let s=StreamId(0);let e=Epoch(0);let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,&b).unwrap(),Default::default(),Default::default()).unwrap();let mut f=Filter::new(Mode::El,budget,s,e);assert!(f.transform(&p).unwrap().is_some());f.finish().unwrap();assert!(f.transform(&p).is_err());assert!(f.reset(e).is_err());f.reset(Epoch(1)).unwrap();assert!(f.transform(&p).is_err())
}
