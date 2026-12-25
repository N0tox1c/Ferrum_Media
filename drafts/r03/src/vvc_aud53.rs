//! VVC metadata AUD pass/insert/remove on a canonical single I-only IDR
//! Wave29 configuration. Rewrites 4-byte PH/slice start codes to 3-byte as
//! the pinned oracle does. No generic VVC parameter/picture parsing or
//! entropy validation, and no length-prefixed or multiview input.
use fm_core::{BufferPool,Epoch,ErrorKind,MediaError,MemoryBudget,Packet,Result,SharedBytes,StreamId,TimeBase,Timestamp};
use fm_core::packet::{PacketHeader,PacketAnnotations,PacketFlags};
pub use crate::aud_bsf26::Mode;
const CAP:usize=16*1024;
const AUD:&[u8]=&[0,0,0,1,0,0xa1,0x88];
const PH:&[u8]=&[0,0,1,0,0x99,0x88,0,0xb8];
const SL:&[u8]=&[0,0,1,0,0x41];
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"VVC fixed IDR AUD framing")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"VVC AUD packet extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale VVC AUD filter")}
fn split(b:&[u8])->Result<(bool,&[u8])>{
 if b.len()>CAP{return Err(limit())}
 let (aud,b)=if let Some(x)=b.strip_prefix(AUD){(true,x)}else{(false,b)};
 let prefix=crate::vvc_parser30::PREFIX;
 let a=prefix.get(..51).ok_or_else(bad)?;
 let b=b.strip_prefix(a).ok_or_else(bad)?;
 let b=if b.starts_with(&[0,0,0,1]){&b[1..]}else{b};
 let b=b.strip_prefix(PH).ok_or_else(bad)?;
 let b=if b.starts_with(&[0,0,0,1]){&b[1..]}else{b};
 let slice=b.strip_prefix(SL).ok_or_else(bad)?;
 if slice.len()<4||slice[0]&0x80!=0||slice.last()==Some(&0)||slice.windows(3).any(|x|x[0]==0&&x[1]==0&&x[2]<3){return Err(bad())}
 Ok((aud,slice))
}
pub struct Filter{mode:Mode,budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl Filter{
 pub fn new(mode:Mode,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{mode,budget,stream,epoch,closed:false}}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  if !p.flags().key||p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}
  let (aud,slice)=split(p.payload().as_slice())?;
  let emit=match self.mode{Mode::Pass=>aud,Mode::Insert=>true,Mode::Remove=>false};
  let a=&crate::vvc_parser30::PREFIX[..51];
  let n=a.len()+PH.len()+SL.len()+slice.len()+if emit{AUD.len()}else{0};if n>CAP{return Err(limit())}
  let pool=BufferPool::new(&self.budget,n,1)?;let mut w=pool.acquire(n)?;let mut pos=0;
  for part in [if emit{AUD}else{&[]},a,PH,SL,slice]{let end=pos+part.len();w.as_mut_slice()[pos..end].copy_from_slice(part);pos=end;}
  let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
  Packet::new(self.stream,self.epoch,w.freeze(),PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}self.epoch=e;self.closed=false;Ok(())}
}
pub fn fixture(mode:Mode,input:&[u8])->Result<Vec<u8>>{
 let budget=MemoryBudget::new(CAP*2);let s=StreamId(0);let e=Epoch(0);let tb=TimeBase::new(1,25)?;let pts=Some(Timestamp::new(5,tb));
 let mut f=crate::bsf::BsfCatalog::new()?.open_vvc_aud("vvc_metadata",mode,budget.clone(),s,e)?;
 let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,input)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(1,tb)),position:Some(3),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 let q=f.transform(&p)?;if q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.flags()!=p.flags()||q.position()!=p.position(){return Err(bad())}
 f.finish()?;Ok(q.payload().as_slice().to_vec())
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn state_and_exact_wire(){
 let mut p=crate::vvc_parser30::PREFIX.to_vec();p.extend_from_slice(&[0x20,3,0xb0,0xe0,0x3c,0xfc]);
 let a=fixture(Mode::Insert,&p).unwrap();assert!(a.starts_with(AUD));assert_eq!(a.len(),p.len()+5);assert_eq!(fixture(Mode::Insert,&a).unwrap(),a);let b=fixture(Mode::Remove,&a).unwrap();assert_eq!(b.len(),p.len()-2);assert_eq!(fixture(Mode::Pass,&p).unwrap(),b);
 assert!(fixture(Mode::Insert,&p[..p.len()-5]).is_err());assert!(fixture(Mode::Remove,&[AUD,AUD,&p].concat()).is_err());
 let mut f=Filter::new(Mode::Pass,MemoryBudget::new(0),StreamId(0),Epoch(0));assert!(f.finish().is_ok());assert!(f.finish().is_err());assert!(f.reset(Epoch(1)).is_ok());
 }
}
