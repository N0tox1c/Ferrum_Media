//! Aligned raw Dolby TrueHD FBA / MLP FBB elementary access-unit framing.
//! FBA syntax: Dolby TrueHD (MLP) high-level bitstream description, 2018,
//! §§2.2, 3.3, 4.1, 4.2, 4.5; FBB profile restricted to the common
//! fixed-header 16-bit mono/stereo/5.1 forms qualified with FFmpeg 9.1.
//! No AC-3 interleave, SMPTE header, resync, optional directory words,
//! major-sync extension, object audio or payload decoding/CRC validation.
use fm_core::cancellation::CancellationToken;
use fm_core::codec::PullOutcome;
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes,StreamId, TimeBase, Timestamp};
use crate::parser::Feed;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
pub const MAX_FRAME_BYTES:usize=8190;
const MAJOR_END:usize=32;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub enum Kind{Mlp,TrueHd}
impl Kind{pub fn name(self)->&'static str{match self{Self::Mlp=>"mlp",Self::TrueHd=>"truehd"}}fn sync(self)->[u8;4]{[0xf8,0x72,0x6f,if self==Self::Mlp{0xbb}else{0xba}]}}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub struct Format{pub rate:u32,pub channels:u16,pub samples:u16,pub substreams:u8,info:u32}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub struct Header{pub kind:Kind,pub format:Format,pub frame_bytes:usize,pub major:bool,pub input_timing:u16}
pub struct AccessUnit{pub header:Header,pub packet:Packet,pub epoch_byte_offset:u64}
// Polynomial remainder without final augmentation: the last two data bytes
// fill the low register bits instead of being shifted through 16 more times.
fn major_crc(x:&[u8])->u16{let mut r=0u16;for &b in &x[..x.len()-2]{r^=u16::from(b)<<8;for _ in 0..8{r=if r&0x8000!=0{(r<<1)^0x002d}else{r<<1}}}r^u16::from_be_bytes(x[x.len()-2..].try_into().unwrap())}
fn rate(code:u8)->Result<(u32,u16)>{let (base,shift)=match code{0..=2=>(48000,code),8..=10=>(44100,code-8),_=>return Err(no("MLP/TrueHD sampling frequency code"))};Ok((base<<shift,40<<shift))}
fn parse_major(kind:Kind,x:&[u8])->Result<Format>{
 if x.len()<MAJOR_END||x[4..8]!=kind.sync()||x[12..14]!=[0xb7,0x52]{return Err(bad("MLP/TrueHD major sync signature"))}
 if kind==Kind::TrueHd&&x[29]&1!=0{return Err(no("TrueHD major sync extension outside profile"))}
 if major_crc(&x[4..30])!=u16::from_be_bytes(x[30..32].try_into().unwrap()){return Err(bad("MLP/TrueHD major sync CRC"))}
 let substreams=x[20]>>4;let info=u32::from_be_bytes(x[8..12].try_into().unwrap());
 let (code,channels)=match kind{
  Kind::TrueHd=>{if substreams==0||substreams>2||x[21]&0x80!=0||info&0x0c00_0000!=0||x[14]&8!=0{return Err(no("TrueHD substream/presentation outside profile"))}
   let map8=info&0x1fff;let map6=(info>>15)&31;
   if map8!=map6{return Err(no("TrueHD differing presentations outside profile"))}
   (x[8]>>4,match map8{1=>2,2=>1,15=>6,_=>return Err(no("TrueHD channel profile"))})},
  Kind::Mlp=>{if substreams!=1||x[8]!=0x0f||x[9]&15!=15||x[10]!=0{return Err(no("MLP FBB format outside common 16-bit single-stream profile"))}
   (x[9]>>4,match x[11]{0=>1,1=>2,12=>6,_=>return Err(no("MLP FBB channel profile"))})}
 };
 let (rate,samples)=rate(code)?;Ok(Format{rate,channels,samples,substreams,info})
}
fn extent(x:&[u8])->Result<usize>{let h=x.get(..2).ok_or_else(||bad("MLP/TrueHD length header"))?;let n=usize::from(u16::from_be_bytes(h.try_into().unwrap())&4095)*2;if !(8..=MAX_FRAME_BYTES).contains(&n){return Err(bad("MLP/TrueHD access unit size"))}Ok(n)}
fn validate(kind:Kind,x:&[u8],prior:Option<Format>)->Result<Header>{
 let n=extent(x)?;if n!=x.len(){return Err(bad("MLP/TrueHD access unit extent"))}
 let major=x[4..7]==[0xf8,0x72,0x6f];
 let (format,start)=if major{let f=parse_major(kind,x)?;if prior.is_some_and(|p|p!=f){return Err(no("MLP/TrueHD configuration change requires reset"))}(f,MAJOR_END)}else{(prior.ok_or_else(||bad("MLP/TrueHD first access unit must have major sync"))?,4)};
 let directory_end=start+usize::from(format.substreams)*2;
 let dir=x.get(start..directory_end).ok_or_else(||bad("MLP/TrueHD truncated directory"))?;
 let mut parity=0u8;for &v in x[..4].iter().chain(dir){parity^=v^(v>>4)}if parity&15!=15{return Err(bad("MLP/TrueHD sync check nibble"))}
 let mut prev=0usize;for entry in dir.chunks_exact(2){let v=u16::from_be_bytes(entry.try_into().unwrap());if v&0x8000!=0{return Err(no("MLP/TrueHD extra directory word"))}if (v&0x4000==0)!=major{return Err(no("MLP/TrueHD unexpected restart flag"))}
  let end=usize::from(v&4095)*2;if end<=prev||directory_end+end>n{return Err(bad("MLP/TrueHD substream pointer"))}prev=end;
 }
 if directory_end+prev!=n{return Err(no("MLP/TrueHD extra data outside substreams"))}
 Ok(Header{kind,format,frame_bytes:n,major,input_timing:u16::from_be_bytes(x[2..4].try_into().unwrap())})
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]enum State{Open,Draining,Eof,Failed}
pub struct Parser{kind:Kind,stream:StreamId,epoch:Epoch,anchor:Option<i64>,budget:MemoryBudget,format:Option<Format>,samples:u64,bytes:u64,staging:[u8;MAX_FRAME_BYTES],len:usize,target:Option<usize>,state:State}
impl Parser{
 pub fn new(kind:Kind,stream:StreamId,epoch:Epoch,anchor:Option<i64>,budget:MemoryBudget)->Self{Self{kind,stream,epoch,anchor,budget,format:None,samples:0,bytes:0,staging:[0;MAX_FRAME_BYTES],len:0,target:None,state:State::Open}}
 fn ready(&self)->bool{self.target==Some(self.len)}
 fn fail<T>(&mut self,e:MediaError)->Result<T>{self.state=State::Failed;Err(e)}
 /// Framing only, stage at most one complete unit. No allocations or partial packet publication.
 /// Major CRC/directory checks are performed before publication in pull.
 pub fn feed(&mut self,input:&[u8],token:&CancellationToken)->Result<Feed>{token.check()?;if self.state!=State::Open{return Err(state("MLP/TrueHD ingress sealed"))}if self.ready(){return Ok(Feed{consumed:0,packet_ready:true})}
  if self.target.is_none(){if input.len()<2-self.len{let end=self.len+input.len();self.staging[self.len..end].copy_from_slice(input);self.len=end;return Ok(Feed{consumed:input.len(),packet_ready:false})}
   let mut h=[0;2];h[..self.len].copy_from_slice(&self.staging[..self.len]);h[self.len..].copy_from_slice(&input[..2-self.len]);let n=match extent(&h){Ok(n)=>n,Err(e)=>return self.fail(e)};if n>self.budget.limit(){return self.fail(MediaError::new(ErrorKind::ResourceLimit,"MLP/TrueHD packet exceeds budget limit"))}self.target=Some(n);
  }
  let n=input.len().min(self.target.unwrap()-self.len);self.staging[self.len..self.len+n].copy_from_slice(&input[..n]);self.len+=n;Ok(Feed{consumed:n,packet_ready:self.ready()})
 }
 pub fn pull(&mut self,token:&CancellationToken)->Result<PullOutcome<AccessUnit>>{token.check()?;match self.state{State::Failed=>return Err(state("MLP/TrueHD epoch failed")),State::Eof=>return Ok(PullOutcome::Eof),State::Draining if self.len==0=>{self.state=State::Eof;return Ok(PullOutcome::Eof)},_=>{}}
  if !self.ready(){return Ok(PullOutcome::NeedInput)}let h=match validate(self.kind,&self.staging[..self.len],self.format){Ok(h)=>h,Err(e)=>return self.fail(e)};
  let Some(next_samples)=self.samples.checked_add(u64::from(h.format.samples))else{return self.fail(MediaError::new(ErrorKind::Overflow,"MLP/TrueHD sample count overflow"))};let Some(next_bytes)=self.bytes.checked_add(h.frame_bytes as u64)else{return self.fail(MediaError::new(ErrorKind::Overflow,"MLP/TrueHD byte count overflow"))};let base=TimeBase::new(1,h.format.rate)?;
  let pts=if let Some(origin)=self.anchor{if i128::from(origin)+i128::from(next_samples)>i128::from(i64::MAX){return self.fail(MediaError::new(ErrorKind::Overflow,"MLP/TrueHD PTS overflow"))}Some(Timestamp::new((i128::from(origin)+i128::from(self.samples))as i64,base))}else{None};
  let payload=SharedBytes::copy_from_slice(&self.budget,&self.staging[..self.len])?;let packet=Packet::new(self.stream,self.epoch,payload,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(i64::from(h.format.samples),base)),flags:PacketFlags{key:h.major,..Default::default()},..Default::default()},Default::default())?;
  let unit=AccessUnit{header:h,packet,epoch_byte_offset:self.bytes};self.samples=next_samples;self.bytes=next_bytes;self.format=Some(h.format);self.len=0;self.target=None;Ok(PullOutcome::Item(unit))
 }
 pub fn finish(&mut self,token:&CancellationToken)->Result<()>{token.check()?;if self.state!=State::Open{return Err(state("MLP/TrueHD ingress already sealed"))}if self.len!=0&&!self.ready(){return self.fail(bad("MLP/TrueHD truncated access unit at EOF"))}self.state=State::Draining;Ok(())}
 pub fn reset(&mut self,epoch:Epoch,anchor:Option<i64>)->Result<usize>{if epoch<=self.epoch{return Err(state("MLP/TrueHD reset requires newer epoch"))}let lost=self.len;self.epoch=epoch;self.anchor=anchor;self.format=None;self.samples=0;self.bytes=0;self.len=0;self.target=None;self.state=State::Open;Ok(lost)}
}
/// Diagnostic records: offset u64, size/rate u32, channels/samples u16,
/// PTS i64, major flag u8, input timing u16, exact packet payload (BE fields).
pub fn fixture(kind:Kind,input:&[u8],chunk:usize)->Result<Vec<u8>>{
 if input.is_empty()||!(1..=65536).contains(&chunk){return Err(bad("MLP/TrueHD fixture extent"))}let token=fm_core::cancellation::CancellationSource::new(None).token();let mut parser=crate::parser::ParserCatalog::new()?.open_mlp(kind.name(),StreamId(0),Epoch(0),Some(0),MemoryBudget::new(MAX_FRAME_BYTES))?;let mut pos=0;let mut out=Vec::new();while pos<input.len(){let end=(pos+chunk).min(input.len());let fed=parser.feed(&input[pos..end],&token)?;pos+=fed.consumed;match parser.pull(&token)?{PullOutcome::Item(unit)=>{let h=unit.header;let q=unit.packet;out.extend_from_slice(&unit.epoch_byte_offset.to_be_bytes());out.extend_from_slice(&(h.frame_bytes as u32).to_be_bytes());out.extend_from_slice(&h.format.rate.to_be_bytes());out.extend_from_slice(&h.format.channels.to_be_bytes());out.extend_from_slice(&h.format.samples.to_be_bytes());out.extend_from_slice(&q.pts().ok_or_else(||state("MLP/TrueHD fixture PTS"))?.ticks().to_be_bytes());out.push(u8::from(q.flags().key));out.extend_from_slice(&h.input_timing.to_be_bytes());out.extend_from_slice(q.payload().as_slice())},PullOutcome::NeedInput if fed.consumed>0=>{},_=>return Err(state("MLP/TrueHD fixture no progress"))}}
 parser.finish(&token)?;if !matches!(parser.pull(&token)?,PullOutcome::Eof){return Err(state("MLP/TrueHD fixture drain"))}Ok(out)
}
#[cfg(test)]mod tests{
 use super::*;use fm_core::cancellation::CancellationSource;
 fn major()->Vec<u8>{let mut b=vec![0;36];b[..32].copy_from_slice(&[0x80,0x12,0xff,0xd8,0xf8,0x72,0x6f,0xba,0,0x50,0xa0,1,0xb7,0x52,0,0,0,0,0x8c,0x7f,0x10,0x14,0,0,0,0,0,0,0,0,0x34,0x28]);b[32..34].copy_from_slice(&[0x20,1]);b[0]&=15;let v=b[..4].iter().chain(&b[32..34]).fold(0u8,|r,&v|r^v^(v>>4));b[0]|=(15^(v&15))<<4;b}
 fn minor()->Vec<u8>{let mut b=vec![0,4,0,0,0x60,1,0,0];let v=b[..6].iter().fold(0u8,|r,&v|r^v^(v>>4));b[0]=(15^(v&15))<<4;b}
 #[test]fn chunks_clock_quota_and_reset(){let token=CancellationSource::new(None).token();let b=major();let m=minor();let budget=MemoryBudget::new(b.len());let mut p=Parser::new(Kind::TrueHd,StreamId(7),Epoch(0),Some(-1),budget.clone());for x in &b{assert_eq!(p.feed(&[*x],&token).unwrap().consumed,1)}assert_eq!(p.feed(&m,&token).unwrap().consumed,0);let PullOutcome::Item(first)=p.pull(&token).unwrap()else{panic!("major missing")};assert_eq!(first.packet.pts().unwrap().ticks(),-1);assert!(first.packet.flags().key);assert_eq!(first.header.format.rate,48000);assert_eq!(p.feed(&m,&token).unwrap().consumed,m.len());assert!(p.pull(&token).is_err());drop(first);let PullOutcome::Item(next)=p.pull(&token).unwrap()else{panic!("minor missing")};assert_eq!(next.packet.pts().unwrap().ticks(),39);assert!(!next.packet.flags().key);assert_eq!(next.epoch_byte_offset,36);drop(next);p.finish(&token).unwrap();assert!(matches!(p.pull(&token).unwrap(),PullOutcome::Eof));assert_eq!(p.reset(Epoch(1),None).unwrap(),0);p.feed(&b,&token).unwrap();let PullOutcome::Item(first)=p.pull(&token).unwrap()else{panic!("reset major missing")};assert_eq!(first.packet.pts(),None);assert_eq!(first.packet.epoch(),Epoch(1));assert_eq!(first.epoch_byte_offset,0)}
 #[test]fn bad_crc_minor_first_and_truncation(){let t=CancellationSource::new(None).token();let mut p=Parser::new(Kind::TrueHd,StreamId(0),Epoch(0),Some(0),MemoryBudget::new(128));let mut b=major();b[30]^=1;p.feed(&b,&t).unwrap();assert!(p.pull(&t).is_err());assert!(p.pull(&t).is_err());p.reset(Epoch(1),None).unwrap();p.feed(&minor(),&t).unwrap();assert!(p.pull(&t).is_err());p.reset(Epoch(2),None).unwrap();p.feed(&major()[..20],&t).unwrap();assert!(p.finish(&t).is_err());}
}
