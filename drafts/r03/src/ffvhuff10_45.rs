//! Native FFVHuff progressive YUV420/422P10LE left prediction with explicit
//! caller-supplied per-stream length tables. No proprietary fallback tables,
//! gradient/median/interlace, other bit depths, adaptive tables or container claim.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
const PROFILE:&str="left-yuv10-progressive";
const DEC:&str="native.ffvhuff.left-yuv10.decode";
const ENC:&str="native.ffvhuff.left-yuv10.encode";
const MAX_PACKET:usize=4+6*512*288;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn supported(s:VideoShape)->bool{matches!(s.format,PixelId::Yuv420p10Le|PixelId::Yuv422p10Le)&&(2..=512).contains(&s.width)&&(2..=288).contains(&s.height)&&s.width%2==0&&s.height%2==0}
use crate::huffyuv43::Reader;
const MAX_BITS:usize=24;
struct Table{first:[u32;MAX_BITS+1],count:[u16;MAX_BITS+1],offset:[usize;MAX_BITS+1],symbols:[u16;1024],codes:[(u8,u32);1024]}
struct Tables([Table;3]);
fn table(extra:&[u8],p:&mut usize)->Option<Table>{
 let mut lens=[0u8;1024];let mut k=0;
 while k<1024{let b=*extra.get(*p)?;*p+=1;let ln=b&31;let mut n=usize::from(b>>5);if n==0{n=usize::from(*extra.get(*p)?);*p+=1}
  if !(1..=MAX_BITS as u8).contains(&ln)||n==0||n>1024-k{return None}lens[k..k+n].fill(ln);k+=n;}
 let mut t=Table{first:[0;MAX_BITS+1],count:[0;MAX_BITS+1],offset:[0;MAX_BITS+1],symbols:[0;1024],codes:[(0,0);1024]};
 let(mut code,mut at)=(0u32,0usize);
 for ln in (1..=MAX_BITS).rev(){t.first[ln]=code;t.offset[ln]=at;for i in 0..1024{if lens[i]as usize==ln{
  if code>=(1u32<<ln){return None}t.symbols[at]=i as u16;at+=1;t.count[ln]+=1;t.codes[i]=(ln as u8,code);code+=1;
 }}if code%2!=0{return None}code/=2;}
 if at!=1024||code!=1{return None}Some(t)
}
fn parse(extra:&[u8],s:VideoShape)->Option<Tables>{
 let header=match s.format{PixelId::Yuv420p10Le=>[0,0x95,0x21,1],PixelId::Yuv422p10Le=>[0,0x91,0x21,1],_=>return None};
 if !(10..=6148).contains(&extra.len())||extra.get(..4)!=Some(&header){return None}let mut p=4;let t=Tables([table(extra,&mut p)?,table(extra,&mut p)?,table(extra,&mut p)?]);(p==extra.len()).then_some(t)
}
fn config(c:&OpenConfig,d:Direction)->Option<(VideoShape,Tables)>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="ffvhuff"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
 if !supported(shape){return None}Some((shape,parse(s.extradata()?.as_slice(),shape)?))
}
fn get(r:&mut Reader<'_>,t:&Table)->Result<u16>{
 let mut code=0;for len in 1..=MAX_BITS{code=code*2+r.bit()?;if let Some(i)=code.checked_sub(t.first[len]){if i<u32::from(t.count[len]){return Ok(t.symbols[t.offset[len]+i as usize])}}}Err(bad("FFVHuff invalid 10-bit code"))
}
fn plane_counts(s:VideoShape)->[usize;3]{let n=s.width as usize*s.height as usize;let ch=if s.format==PixelId::Yuv420p10Le{n/4}else{n/2};[n,ch,ch]}
fn decode(s:VideoShape,b:&[u8],ts:&Tables)->Result<Vec<u8>>{
 if !supported(s)||b.len()<4||b.len()%4!=0||b.len()>MAX_PACKET{return Err(no("FFVHuff bounded 10-bit progressive packet"))}
 let mut out=Vec::with_capacity(s.bytes()?);let mut r=Reader{b,at:0};
 for(k,n)in plane_counts(s).into_iter().enumerate(){let mut prev=0u16;for _ in 0..n{prev=prev.wrapping_add(get(&mut r,&ts.0[k])?)&1023;out.extend_from_slice(&prev.to_le_bytes());}}
 let rem=r.b.len()*8-r.at;if rem>=32{return Err(bad("FFVHuff extra entropy words"))}for _ in 0..rem{if r.bit()?!=0{return Err(bad("FFVHuff nonzero tail padding"))}}Ok(out)
}
struct Writer{out:Vec<u8>,word:u32,at:u8}
impl Writer{
 fn put(&mut self,t:&Table,v:u16){let(len,code)=t.codes[v as usize];for i in (0..len).rev(){self.word|=((code>>i)&1)<<(31-self.at);self.at+=1;if self.at==32{self.out.extend_from_slice(&self.word.to_le_bytes());self.word=0;self.at=0}}}
 fn finish(mut self)->Vec<u8>{if self.at!=0{self.out.extend_from_slice(&self.word.to_le_bytes())}self.out}
}
fn encode(s:VideoShape,b:&[u8],ts:&Tables)->Result<Vec<u8>>{
 if !supported(s)||b.len()!=s.bytes()?{return Err(bad("FFVHuff 10-bit input extent"))}
 let mut w=Writer{out:Vec::new(),at:0,word:0};let mut at=0;
 for(k,n)in plane_counts(s).into_iter().enumerate(){let mut prev=0u16;for _ in 0..n{let v=u16::from_le_bytes([b[at],b[at+1]]);at+=2;if v>1023{return Err(bad("FFVHuff 10-bit input high bits"))}w.put(&ts.0[k],v.wrapping_sub(prev)&1023);prev=v}}
 let out=w.finish();if out.len()>MAX_PACKET{return Err(cap("FFVHuff coded cap"))}Ok(out)
}
struct Slot<O,F>{pending:Option<O>,end:bool,map:F}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F>{
 fn submit(&mut self,i:&I)->Result<SubmitStatus>{if self.end{return Err(state("FFVHuff sealed"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}self.pending=Some((self.map)(i)?);Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<O>>{Ok(match self.pending.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.end=false;self.pending=None;Ok(())}
}
fn timing(pts:Option<Timestamp>,duration:Option<Timestamp>)->Result<()>{
 if pts.is_none_or(|t|t.base()!=clock())||duration!=Some(Timestamp::new(1,clock())){return Err(no("FFVHuff 25fps timestamps"))}Ok(())
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{
  let(s,ts)=config(c,Direction::Decode).ok_or_else(||no("FFVHuff decode configuration"))?;let budget=self.0.clone();
  Ok(Box::new(Slot{pending:None,end:false,map:move|p:&Packet|{
   if p.flags().corrupt||p.flags().discard||!p.flags().key||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("FFVHuff intra packet or mutable tables unsupported"))}timing(p.pts(),p.duration())?;
   if s.bytes()?>budget.limit().saturating_sub(budget.used()){return Err(cap("FFVHuff decode quota"))}
   let out=decode(s,p.payload().as_slice(),&ts)?;
   canonical_frame(s,"ffvhuff",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&budget,&out)?)
  }}))
 }
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{
  let(s,ts)=config(c,Direction::Encode).ok_or_else(||no("FFVHuff encode configuration"))?;let budget=self.0.clone();
  Ok(Box::new(Slot{pending:None,end:false,map:move|f:&Frame|{
   let Frame::Video(v)=f else{return Err(no("FFVHuff CPU video required"))};
   if v.presentation().is_some()||v.desc().color!=crate::video::color_for("ffvhuff")||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("FFVHuff frame annotation"))}timing(f.pts(),f.duration())?;
   let out=encode(s,&copy_tight(v,s)?,&ts)?;
   Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&budget,&out)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())
  }}))
 }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for(id,op,f)in[(ENC,Operation::Encode,Factory::Encode(Box::new(Native(budget.clone())))),(DEC,Operation::Decode,Factory::Decode(Box::new(Native(budget.clone()))))]{b.register(Capability::new(id.into(),"ffvhuff".into(),vec![],MediaKind::Video,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,f)?}Ok(())}
pub fn fixture(enc:bool,format:PixelId,w:u32,h:u32,input:&[u8])->Result<Vec<u8>>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams,CodingHints};use fm_core::provider::{BackendPolicy,Instance};use fm_core::stream::StreamOptions;use fm_core::codec::{Encoder,Decoder,PushOutcome};
 let s=VideoShape{width:w,height:h,format};if !supported(s)||input.len()<4{return Err(no("FFVHuff fixture geometry/extradata"))}let n=u32::from_le_bytes(input[..4].try_into().unwrap())as usize;if n>6148||n>input.len()-4{return Err(bad("FFVHuff fixture extradata extent"))}let budget=MemoryBudget::new(4*1024*1024);let d=if enc{Direction::Encode}else{Direction::Decode};
 let c=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"ffvhuff",StreamOptions{time_base:Some(clock()),extradata:Some(SharedBytes::copy_from_slice(&budget,&input[4..4+n])?),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&c)?;if chosen.capability().id()!=if enc{ENC}else{DEC}{return Err(state("wrong FFVHuff provider"))}
 let t=Some(Timestamp::new(-7,clock()));let dur=Some(Timestamp::new(1,clock()));let data=&input[4+n..];
 match chosen.open()?.instance{
  Instance::Encode(mut e) if enc=>{let f=canonical_frame(s,"ffvhuff",StreamId(0),Epoch(0),t,dur,SharedBytes::copy_from_slice(&budget,data)?)?;if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("FFVHuff encode blocked"))}
   e.finish()?;let PullOutcome::Item(p)=e.pull()? else{return Err(state("FFVHuff missing packet"))};if p.pts()!=t||p.dts()!=t||p.duration()!=dur||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0)||!p.flags().key||!matches!(e.pull()?,PullOutcome::Eof){return Err(state("FFVHuff packet contract"))}Ok(p.payload().as_slice().to_vec())},
  Instance::Decode(mut d) if !enc=>{let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("FFVHuff decode blocked"))}
   d.finish()?;let PullOutcome::Item(f)=d.pull()?else{return Err(state("FFVHuff no frame"))};if f.pts()!=t||f.duration()!=dur||f.stream()!=StreamId(0)||f.epoch()!=Epoch(0)||!matches!(d.pull()?,PullOutcome::Eof){return Err(state("FFVHuff frame contract"))}let Frame::Video(v)=f else{return Err(state("FFVHuff frame kind"))};copy_tight(&v,s)},
  _=>Err(state("FFVHuff wrong direction"))
 }
}
#[cfg(test)]mod tests{use super::*;#[test]fn complete_explicit_1024_tables(){for(format,header)in [(PixelId::Yuv420p10Le,[0,0x95,0x21,1]),(PixelId::Yuv422p10Le,[0,0x91,0x21,1])]{let s=VideoShape{width:4,height:4,format};let mut extra=header.to_vec();for _ in 0..3{for _ in 0..4{extra.extend_from_slice(&[10,255])}extra.push(0x8a);}let ts=parse(&extra,s).unwrap();let raw:Vec<_>=(0..s.bytes().unwrap()/2).flat_map(|i|((i*73%1024)as u16).to_le_bytes()).collect();let p=encode(s,&raw,&ts).unwrap();assert_eq!(decode(s,&p,&ts).unwrap(),raw);let mut trailing=p.clone();trailing.extend_from_slice(&[0;4]);assert!(decode(s,&trailing,&ts).is_err());}}}
