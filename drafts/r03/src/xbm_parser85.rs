//! Streaming canonical X11 byte-oriented XBM literal framing. Each image
//! begins #define and ends exactly };LF. No C evaluation, comments, X10
//! short-word syntax, separator padding, or pixel reconstruction.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=16<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid canonical XBM boundary or literal")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"XBM parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale XBM parser")}
pub struct AccessUnit{pub packet:Packet,pub width:u32,pub height:u32}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,pos:u64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:Vec::new(),pos:0}}
 fn inner(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{
  if b.len()>65536{return Err(cap())}let mut out=Vec::new();
  for &v in b{
   let n=self.buf.len();if n>=CAP{return Err(cap())}
   if n<7&&v!=b"#define"[n]{return Err(bad())}
   if !(v.is_ascii_graphic()||matches!(v,b' '|b'\t'|b'\r'|b'\n')){return Err(bad())}
   self.buf.try_reserve(1).map_err(|_|cap())?;self.buf.push(v);
   if self.buf.ends_with(b"};\n"){
    let(w,h)=crate::xbm15::inspect_literal85(&self.buf)?;
    let next=self.pos.checked_add(self.buf.len()as u64).ok_or_else(cap)?;
    let p=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf)?,PacketHeader{
     position:Some(self.pos),flags:PacketFlags{key:true,..Default::default()},..Default::default()
    },Default::default())?;
    out.try_reserve(1).map_err(|_|cap())?;out.push(AccessUnit{packet:p,width:w,height:h});self.pos=next;self.buf.clear();
   }
  }Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.pos==0||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>32<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_xbm85("xbm",StreamId(0),Epoch(0),MemoryBudget::new(CAP))?;
 let mut out=Vec::new();let mut pos=0u64;for b in input.chunks(chunk){for u in p.feed(b)?{
  let q=u.packet;let d=q.payload().as_slice();if q.position()!=Some(pos)||q.pts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}
  out.try_reserve(12+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&u.width.to_le_bytes());out.extend_from_slice(&u.height.to_le_bytes());out.extend_from_slice(d);
  pos+=d.len()as u64;
 }}p.finish()?;Ok(out)
}
#[test]
fn split_literal_and_epoch(){
 let b=b"#define a_width 9\n#define a_height 1\nstatic unsigned char a_bits[] = {0xFF,0x01};\n";
 let mut p=Parser::new(StreamId(3),Epoch(0),MemoryBudget::new(b.len()));
 assert!(p.feed(&b[..b.len()-1]).unwrap().is_empty());let q=p.feed(&b[b.len()-1..]).unwrap().pop().unwrap();assert_eq!((q.width,q.height,q.packet.position()),(9,1,Some(0)));
 assert!(p.feed(b).is_err());drop(q);p.reset(Epoch(1)).unwrap();let q=p.feed(b).unwrap().pop().unwrap();assert_eq!(q.packet.payload().as_slice(),b);drop(q);assert!(p.finish().is_ok());assert!(p.reset(Epoch(1)).is_err());
}
