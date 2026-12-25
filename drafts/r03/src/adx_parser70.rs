//! Canonical stereo CRI ADX type-3 version-3 non-looped file framing:
//! 36-byte header with fixed 18-byte/4-bit channels, 500 Hz high-pass,
//! whole interleaved channel block groups (32 samples), and one exact
//! 18-byte end marker. No mono, encrypted or looped variant, no decoding.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported ADX v3 stereo framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"ADX parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale ADX parser")}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub struct Format{pub rate:u32,pub samples:u32}
fn header(b:&[u8;36])->Result<Format>{
 if b[..8]!=[0x80,0,0,0x20,3,18,4,2]||b[16..20]!=[1,244,3,0]||b[20..30]!=[0;10]||&b[30..]!=b"(c)CRI"{return Err(bad())}
 let rate=u32::from_be_bytes(b[8..12].try_into().unwrap());let samples=u32::from_be_bytes(b[12..16].try_into().unwrap());
 if !matches!(rate,8000|16000|22050|32000|44100|48000)||samples==0||samples%32!=0{return Err(bad())}
 Ok(Format{rate,samples})
}
#[derive(Clone,Copy,PartialEq)]enum Phase{Header,Payload,Footer,Ended}
#[derive(Debug)]pub struct AccessUnit{pub packet:Packet,pub format:Format}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,anchor:Option<i64>,closed:bool,format:Option<Format>,phase:Phase,buf:[u8;36],len:usize,offset:u64,samples:u32}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,anchor:Option<i64>,budget:MemoryBudget)->Self{Self{budget,stream,epoch,anchor,closed:false,format:None,phase:Phase::Header,buf:[0;36],len:0,offset:0,samples:0}}
 pub fn format(&self)->Option<Format>{self.format}
 fn inner(&mut self,mut b:&[u8])->Result<Vec<AccessUnit>>{
 if b.len()>65536{return Err(cap())}let mut out=Vec::new();
 while !b.is_empty(){let target=match self.phase{Phase::Header|Phase::Payload=>36,Phase::Footer=>18,Phase::Ended=>return Err(bad())};
 let take=b.len().min(target-self.len);self.buf[self.len..self.len+take].copy_from_slice(&b[..take]);self.len+=take;b=&b[take..];
 if self.len<target{continue}
 match self.phase{
 Phase::Header=>{self.format=Some(header(&self.buf)?);self.phase=Phase::Payload;self.offset=36;},
 Phase::Payload=>{
 let f=self.format.ok_or_else(state)?;if self.buf[0]&0x80!=0||self.buf[18]&0x80!=0{return Err(bad())}
 let end=self.samples.checked_add(32).ok_or_else(cap)?;if end>f.samples{return Err(bad())}
 let clock=TimeBase::new(1,f.rate)?;
 let pts=if let Some(origin)=self.anchor{origin.checked_add(i64::from(end)).ok_or_else(cap)?;Some(Timestamp::new(origin.checked_add(i64::from(self.samples)).ok_or_else(cap)?,clock))}else{None};
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf)?,PacketHeader{position:Some(self.offset),pts,dts:pts,duration:Some(Timestamp::new(32,clock)),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 out.try_reserve(1).map_err(|_|cap())?;out.push(AccessUnit{packet:q,format:f});
 self.offset=self.offset.checked_add(36).ok_or_else(cap)?;self.samples=end;
 if end==f.samples{self.phase=Phase::Footer}
 },
 Phase::Footer=>{if self.buf[..4]!=[0x80,1,0,14]||self.buf[4..18]!=[0;14]{return Err(bad())}self.phase=Phase::Ended;},
 Phase::Ended=>return Err(state())
 }self.len=0;
 }Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.phase!=Phase::Ended||self.len!=0{return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch,anchor:Option<i64>)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,anchor,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_adx("adx",StreamId(0),Epoch(0),Some(0),MemoryBudget::new(16<<20))?;
 let mut pos=36;let mut ticks=0i64;let mut out=Vec::new();
 for b in input.chunks(chunk){for a in p.feed(b)?{
 let q=a.packet;let clock=TimeBase::new(1,a.format.rate)?;let pts=Timestamp::new(ticks,clock);let duration=Timestamp::new(32,clock);
 if q.position()!=Some(pos)||q.pts()!=Some(pts)||q.dts()!=Some(pts)||q.duration()!=Some(duration)||!q.flags().key{return Err(bad())}
 let d=q.payload().as_slice();pos+=d.len()as u64;ticks+=32;out.try_reserve(64).map_err(|_|cap())?;
 out.extend_from_slice(&a.format.rate.to_le_bytes());out.extend_from_slice(&a.format.samples.to_le_bytes());out.extend_from_slice(&pts.ticks().to_le_bytes());out.extend_from_slice(&32i64.to_le_bytes());out.extend_from_slice(d)
 }}p.finish()?;Ok(out)
}
#[test]fn state_and_partial(){let mut p=Parser::new(StreamId(0),Epoch(0),None,MemoryBudget::new(36));assert!(p.feed(&[0x80,0]).unwrap().is_empty());assert!(p.finish().is_err());p.reset(Epoch(1),None).unwrap();assert!(p.feed(&[0;36]).is_err());assert!(p.feed(&[]).is_err());assert!(p.reset(Epoch(1),None).is_err())}
#[test]fn offset_count_clock_footer_and_quota(){
 let mut h=[0u8;36];h[..8].copy_from_slice(&[0x80,0,0,0x20,3,18,4,2]);h[8..12].copy_from_slice(&8000u32.to_be_bytes());h[12..16].copy_from_slice(&64u32.to_be_bytes());h[16..20].copy_from_slice(&[1,244,3,0]);h[30..].copy_from_slice(b"(c)CRI");
 let b=[0u8;36];let mut foot=[0u8;18];foot[..4].copy_from_slice(&[0x80,1,0,14]);
 let mut p=Parser::new(StreamId(7),Epoch(4),Some(-32),MemoryBudget::new(36));
 assert!(p.feed(&h[..17]).unwrap().is_empty());assert!(p.feed(&h[17..]).unwrap().is_empty());assert_eq!(p.format(),Some(Format{rate:8000,samples:64}));
 let q=p.feed(&b).unwrap().pop().unwrap();assert_eq!(q.packet.position(),Some(36));assert_eq!(q.packet.pts().unwrap().ticks(),-32);assert_eq!(q.packet.epoch(),Epoch(4));
 assert!(p.feed(&b).is_err());drop(q);p.reset(Epoch(5),None).unwrap();p.feed(&h).unwrap();let q=p.feed(&b).unwrap().pop().unwrap();assert_eq!(q.packet.pts(),None);drop(q);
 let q=p.feed(&b).unwrap().pop().unwrap();assert_eq!(q.packet.position(),Some(72));assert_eq!(q.packet.duration().unwrap().ticks(),32);assert!(p.feed(&foot[..8]).unwrap().is_empty());assert!(p.feed(&foot[8..]).unwrap().is_empty());assert!(p.finish().is_ok());assert!(p.feed(&[]).is_err());
}
