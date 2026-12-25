//! G.723.1 mono 8kHz elementary octet frames: 6.3/5.3 kb/s, SID,
//! canonical no-transmission byte. A complete frame is always 240 samples;
//! framing and timestamp checks only (not compressed speech integrity).
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or truncated G.723.1 frame")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"G.723.1 parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale G.723.1 parser")}
fn size(first:u8)->Result<usize>{match first&3{0=>Ok(24),1=>Ok(20),2=>Ok(4),3 if first==3=>Ok(1),_=>Err(bad())}}
#[derive(Debug)]pub struct AccessUnit{pub packet:Packet,pub frame_type:u8}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,anchor:Option<i64>,closed:bool,buf:[u8;24],len:usize,offset:u64,samples:i64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,anchor:Option<i64>,budget:MemoryBudget)->Self{Self{budget,stream,epoch,anchor,closed:false,buf:[0;24],len:0,offset:0,samples:0}}
 fn inner(&mut self,mut b:&[u8])->Result<Vec<AccessUnit>>{
 if b.len()>65536{return Err(cap())}let mut out=Vec::new();
 while !b.is_empty(){let n=size(if self.len==0{b[0]}else{self.buf[0]})?;
 let take=b.len().min(n-self.len);self.buf[self.len..self.len+take].copy_from_slice(&b[..take]);self.len+=take;b=&b[take..];
 if self.len==n{
 let next=self.offset.checked_add(n as u64).ok_or_else(cap)?;
 let end=self.samples.checked_add(240).ok_or_else(cap)?;let clock=TimeBase::new(1,8000)?;
 let pts=if let Some(origin)=self.anchor{origin.checked_add(end).ok_or_else(cap)?;Some(Timestamp::new(origin.checked_add(self.samples).ok_or_else(cap)?,clock))}else{None};
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..n])?,PacketHeader{position:Some(self.offset),pts,dts:pts,duration:Some(Timestamp::new(240,clock)),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 out.try_reserve(1).map_err(|_|cap())?;out.push(AccessUnit{packet:q,frame_type:self.buf[0]&3});
 self.offset=next;self.samples=end;self.len=0;
 }}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.offset==0||self.len!=0{return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch,anchor:Option<i64>)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,anchor,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_g723("g723_1",StreamId(0),Epoch(0),Some(0),MemoryBudget::new(16<<20))?;
 let mut pos=0;let mut ticks=0i64;let mut out=Vec::new();let clock=TimeBase::new(1,8000)?;
 for b in input.chunks(chunk){for a in p.feed(b)?{
 let q=a.packet;let pts=Timestamp::new(ticks,clock);let duration=Timestamp::new(240,clock);
 if q.position()!=Some(pos)||q.pts()!=Some(pts)||q.dts()!=Some(pts)||q.duration()!=Some(duration)||!q.flags().key{return Err(bad())}
 let d=q.payload().as_slice();pos+=d.len()as u64;ticks+=240;out.try_reserve(21+d.len()).map_err(|_|cap())?;
 out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&ticks.checked_sub(240).unwrap().to_le_bytes());out.extend_from_slice(&240i64.to_le_bytes());out.push(a.frame_type);out.extend_from_slice(d)
 }}p.finish()?;Ok(out)
}
#[test]fn state_clock_and_budget(){
 let mut p=Parser::new(StreamId(7),Epoch(2),Some(-240),MemoryBudget::new(24));
 let b=[0u8;24];assert!(p.feed(&b[..12]).unwrap().is_empty());let first=p.feed(&b[12..]).unwrap().pop().unwrap();assert_eq!(first.packet.position(),Some(0));assert_eq!(first.packet.pts().unwrap().ticks(),-240);assert_eq!(first.packet.epoch(),Epoch(2));assert!(p.feed(&[3]).is_err());drop(first);
 p.reset(Epoch(3),None).unwrap();let q=p.feed(&[3]).unwrap().pop().unwrap();assert_eq!(q.packet.pts(),None);assert_eq!(q.packet.duration().unwrap().ticks(),240);assert_eq!(q.packet.position(),Some(0));assert!(p.finish().is_ok());assert!(p.feed(&[]).is_err());assert!(p.reset(Epoch(3),None).is_err());p.reset(Epoch(4),Some(i64::MAX)).unwrap();assert!(p.feed(&[3]).is_err());
}
#[test]fn strict_tail(){let mut p=Parser::new(StreamId(0),Epoch(0),None,MemoryBudget::new(24));assert!(p.feed(&[1,0]).unwrap().is_empty());assert!(p.finish().is_err());p.reset(Epoch(1),None).unwrap();assert!(p.feed(&[255]).is_err())}
