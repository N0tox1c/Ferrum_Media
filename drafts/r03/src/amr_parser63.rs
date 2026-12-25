//! AMR-NB and AMR-WB octet-aligned single-channel storage frames without
//! file magic or RTP headers. Speech modes, SID and NO_DATA (Q=1) can
//! change per frame. Validates TOC and unused low padding bits, not speech
//! entropy. 20ms coded duration; optional caller-supplied sample anchor.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::PacketHeader;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported AMR storage frame")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AMR parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale AMR parser")}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Band{Narrow,Wide}
impl Band{
 pub fn rate(self)->u32{if self==Self::Narrow{8000}else{16000}}
 fn samples(self)->i64{i64::from(self.rate()/50)}
 fn payload_bits(self,t:u8)->Result<usize>{if t==15{return Ok(0)}
  let bits:&[usize]=if self==Self::Narrow{&[95,103,118,134,148,159,204,244,39]}else{&[132,177,253,285,317,365,397,461,477,40]};
  bits.get(usize::from(t)).copied().ok_or_else(bad)
 }
}
#[derive(Debug)]
pub struct AccessUnit{pub packet:Packet,pub frame_type:u8,pub band:Band}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,band:Band,anchor:Option<i64>,closed:bool,buf:Vec<u8>,offset:u64,samples:i64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,band:Band,anchor:Option<i64>,budget:MemoryBudget)->Self{Self{budget,stream,epoch,band,anchor,closed:false,buf:Vec::new(),offset:0,samples:0}}
 fn inner(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{
  if b.len()>65536{return Err(cap())}
  self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);
  let mut out=Vec::new();let mut at=0usize;
  while at<self.buf.len(){
   let h=self.buf[at];if h&0x87!=4{return Err(bad())}
   let ft=(h>>3)&15;let bits=self.band.payload_bits(ft)?;let n=1+bits.div_ceil(8);
   let Some(frame)=self.buf.get(at..at+n)else{break};
   if bits%8!=0&&frame[n-1]&((1u8<<(8-bits%8))-1)!=0{return Err(bad())}
   let next=self.offset.checked_add(n as u64).ok_or_else(cap)?;
   let samples=self.samples.checked_add(self.band.samples()).ok_or_else(cap)?;
   let clock=TimeBase::new(1,self.band.rate())?;
   let pts=if let Some(origin)=self.anchor{
    origin.checked_add(samples).ok_or_else(cap)?;
    Some(Timestamp::new(origin.checked_add(self.samples).ok_or_else(cap)?,clock))
   }else{None};
   let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,frame)?,PacketHeader{position:Some(self.offset),pts,dts:pts,duration:Some(Timestamp::new(self.band.samples(),clock)),..Default::default()},Default::default())?;
   out.push(AccessUnit{packet:q,frame_type:ft,band:self.band});
   self.offset=next;self.samples=samples;at+=n;
  }
  self.buf.drain(..at);
  if self.buf.len()>61{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.offset==0||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch,anchor:Option<i64>)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.band,anchor,self.budget.clone());Ok(())}
}
pub fn fixture(band:Band,chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_amr("amr",StreamId(0),Epoch(0),band,Some(0),MemoryBudget::new(16<<20))?;
 let mut pos=0;let mut ticks=0;let mut out=Vec::new();
 for b in input.chunks(chunk){for a in p.feed(b)?{
  let q=a.packet;let clock=TimeBase::new(1,band.rate())?;let pts=Timestamp::new(ticks,clock);let duration=Timestamp::new(band.samples(),clock);
  if q.position()!=Some(pos)||q.pts()!=Some(pts)||q.dts()!=Some(pts)||q.duration()!=Some(duration)||a.band!=band{return Err(bad())}
  let d=q.payload().as_slice();pos+=d.len()as u64;ticks+=band.samples();out.try_reserve(21+d.len()).map_err(|_|cap())?;
  out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&pts.ticks().to_le_bytes());out.extend_from_slice(&duration.ticks().to_le_bytes());out.push(a.frame_type);out.extend_from_slice(d)
 }}
 p.finish()?;Ok(out)
}
#[test]fn state_and_truncation(){let mut p=Parser::new(StreamId(0),Epoch(0),Band::Narrow,None,MemoryBudget::new(128));assert!(p.feed(&[4]).unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1),None).unwrap();let q=p.feed(&[124]).unwrap().pop().unwrap().packet;assert!(q.pts().is_none());assert_eq!(q.duration().unwrap().ticks(),160);assert!(p.reset(Epoch(1),None).is_err())}
