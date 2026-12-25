//! Named single-stream XMA2 2048-byte packet envelope. Six-bit packet frame
//! count supplies 512 samples/frame. This admits only no-continuation,
//! zero metadata and zero skipped-packet header fields; caller supplies the
//! stream rate/channels. Opaque frame entropy is not inspected or decoded.
//! Header/duration interpretation independently qualified using authored
//! XMA2 WAVEFORMATEX and FFmpeg 9.1 packet observations.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
const SIZE:usize=2048;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported XMA2 packet envelope")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"XMA2 packet parser quota")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"XMA2 parser terminal state")}
pub struct Parser{
 budget:MemoryBudget,stream:StreamId,epoch:Epoch,clock:TimeBase,channels:u16,closed:bool,
 buf:[u8;SIZE],n:usize,index:i64,pos:u64,
}
impl Parser{
 pub fn new(rate:u32,channels:u16,stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Result<Self>{
  if !matches!(rate,32000|44100|48000)||!matches!(channels,1|2){return Err(bad())}
  if budget.limit()<SIZE{return Err(cap())}
  Ok(Self{budget,stream,epoch,clock:TimeBase::new(1,rate)?,channels,closed:false,buf:[0;SIZE],n:0,index:0,pos:0})
 }
 fn inner(&mut self,mut b:&[u8])->Result<Vec<Packet>>{
  if b.len()>65536{return Err(cap())}let mut out=Vec::new();
  while !b.is_empty(){
   let n=(SIZE-self.n).min(b.len());self.buf[self.n..self.n+n].copy_from_slice(&b[..n]);self.n+=n;b=&b[n..];
   if self.n!=SIZE{continue}
   let frames=self.buf[0]>>2;
   if frames==0||self.buf[0]&3!=0||self.buf[1]!=0||self.buf[2]!=0||self.buf[3]!=0{return Err(bad())}
   let duration=i64::from(frames)*512;let next=self.index.checked_add(duration).ok_or_else(cap)?;
   let pos=self.pos.checked_add(SIZE as u64).ok_or_else(cap)?;let t=Some(Timestamp::new(self.index,self.clock));
   out.try_reserve(1).map_err(|_|cap())?;
   out.push(Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf)?,PacketHeader{
    pts:t,dts:t,duration:Some(Timestamp::new(duration,self.clock)),position:Some(self.pos),flags:PacketFlags{key:true,..Default::default()}
   },Default::default())?);self.n=0;self.index=next;self.pos=pos;
  }Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.n!=0||self.index==0{return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.clock.den(),self.channels,self.stream,e,self.budget.clone())?;Ok(())}
}
/// LE records: packet extent u32, sample PTS i64, duration i64, position u64,
/// then exact packet bytes, with timing in the caller's sample clock.
pub fn fixture(rate:u32,ch:u16,chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_xma86("xma",rate,ch,StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;
 let mut out=Vec::new();
 for b in input.chunks(chunk){for q in p.feed(b)?{
  let d=q.payload().as_slice();out.try_reserve(28+d.len()).map_err(|_|cap())?;
  let t=q.pts().ok_or_else(bad)?;let dur=q.duration().ok_or_else(bad)?;
  if t.base()!=p.clock||dur.base()!=p.clock||q.dts()!=Some(t)||!q.flags().key{return Err(bad())}
  out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&t.ticks().to_le_bytes());out.extend_from_slice(&dur.ticks().to_le_bytes());out.extend_from_slice(&q.position().ok_or_else(bad)?.to_le_bytes());out.extend_from_slice(d);
 }}p.finish()?;Ok(out)
}
#[test]
fn extent_duration_and_epoch(){
 let mut p=Parser::new(48000,2,StreamId(0),Epoch(0),MemoryBudget::new(SIZE)).unwrap();
 let mut b=[0u8;SIZE];b[0]=3<<2;
 assert!(p.feed(&b[..SIZE-1]).unwrap().is_empty());let q=p.feed(&b[SIZE-1..]).unwrap().pop().unwrap();assert_eq!(q.duration().unwrap().ticks(),1536);assert_eq!(q.position(),Some(0));assert_eq!(q.payload().as_slice(),&b);
 assert!(p.feed(&b).is_err());drop(q);p.reset(Epoch(1)).unwrap();b[3]=1;assert!(p.feed(&b).is_err());p.reset(Epoch(2)).unwrap();b[3]=0;assert!(p.feed(&b[..2]).unwrap().is_empty());assert!(p.finish().is_err());
}
