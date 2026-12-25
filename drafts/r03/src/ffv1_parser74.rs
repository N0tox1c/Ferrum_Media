//! Packet-aligned configured FFV1 v3 picture framing: caller supplies
//! slice count and EC=0/1 from negotiated configuration. Validate backward
//! 24-bit slice sizes, error_status and CRC-32 (EC=1), and classify first
//! range-coded key flag. No entropy decode, slice geometry or external
//! configuration record parser. Packet clocks and metadata are retained.
use fm_core::{Epoch,ErrorKind,MediaError,Packet,Result,StreamId,MemoryBudget,SharedBytes};
use fm_core::cancellation::CancellationToken;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid FFV1 v3 frame/slice envelope")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"stale FFV1 parser")}
fn crc(b:&[u8])->u32{
 let mut r=0u32;for &v in b{r^=u32::from(v)<<24;for _ in 0..8{r=(r<<1)^if r&0x80000000!=0{0x04c11db7}else{0}}}r
}
#[derive(Clone,Copy,Debug)]pub struct Config{pub slices:u8,pub ec:bool}
pub struct Parser{stream:StreamId,epoch:Epoch,cfg:Config}
#[derive(Debug)]pub struct AccessUnit{pub packet:Packet,pub key:bool,pub slice_sizes:Vec<u32>}
impl Parser{
 pub fn new(cfg:Config,stream:StreamId,epoch:Epoch)->Result<Self>{if !(1..=64).contains(&cfg.slices){return Err(bad())}Ok(Self{stream,epoch,cfg})}
 pub fn parse(&self,p:&Packet,t:&CancellationToken)->Result<AccessUnit>{
 t.check()?;if p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
 if p.flags().corrupt||p.flags().discard{return Err(bad())}let b=p.payload().as_slice();if b.len()>4<<20{return Err(bad())}
 let foot=if self.cfg.ec{8}else{3};let mut at=b.len();let mut sizes=Vec::new();sizes.try_reserve_exact(self.cfg.slices as usize).map_err(|_|bad())?;
 for _ in 0..self.cfg.slices{
 t.check()?;if at<foot+2{return Err(bad())}let f=at-foot;let n=u32::from_be_bytes([0,b[f],b[f+1],b[f+2]]);let start=f.checked_sub(n as usize).ok_or_else(bad)?;
 if n<2{return Err(bad())}
 if self.cfg.ec&&(b[f+3]!=0||crc(&b[start..at])!=0){return Err(bad())}
 sizes.push(n);at=start;
 }if at!=0{return Err(bad())}sizes.reverse();
 // First range-coder decision with initial range 0xff00 and probability
 // state 128 partitions the initial 16-bit value at exactly 0x7f80.
 let low=u16::from_be_bytes([b[0],b[1]]);if low>=0xff00{return Err(bad())}
 Ok(AccessUnit{packet:p.clone(),key:low>=0x7f80,slice_sizes:sizes})
 }
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}self.epoch=e;Ok(())}
}
pub fn fixture(cfg:Config,mut input:&[u8])->Result<Vec<u8>>{
 if input.is_empty()||input.len()>16<<20{return Err(bad())}let budget=MemoryBudget::new(4<<20);let s=StreamId(0);let e=Epoch(0);
 let p=crate::parser::ParserCatalog::new()?.open_ffv1_74("ffv1",cfg,s,e)?;let t=fm_core::cancellation::CancellationSource::new(None).token();
 let mut out=Vec::new();
 while !input.is_empty(){let h=input.get(..4).ok_or_else(bad)?;let n=u32::from_le_bytes(h.try_into().unwrap())as usize;input=&input[4..];let b=input.get(..n).ok_or_else(bad)?;input=&input[n..];let q=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,Default::default(),Default::default())?;
 let a=p.parse(&q,&t)?;if a.packet.payload().as_slice().as_ptr()!=q.payload().as_slice().as_ptr(){return Err(bad())}
 out.try_reserve(6+4*a.slice_sizes.len()+n).map_err(|_|bad())?;out.extend_from_slice(h);out.push(u8::from(a.key));out.push(a.slice_sizes.len()as u8);for k in a.slice_sizes{out.extend_from_slice(&k.to_le_bytes())}out.extend_from_slice(b);
 }Ok(out)
}
#[test]fn key_prefix_footer_shared_and_reset(){
 let budget=MemoryBudget::new(16);let s=StreamId(7);let e=Epoch(2);let t=fm_core::cancellation::CancellationSource::new(None).token();
 let mut p=Parser::new(Config{slices:1,ec:false},s,e).unwrap();
 let q=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,&[0x7f,0x80,0,0,2]).unwrap(),Default::default(),Default::default()).unwrap();let a=p.parse(&q,&t).unwrap();assert!(a.key);assert_eq!(a.slice_sizes,[2]);assert_eq!(a.packet.payload().as_slice().as_ptr(),q.payload().as_slice().as_ptr());
 assert!(p.reset(e).is_err());p.reset(Epoch(3)).unwrap();assert!(p.parse(&q,&t).is_err())
}
