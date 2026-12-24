//! Aligned raw FLAC audio-frame parser, RFC 9639 §9. Caller supplies the
//! rate, channel count and sample width otherwise inherited from STREAMINFO.
//! No fLaC container headers, Ogg, seeking or sync recovery. Rolling CRC16
//! finds candidate endpoints, then an allocation-free structural validator checks
//! header CRC, subframe syntax, padding and field widths over that endpoint.
//! No sample reconstruction or semantic residual/predictor evaluation.
//! At most 32 candidate scans per 64 KiB frame; this deliberately excludes
//! pathological streams with too many accidental zero CRC residues. Bit-scan
//! work is bounded by the 4096-frame, two-channel profile.
use fm_core::cancellation::CancellationToken;
use fm_core::codec::PullOutcome;
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes,StreamId, TimeBase, Timestamp};
use crate::parser::Feed;
use crate::{MAX_FLAC_FRAME_BYTES,MAX_FLAC_BLOCK_FRAMES};
use fm_core::bit_cursor::{BitCursor,BitOrder};
const MAX_CANDIDATES:usize=32;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub struct Format{pub rate:u32,pub channels:u16,pub width:u8}
impl Format{fn base(self)->Result<TimeBase>{if !(1..=384000).contains(&self.rate)||!matches!(self.channels,1|2)||!matches!(self.width,16|24|32){return Err(no("FLAC parser profile"))}TimeBase::new(1,self.rate)}}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub struct Header{pub frames:usize,pub number:u64,pub variable:bool,pub frame_bytes:usize}
pub struct FlacFrame{pub header:Header,pub packet:Packet,pub epoch_byte_offset:u64}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]enum State{Open,Draining,Eof,Failed}
#[derive(Clone,Copy,Debug)]struct Sequence{variable:bool,next:u64,fixed_frames:usize,short:bool}
pub struct Parser{stream:StreamId,epoch:Epoch,anchor:Option<i64>,budget:MemoryBudget,format:Format,base:TimeBase,samples:u64,bytes:u64,staging:Box<[u8;MAX_FLAC_FRAME_BYTES]>,len:usize,crc:u16,attempts:usize,header:Option<Header>,seq:Option<Sequence>,state:State}
fn crc_step(mut r:u16,x:u8)->u16{r^=u16::from(x)<<8;for _ in 0..8{r=(r<<1)^if r&0x8000!=0{0x8005}else{0}}r}
fn coded_number(c:&mut BitCursor<'_>,variable:bool)->Result<u64>{let first=c.read_bits(8)? as u8;let n=first.leading_ones() as usize;if n==0{return Ok(u64::from(first))}if !(2..=if variable{7}else{6}).contains(&n){return Err(bad("FLAC coded number prefix"))}let mut x=u64::from(first&(0x7f>>n));for _ in 1..n{let y=c.read_bits(8)?;if y>>6!=2{return Err(bad("FLAC number continuation"))}x=(x<<6)|(y&63)}if x<[0,0,1<<7,1<<11,1<<16,1<<21,1<<26,1<<31][n]{return Err(bad("FLAC noncanonical coded number"))}Ok(x)}
fn crc8(x:&[u8])->u8{let mut r=0u8;for &v in x{r^=v;for _ in 0..8{r=(r<<1)^if r&0x80!=0{7}else{0}}}r}
fn unary(c:&mut BitCursor<'_>,max:u64)->Result<u64>{let mut n=0;while c.read_bits(1)?==0{n+=1;if n>max{return Err(bad("FLAC unary field exceeds profile"))}}Ok(n)}
fn skip_residual(c:&mut BitCursor<'_>,n:usize,order:usize)->Result<()>{let param=match c.read_bits(2)?{0=>4,1=>5,_=>return Err(bad("FLAC reserved residual method"))};let parts=1usize<<c.read_bits(4)?;let per=n/parts;if n%parts!=0||per<order||per==0{return Err(bad("FLAC residual partition geometry"))}
 for i in 0..parts{let k=c.read_bits(param)? as u8;let count=per-if i==0{order}else{0};if k==(1u8<<param)-1{let w=c.read_bits(5)? as usize;c.skip_bits(count*w)?}else{for _ in 0..count{let max=u64::from(u32::MAX)-1;let q=unary(c,max>>k)?;let rem=c.read_bits(k)?;if (q<<k)|rem>max{return Err(bad("FLAC folded residual range"))}}}}
 Ok(())}
fn skip_subframe(c:&mut BitCursor<'_>,n:usize,width:u8)->Result<()>{if c.read_bits(1)?!=0{return Err(bad("FLAC subframe reserved bit"))}let ty=c.read_bits(6)? as u8;let waste=if c.read_bits(1)?!=0{unary(c,u64::from(width-2))? as u8+1}else{0};let bits=width-waste;
 match ty{0=>c.skip_bits(bits as usize)?,1=>c.skip_bits(n*bits as usize)?,8..=12|32..=63=>{let order=usize::from(if ty<32{ty-8}else{ty-31});if order>=n{return Err(bad("FLAC predictor order"))}c.skip_bits(order*bits as usize)?;if ty>=32{let p=c.read_bits(4)? as usize+1;if p==16||c.read_bits(5)?&16!=0{return Err(bad("FLAC LPC precision/shift"))}c.skip_bits(order*p)?}skip_residual(c,n,order)?},_=>return Err(bad("FLAC reserved subframe type"))}Ok(())}
fn candidate(x:&[u8],f:Format)->Result<Header>{let end=x.len()-2;let mut c=BitCursor::new(&x[..end],BitOrder::MsbFirst)?;if c.read_bits(15)?!=0x7ffc{return Err(bad("FLAC sync"))}let variable=c.read_bits(1)?!=0;let block=c.read_bits(4)?;let ratecode=c.read_bits(4)?;let assignment=c.read_bits(4)?;let channels=match assignment{0..=7=>assignment+1,8..=10=>2,_=>return Err(bad("FLAC channel assignment"))};if channels!=u64::from(f.channels){return Err(no("FLAC channel profile mismatch"))}match c.read_bits(3)?{0=>(),4 if f.width==16=>(),6 if f.width==24=>(),7 if f.width==32=>(),_=>return Err(no("FLAC sample width profile mismatch"))};if c.read_bits(1)?!=0{return Err(bad("FLAC reserved header bit"))}let number=coded_number(&mut c,variable)?;let frames=match block{0=>return Err(bad("FLAC reserved block size")),1=>192,2..=5=>576<<(block-2),6=>c.read_bits(8)? as usize+1,7=>c.read_bits(16)? as usize+1,8..=15=>1usize<<block,_=>unreachable!()};if frames>MAX_FLAC_BLOCK_FRAMES{return Err(limit("FLAC block extent"))}if variable&&number.checked_add(frames as u64-1).is_none_or(|v|v>=1u64<<36){return Err(bad("FLAC variable sample number range"))}
 let rate=match ratecode{0=>f.rate,1..=11=>[88200,176400,192000,8000,16000,22050,24000,32000,44100,48000,96000][ratecode as usize-1],12=>c.read_bits(8)? as u32*1000,13=>c.read_bits(16)? as u32,14=>c.read_bits(16)? as u32*10,_=>return Err(bad("FLAC forbidden sample rate"))};if rate!=f.rate{return Err(no("FLAC sample rate profile mismatch"))}let head=c.position_bits()/8;if c.read_bits(8)? as u8!=crc8(&x[..head]){return Err(bad("FLAC header CRC8"))}skip_subframe(&mut c,frames,f.width+u8::from(assignment==9))?;if f.channels==2{skip_subframe(&mut c,frames,f.width+u8::from(matches!(assignment,8|10)))?}let pad=((8-c.position_bits()%8)%8)as u8;if c.read_bits(pad)?!=0||c.remaining_bits()!=0{return Err(bad("FLAC padding/extent"))}Ok(Header{frames,number,variable,frame_bytes:x.len()})}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,anchor:Option<i64>,budget:MemoryBudget,format:Format)->Result<Self>{let base=format.base()?;Ok(Self{stream,epoch,anchor,budget,format,base,samples:0,bytes:0,staging:Box::new([0;MAX_FLAC_FRAME_BYTES]),len:0,crc:0,attempts:0,header:None,seq:None,state:State::Open})}
 fn fail<T>(&mut self,e:MediaError)->Result<T>{self.state=State::Failed;Err(e)}
 /// Stage only through the first CRC/syntax-valid endpoint. No resync.
 /// A malformed frame cannot be published; errors seal the current epoch.
 pub fn feed(&mut self,input:&[u8],token:&CancellationToken)->Result<Feed>{token.check()?;if self.state!=State::Open{return Err(state("FLAC parser ingress sealed"))}if self.header.is_some(){return Ok(Feed{consumed:0,packet_ready:true})}if !input.is_empty()&&self.seq.is_some_and(|s|s.short){return self.fail(bad("FLAC short frame must be final"))}
  for (i,&x) in input.iter().enumerate(){if self.len==MAX_FLAC_FRAME_BYTES{return self.fail(limit("FLAC parser frame extent"))}if self.len==0&&x!=0xff||self.len==1&&x&0xfe!=0xf8{return self.fail(bad("FLAC raw sync prefix"))}
   self.staging[self.len]=x;self.len+=1;self.crc=crc_step(self.crc,x);
   if self.len>=8&&self.crc==0{self.attempts+=1;if self.attempts>MAX_CANDIDATES{return self.fail(limit("FLAC parser endpoint candidate budget"))}
    if let Ok(h)=candidate(&self.staging[..self.len],self.format){if let Err(e)=self.sequence(h){return self.fail(e)}if self.len>self.budget.limit(){return self.fail(limit("FLAC frame payload exceeds budget limit"))}self.header=Some(h);return Ok(Feed{consumed:i+1,packet_ready:true})}
   }
  }Ok(Feed{consumed:input.len(),packet_ready:false})
 }
 fn sequence(&self,h:Header)->Result<Sequence>{let n=h.number.checked_add(if h.variable{h.frames as u64}else{1}).ok_or_else(||bad("FLAC coded clock overflow"))?;
  if let Some(s)=self.seq{if s.variable!=h.variable||s.next!=h.number||s.short||!h.variable&&h.frames>s.fixed_frames{return Err(bad("FLAC numbering/block discontinuity requires reset"))}Ok(Sequence{next:n,short:h.frames<16||!h.variable&&h.frames<s.fixed_frames,..s})}else{Ok(Sequence{variable:h.variable,next:n,fixed_frames:h.frames,short:h.frames<16})}
 }
 pub fn pull(&mut self,token:&CancellationToken)->Result<PullOutcome<FlacFrame>>{token.check()?;match self.state{State::Failed=>return Err(state("FLAC parser epoch failed")),State::Eof=>return Ok(PullOutcome::Eof),State::Draining if self.len==0=>{self.state=State::Eof;return Ok(PullOutcome::Eof)},_=>{}}
  let Some(h)=self.header else{return Ok(PullOutcome::NeedInput)};let seq=match self.sequence(h){Ok(s)=>s,Err(e)=>return self.fail(e)};let Some(next_samples)=self.samples.checked_add(h.frames as u64)else{return self.fail(MediaError::new(ErrorKind::Overflow,"FLAC sample clock overflow"))};let Some(next_bytes)=self.bytes.checked_add(h.frame_bytes as u64)else{return self.fail(MediaError::new(ErrorKind::Overflow,"FLAC byte clock overflow"))};
  let pts=if let Some(origin)=self.anchor{if i128::from(origin)+i128::from(next_samples)>i128::from(i64::MAX){return self.fail(MediaError::new(ErrorKind::Overflow,"FLAC PTS overflow"))}Some(Timestamp::new((i128::from(origin)+i128::from(self.samples))as i64,self.base))}else{None};
  let packet=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.staging[..self.len])?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(h.frames as i64,self.base)),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
  let item=FlacFrame{header:h,packet,epoch_byte_offset:self.bytes};self.samples=next_samples;self.bytes=next_bytes;self.seq=Some(seq);self.len=0;self.crc=0;self.attempts=0;self.header=None;Ok(PullOutcome::Item(item))
 }
 pub fn finish(&mut self,token:&CancellationToken)->Result<()>{token.check()?;if self.state!=State::Open{return Err(state("FLAC parser ingress already sealed"))}if self.len!=0&&self.header.is_none(){return self.fail(bad("FLAC truncated, invalid or unsupported frame at EOF"))}self.state=State::Draining;Ok(())}
 pub fn reset(&mut self,epoch:Epoch,anchor:Option<i64>)->Result<usize>{if epoch<=self.epoch{return Err(state("FLAC parser reset requires newer epoch"))}let lost=self.len;self.epoch=epoch;self.anchor=anchor;self.samples=0;self.bytes=0;self.len=0;self.crc=0;self.attempts=0;self.header=None;self.seq=None;self.state=State::Open;Ok(lost)}
}
/// BE diagnostic records: offset u64, extent u32, sample count u32, PTS i64,
/// coded frame/sample number u64, variable flag u8, complete raw frame bytes.
pub fn fixture(format:Format,input:&[u8],chunk:usize)->Result<Vec<u8>>{
 if input.is_empty()||!(1..=65536).contains(&chunk){return Err(bad("FLAC parser fixture extent"))}let token=fm_core::cancellation::CancellationSource::new(None).token();let mut parser=crate::parser::ParserCatalog::new()?.open_flac("flac",StreamId(0),Epoch(0),Some(0),MemoryBudget::new(MAX_FLAC_FRAME_BYTES),format)?;let mut pos=0;let mut out=Vec::new();while pos<input.len(){let end=(pos+chunk).min(input.len());let fed=parser.feed(&input[pos..end],&token)?;pos+=fed.consumed;match parser.pull(&token)?{PullOutcome::Item(frame)=>{let h=frame.header;let q=frame.packet;out.extend_from_slice(&frame.epoch_byte_offset.to_be_bytes());out.extend_from_slice(&(h.frame_bytes as u32).to_be_bytes());out.extend_from_slice(&(h.frames as u32).to_be_bytes());out.extend_from_slice(&q.pts().ok_or_else(||state("FLAC fixture PTS"))?.ticks().to_be_bytes());out.extend_from_slice(&h.number.to_be_bytes());out.push(u8::from(h.variable));out.extend_from_slice(q.payload().as_slice())},PullOutcome::NeedInput if fed.consumed>0=>{},_=>return Err(state("FLAC parser fixture no progress"))}}
 parser.finish(&token)?;if !matches!(parser.pull(&token)?,PullOutcome::Eof){return Err(state("FLAC fixture drain"))}Ok(out)
}
#[cfg(test)]mod tests{
 use super::*;use fm_core::cancellation::CancellationSource;
 fn format()->Format{Format{rate:48000,channels:1,width:16}}
 fn encoded(n:usize,pos:u64)->Vec<u8>{crate::flac_encode::encode_frame(&vec![0i16;n],48000,1,pos).unwrap()}
 #[test]fn variable_number_quota_reset_and_drain(){let t=CancellationSource::new(None).token();let a=encoded(32,100);let b=encoded(16,132);let budget=MemoryBudget::new(a.len().max(b.len()));let mut p=Parser::new(StreamId(3),Epoch(0),Some(-5),budget.clone(),format()).unwrap();for x in &a{assert_eq!(p.feed(&[*x],&t).unwrap().consumed,1)}assert_eq!(p.feed(&b,&t).unwrap().consumed,0);let PullOutcome::Item(first)=p.pull(&t).unwrap()else{panic!("FLAC frame missing")};assert_eq!((first.header.number,first.header.frames,first.header.variable),(100,32,true));assert_eq!(first.packet.pts().unwrap().ticks(),-5);assert!(first.packet.flags().key);p.feed(&b,&t).unwrap();assert!(p.pull(&t).is_err());drop(first);let PullOutcome::Item(next)=p.pull(&t).unwrap()else{panic!("FLAC frame missing")};assert_eq!(next.epoch_byte_offset,a.len()as u64);assert_eq!(next.packet.pts().unwrap().ticks(),27);drop(next);p.finish(&t).unwrap();assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));p.reset(Epoch(1),None).unwrap();p.feed(&a,&t).unwrap();let PullOutcome::Item(first)=p.pull(&t).unwrap()else{panic!("FLAC reset frame missing")};assert_eq!(first.packet.pts(),None);assert_eq!(first.packet.epoch(),Epoch(1));assert_eq!(first.epoch_byte_offset,0)}
 #[test]fn malformed_number_crc_and_early_short(){let t=CancellationSource::new(None).token();let a=encoded(32,0);let mut p=Parser::new(StreamId(3),Epoch(0),Some(0),MemoryBudget::new(1024),format()).unwrap();p.feed(&a,&t).unwrap();assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Item(_)));assert!(p.feed(&a,&t).is_err());p.reset(Epoch(1),None).unwrap();let mut broken=a.clone();let last=broken.len()-1;broken[last]^=1;p.feed(&broken,&t).unwrap();assert!(p.finish(&t).is_err());p.reset(Epoch(2),None).unwrap();let short=encoded(8,0);p.feed(&short,&t).unwrap();assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Item(_)));assert!(p.feed(&encoded(32,8),&t).is_err())}
}
