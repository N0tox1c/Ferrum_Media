//! Native FFVHuff progressive YUV420/422/444P8 left prediction with explicit
//! caller-supplied per-stream length tables. No proprietary fallback tables,
//! gradient/median/interlace, high-bit-depth, adaptive tables or container claim.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
const PROFILE:&str="left-yuv8-progressive";
const DEC:&str="native.ffvhuff.left-yuv8.decode";
const ENC:&str="native.ffvhuff.left-yuv8.encode";
const MAX_PACKET:usize=4+6*512*288;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn supported(s:VideoShape)->bool{matches!(s.format,PixelId::Yuv420p8|PixelId::Yuv422p8|PixelId::Yuv444p8)&&(2..=512).contains(&s.width)&&(2..=288).contains(&s.height)&&s.width%2==0&&s.height%2==0}
use crate::huffyuv43::{Tables,Reader,Writer,parse_tables};
fn parse(extra:&[u8],s:VideoShape)->Option<Tables>{
 let header=match s.format{PixelId::Yuv420p8=>[0,12,0x20,0],PixelId::Yuv422p8=>[0,16,0x20,0],PixelId::Yuv444p8=>[0,0x70,0x21,1],_=>return None};
 if extra.get(..4)!=Some(&header){return None}parse_tables(extra)
}
fn config(c:&OpenConfig,d:Direction)->Option<(VideoShape,Tables)>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="ffvhuff"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
 if !supported(shape){return None}Some((shape,parse(s.extradata()?.as_slice(),shape)?))
}
fn decode(s:VideoShape,b:&[u8],ts:&Tables)->Result<Vec<u8>>{
 if !supported(s)||b.len()<4||b.len()%4!=0||b.len()>MAX_PACKET{return Err(no("FFVHuff bounded progressive packet"))}
 let (w,h)=(s.width as usize,s.height as usize);let n=w*h;let mut raw=vec![0;s.bytes()?];
 let mut r=Reader{b,at:0};
 if s.format==PixelId::Yuv444p8{
  // FFVHuff v3 planar sequence: each plane starts prediction at zero.
  for k in 0..3{let mut prev=0u8;for v in &mut raw[k*n..(k+1)*n]{prev=prev.wrapping_add(r.get(&ts.0[k])?);*v=prev}}
 }else{
  let sub=s.format==PixelId::Yuv420p8;let cn=if sub{n/4}else{n/2};raw[0]=b[0];raw[1]=b[2];raw[n]=b[1];raw[n+cn]=b[3];r.b=&b[4..];
  for y in 0..h{for x in (0..w).step_by(2){if y==0&&x==0{continue}let yi=y*w+x;raw[yi]=raw[yi-1].wrapping_add(r.get(&ts.0[0])?);
   let chroma=!sub||y%2==0;let ci=(if sub{y/2}else{y})*(w/2)+x/2;
   if chroma{raw[n+ci]=raw[n+ci-1].wrapping_add(r.get(&ts.0[1])?)}
   raw[yi+1]=raw[yi].wrapping_add(r.get(&ts.0[0])?);
   if chroma{raw[n+cn+ci]=raw[n+cn+ci-1].wrapping_add(r.get(&ts.0[2])?)}
  }}
 }
 let rem=r.b.len()*8-r.at;if rem>=32{return Err(bad("FFVHuff extra entropy words"))}for _ in 0..rem{if r.bit()?!=0{return Err(bad("FFVHuff nonzero tail padding"))}}Ok(raw)
}
fn encode(s:VideoShape,b:&[u8],ts:&Tables)->Result<Vec<u8>>{
 if !supported(s)||b.len()!=s.bytes()?{return Err(bad("FFVHuff input extent"))}
 let(width,height)=(s.width as usize,s.height as usize);let n=width*height;let mut w=Writer{out:Vec::new(),at:0,word:0};
 if s.format==PixelId::Yuv444p8{
  for k in 0..3{let mut prev=0;for &v in &b[k*n..(k+1)*n]{w.put(&ts.0[k],v.wrapping_sub(prev));prev=v}}
 }else{
  let sub=s.format==PixelId::Yuv420p8;let cn=if sub{n/4}else{n/2};w.out.extend_from_slice(&[b[0],b[n],b[1],b[n+cn]]);
  for y in 0..height{for x in (0..width).step_by(2){if y==0&&x==0{continue}let yi=y*width+x;w.put(&ts.0[0],b[yi].wrapping_sub(b[yi-1]));
   let chroma=!sub||y%2==0;let ci=(if sub{y/2}else{y})*(width/2)+x/2;
   if chroma{w.put(&ts.0[1],b[n+ci].wrapping_sub(b[n+ci-1]))}
   w.put(&ts.0[0],b[yi+1].wrapping_sub(b[yi]));
   if chroma{w.put(&ts.0[2],b[n+cn+ci].wrapping_sub(b[n+cn+ci-1]))}
  }}
 }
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
 let s=VideoShape{width:w,height:h,format};if !supported(s)||input.len()<4{return Err(no("FFVHuff fixture geometry/extradata"))}let n=u32::from_le_bytes(input[..4].try_into().unwrap())as usize;if n>1540||n>input.len()-4{return Err(bad("FFVHuff fixture extradata extent"))}let budget=MemoryBudget::new(4*1024*1024);let d=if enc{Direction::Encode}else{Direction::Decode};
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
#[cfg(test)]mod tests{use super::*;#[test]fn complete_explicit_tables(){for(format,header)in [(PixelId::Yuv420p8,[0,12,0x20,0]),(PixelId::Yuv422p8,[0,16,0x20,0]),(PixelId::Yuv444p8,[0,0x70,0x21,1])]{let s=VideoShape{width:4,height:4,format};let mut extra=header.to_vec();for _ in 0..3{extra.extend_from_slice(&[8,255,0x28]);}let ts=parse(&extra,s).unwrap();let raw:Vec<_>=(0..s.bytes().unwrap()).map(|i|(i*73)as u8).collect();let p=encode(s,&raw,&ts).unwrap();assert_eq!(decode(s,&p,&ts).unwrap(),raw);let mut trailing=p.clone();trailing.extend_from_slice(&[0;4]);assert!(decode(s,&trailing,&ts).is_err());}}}
