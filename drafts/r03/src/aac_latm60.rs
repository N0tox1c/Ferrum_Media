//! Aligned LOAS AudioSyncStream / LATM version-zero, one AAC-LC layer,
//! one raw data block per frame, standard frequency index and mono/stereo.
//! Fixed config per epoch; validates mux length, payload length and zero
//! pad bits. No AAC raw-data entropy, decoder, resync, or gapless timing.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::PacketHeader;
const CAP:usize=8194;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported AAC LATM AudioMuxElement")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AAC LOAS parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale AAC LOAS parser")}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Config{pub sample_rate:u32,pub channels:u8}
struct Bits<'a>{b:&'a[u8],i:usize}
impl Bits<'_>{
 fn get(&mut self,n:usize)->Result<u32>{
  if self.i+n>self.b.len()*8{return Err(bad())}
  let mut v=0u32;for _ in 0..n{v=v*2+u32::from((self.b[self.i/8]>>(7-self.i%8))&1);self.i+=1;}Ok(v)
 }
}
fn inspect(b:&[u8],prev:Option<Config>)->Result<(Config,usize)>{
 let mut r=Bits{b,i:0};
 let cfg=if r.get(1)?==0{
  if r.get(1)?!=0||r.get(1)?!=1||r.get(6)?!=0||r.get(4)?!=0||r.get(3)?!=0||r.get(5)?!=2{return Err(bad())}
  let sample_rate=[96000,88200,64000,48000,44100,32000,24000,22050,16000,12000,11025,8000,7350].get(r.get(4)? as usize).copied().ok_or_else(bad)?;
  let channels=r.get(4)? as u8;
  if !matches!(channels,1|2)||r.get(3)?!=0||r.get(3)?!=0||r.get(8)?!=255||r.get(1)?!=0||r.get(1)?!=0{return Err(bad())}
  let c=Config{sample_rate,channels};if prev.is_some_and(|p|p!=c){return Err(bad())}c
 }else{prev.ok_or_else(bad)?};
 let mut len=0usize;
 loop{let v=r.get(8)? as usize;len=len.checked_add(v).ok_or_else(cap)?;if v!=255{break}}
 if len==0||r.i+len*8>b.len()*8{return Err(bad())}
 r.i+=len*8;let rem=b.len()*8-r.i;
 if rem>=8||r.get(rem)?!=0{return Err(bad())}
 Ok((cfg,len))
}
#[derive(Debug)]
pub struct AccessUnit{pub packet:Packet,pub config:Config,pub raw_data_bytes:usize}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,config:Option<Config>,offset:u64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:Vec::new(),config:None,offset:0}}
 fn inner(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{
  if b.len()>65536{return Err(cap())}
  self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);
  let mut out=Vec::new();
  while self.buf.len()>=3{
   if self.buf[0]!=0x56||self.buf[1]&0xe0!=0xe0{return Err(bad())}
   let n=(usize::from(self.buf[1]&31)<<8)+usize::from(self.buf[2])+3;
   if !(5..=CAP).contains(&n){return Err(bad())}if self.buf.len()<n{break}
   let (cfg,len)=inspect(&self.buf[3..n],self.config)?;
   let next=self.offset.checked_add(n as u64).ok_or_else(cap)?;
   let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..n])?,PacketHeader{position:Some(self.offset),..Default::default()},Default::default())?;
   out.push(AccessUnit{packet:q,config:cfg,raw_data_bytes:len});self.config=Some(cfg);self.offset=next;self.buf.drain(..n);
  }
  if self.buf.len()>CAP{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.offset==0||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_latm("aac_latm",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;
 let mut pos=0;let mut out=Vec::new();
 for b in input.chunks(chunk){for a in p.feed(b)?{
  let q=a.packet;if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some(){return Err(bad())}
  let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(9+d.len()).map_err(|_|cap())?;
  out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&a.config.sample_rate.to_le_bytes());out.push(a.config.channels);out.extend_from_slice(d)
 }}
 p.finish()?;Ok(out)
}
#[test]fn state_and_truncation(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(128));assert!(p.feed(&[0x56,0xe0,5]).unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(b"bad data").is_err());assert!(p.reset(Epoch(1)).is_err());assert!(inspect(&[0x80],None).is_err())}
