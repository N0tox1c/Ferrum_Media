//! G.729 mono 8kHz 10ms storage frames, explicit 6400/8000 bit-rate.
//! Fixed 8/10-byte frame groups only, no RTP, SID/DTX or speech decoding.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or truncated G.729 frame")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"G.729 parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale G.729 parser")}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,anchor:Option<i64>,closed:bool,buf:[u8;10],len:usize,size:usize,offset:u64,samples:i64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,rate:u32,anchor:Option<i64>,budget:MemoryBudget)->Result<Self>{let size=match rate{6400=>8,8000=>10,_=>return Err(bad())};Ok(Self{budget,stream,epoch,anchor,closed:false,buf:[0;10],len:0,size,offset:0,samples:0})}
 fn inner(&mut self,mut b:&[u8])->Result<Vec<Packet>>{
 if b.len()>65536{return Err(cap())}let mut out=Vec::new();
 while !b.is_empty(){let take=b.len().min(self.size-self.len);self.buf[self.len..self.len+take].copy_from_slice(&b[..take]);self.len+=take;b=&b[take..];
 if self.len==self.size{
 let next=self.offset.checked_add(self.size as u64).ok_or_else(cap)?;let end=self.samples.checked_add(80).ok_or_else(cap)?;let clock=TimeBase::new(1,8000)?;
 let pts=if let Some(origin)=self.anchor{origin.checked_add(end).ok_or_else(cap)?;Some(Timestamp::new(origin.checked_add(self.samples).ok_or_else(cap)?,clock))}else{None};
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..self.size])?,PacketHeader{position:Some(self.offset),pts,dts:pts,duration:Some(Timestamp::new(80,clock)),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 out.try_reserve(1).map_err(|_|cap())?;out.push(q);self.offset=next;self.samples=end;self.len=0;
 }}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.offset==0||self.len!=0{return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch,anchor:Option<i64>)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,(self.size*800)as u32,anchor,self.budget.clone())?;Ok(())}
}
pub fn fixture(rate:u32,chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_g729("g729",StreamId(0),Epoch(0),rate,Some(0),MemoryBudget::new(16<<20))?;
 let mut pos=0;let mut ticks=0;let mut out=Vec::new();let clock=TimeBase::new(1,8000)?;
 for b in input.chunks(chunk){for q in p.feed(b)?{let pts=Timestamp::new(ticks,clock);let duration=Timestamp::new(80,clock);
 if q.position()!=Some(pos)||q.pts()!=Some(pts)||q.dts()!=Some(pts)||q.duration()!=Some(duration)||!q.flags().key{return Err(bad())}
 let d=q.payload().as_slice();pos+=d.len()as u64;ticks+=80;out.try_reserve(20+d.len()).map_err(|_|cap())?;
 out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&pts.ticks().to_le_bytes());out.extend_from_slice(&80i64.to_le_bytes());out.extend_from_slice(d)
 }}p.finish()?;Ok(out)
}
#[test]fn offset_clock_quota_and_reset(){
 let mut p=Parser::new(StreamId(7),Epoch(2),6400,Some(-80),MemoryBudget::new(8)).unwrap();assert!(p.feed(&[0;7]).unwrap().is_empty());let q=p.feed(&[0]).unwrap().pop().unwrap();assert_eq!(q.position(),Some(0));assert_eq!(q.pts().unwrap().ticks(),-80);assert_eq!(q.epoch(),Epoch(2));assert!(p.feed(&[0;8]).is_err());drop(q);
 p.reset(Epoch(3),None).unwrap();let q=p.feed(&[0;8]).unwrap().pop().unwrap();assert!(q.pts().is_none());assert_eq!(q.duration().unwrap().ticks(),80);drop(q);let q=p.feed(&[0;8]).unwrap().pop().unwrap();assert_eq!(q.position(),Some(8));assert!(p.finish().is_ok());assert!(p.reset(Epoch(3),None).is_err());p.reset(Epoch(4),Some(i64::MAX)).unwrap();assert!(p.feed(&[0;8]).is_err())
}
