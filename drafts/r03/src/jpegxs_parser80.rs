//! JPEG XS segment-envelope framing: SOC, fixed 26-byte PIH (finite Lcod),
//! CDT, WGT, optional COM, sequential SLH and final EOC. Slice payload is
//! opaque and restricted to no marker-prefix bytes (0xff). No entropy,
//! precinct parsing, full profile/geometry validation or codec decoding.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=32<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported JPEG XS segment framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"JPEG XS parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale JPEG XS parser")}
fn word(b:&[u8])->u16{u16::from_be_bytes(b.try_into().unwrap())}
fn segment<'a>(b:&'a[u8],at:&mut usize,t:u8)->Result<&'a[u8]>{
 let h=b.get(*at..*at+4).ok_or_else(bad)?;if h[..2]!=[0xff,t]{return Err(bad())}let n=usize::from(word(&h[2..4]));if n<2{return Err(bad())}
 let end=at.checked_add(2+n).ok_or_else(cap)?;let v=b.get(*at+4..end).ok_or_else(bad)?;*at=end;Ok(v)
}
#[derive(Clone,Copy,Debug)]pub struct Header{pub width:u16,pub height:u16,pub components:u8,pub slices:u16}
fn extent(b:&[u8])->Result<usize>{if b.len()<10||b[..6]!=[0xff,0x10,0xff,0x12,0,26]{return Err(bad())}
 let n=u32::from_be_bytes(b[6..10].try_into().unwrap())as usize;if !(45..=CAP).contains(&n){return Err(bad())}Ok(n)}
fn inspect(b:&[u8])->Result<Header>{
 if extent(b)?!=b.len(){return Err(bad())}let mut at=2;let pi=segment(b,&mut at,0x12)?;
 let w=word(&pi[8..10]);let h=word(&pi[10..12]);let components=pi[16];
 if !(1..=8192).contains(&w)||!(1..=8192).contains(&h)||!(1..=4).contains(&components){return Err(bad())}
 let c=segment(b,&mut at,0x13)?;if c.len()!=usize::from(components)*2{return Err(bad())}
 let wg=segment(b,&mut at,0x14)?;if wg.is_empty()||wg.len()%2!=0{return Err(bad())}
 while b.get(at..at+2)==Some(&[0xff,0x15]){segment(b,&mut at,0x15)?;}
 let mut slices=0u16;
 loop{
 let sl=segment(b,&mut at,0x20)?;if sl.len()!=2||word(sl)!=slices{return Err(bad())}
 slices=slices.checked_add(1).ok_or_else(cap)?;
 let next=b[at..].iter().position(|&x|x==0xff).ok_or_else(bad)?+at;
 if next==at{return Err(bad())}at=next;
 match b.get(at..at+2){
 Some([0xff,0x20])=>{},
 Some([0xff,0x11]) if at+2==b.len()=>break,
 _=>return Err(bad())
 }
 }Ok(Header{width:w,height:h,components,slices})
}
#[derive(Debug)]pub struct AccessUnit{pub packet:Packet,pub header:Header}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,pending:Option<usize>,offset:u64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:Vec::new(),pending:None,offset:0}}
 fn inner(&mut self,mut b:&[u8])->Result<Vec<AccessUnit>>{
 if b.len()>65536{return Err(cap())}let mut out=Vec::new();
 while !b.is_empty(){let target=self.pending.unwrap_or(10);let take=b.len().min(target-self.buf.len());
 self.buf.try_reserve_exact(take).map_err(|_|cap())?;self.buf.extend_from_slice(&b[..take]);b=&b[take..];
 if self.pending.is_none()&&self.buf.len()==10{let n=extent(&self.buf)?;if n>self.budget.limit(){return Err(cap())}self.buf.try_reserve_exact(n-self.buf.len()).map_err(|_|cap())?;self.pending=Some(n);}
 if let Some(n)=self.pending{if self.buf.len()==n{let h=inspect(&self.buf)?;let next=self.offset.checked_add(n as u64).ok_or_else(cap)?;
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf)?,PacketHeader{position:Some(self.offset),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 out.try_reserve(1).map_err(|_|cap())?;out.push(AccessUnit{packet:q,header:h});self.offset=next;self.buf.clear();self.pending=None;}}
 }Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.offset==0||self.pending.is_some()||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>32<<20{return Err(cap())}let mut p=crate::parser::ParserCatalog::new()?.open_jpegxs80("jpegxs",StreamId(0),Epoch(0),MemoryBudget::new(CAP))?;let mut pos=0;let mut out=Vec::new();
 for b in input.chunks(chunk){for a in p.feed(b)?{let q=a.packet;if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}
 let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(11+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&a.header.width.to_le_bytes());out.extend_from_slice(&a.header.height.to_le_bytes());out.push(a.header.components);out.extend_from_slice(&a.header.slices.to_le_bytes());out.extend_from_slice(d);
 }}p.finish()?;Ok(out)
}
#[test]fn state_and_partial(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(64));assert!(p.feed(&[0xff,0x10]).unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[0;10]).is_err());assert!(p.reset(Epoch(1)).is_err())}
