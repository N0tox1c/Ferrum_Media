//! Native VP8 version 0 ALTREF lookahead group4, single closed key-start sequence.
//! Fixed y_ac_qi 8, no temporal prefilter. Hidden anchors are separate untimed packets.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use oxideav_vp8::{Vp8AltrefStreamEncoder,AltrefStreamConfig,AltrefStreamPacket,AltrefPacketKind,I420Frame,KeyframeParams};
use std::collections::VecDeque;
const ENC:&str="oxideav-vp8.vp8.altref-group4.encode";
const PROFILE:&str="altref-group4";
const MAX_FRAMES:usize=16;
const MAX_PACKET:usize=512*1024;
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&(16..=128).contains(&s.width)&&(16..=128).contains(&s.height)&&s.width%8==0&&s.height%8==0}
fn shape_for(c:&OpenConfig)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="vp8"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding!=(CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};profile(shape).then_some(shape)
}
fn context()->Result<Vp8AltrefStreamEncoder>{
 Vp8AltrefStreamEncoder::new(AltrefStreamConfig{params:KeyframeParams{y_ac_qi:8,..Default::default()},keyframe_interval:0,altref_window:4,arnr:oxideav_vp8::arnr::ArnrConfig::new(0),golden_promotion:true,scene_cut_mad_threshold:0.,intra_pick:true,..Default::default()}).ok_or_else(||bad("VP8 ALTREF configure"))
}
fn header(data:&[u8],s:VideoShape)->Result<(bool,bool)>{
 if data.len()>MAX_PACKET{return Err(cap("VP8 ALTREF packet cap"))}
 let h=data.get(..3).ok_or_else(||bad("VP8 ALTREF tag"))?;let tag=u32::from_le_bytes([h[0],h[1],h[2],0]);if tag&14!=0{return Err(no("VP8 ALTREF version"))}
 let key=tag&1==0;let show=tag&16!=0;
 let offset=if key{let b=data.get(3..10).ok_or_else(||bad("VP8 ALTREF key header"))?;if !show||b[..3]!=[0x9d,1,0x2a]||(u32::from(u16::from_le_bytes([b[3],b[4]])),u32::from(u16::from_le_bytes([b[5],b[6]])))!=(s.width,s.height){return Err(bad("VP8 ALTREF key geometry"))}10}else{3};
 let n=(tag>>5)as usize;if n==0||n>=data.len()-offset{return Err(bad("VP8 ALTREF first partition"))}if key&&data[offset]&128!=0{return Err(no("VP8 ALTREF colorspace"))}Ok((key,show))
}
struct Session{shape:VideoShape,budget:MemoryBudget,enc:Vp8AltrefStreamEncoder,pending:VecDeque<Packet>,origin:Option<(StreamId,Epoch,i64)>,sent:usize,emitted:usize,ended:bool,failed:bool}
impl Session{
 fn new(s:VideoShape,budget:MemoryBudget)->Result<Self>{if !profile(s){return Err(no("VP8 ALTREF geometry"))}Ok(Self{shape:s,budget,enc:context()?,pending:Default::default(),origin:None,sent:0,emitted:0,ended:false,failed:false})}
 // Full group: optional first key, one invisible anchor and visible inter frames.
 // A one-frame tail has no hidden anchor and is still drained.
 fn drain(&mut self,n:usize,packets:Vec<AltrefStreamPacket>,id:(StreamId,Epoch,i64))->Result<()>{
  let first=self.emitted==0;let anchored=n>=2;
  if packets.len()!=n+usize::from(anchored){return Err(bad("VP8 ALTREF packet count"))}
  let mut q=VecDeque::new();let mut visible=0;
  for(j,got)in packets.into_iter().enumerate(){
   let(key,show)=header(&got.bytes,self.shape)?;
   let hidden=anchored&&j==usize::from(first);let is_key=first&&j==0;
   let expected=if hidden{AltrefPacketKind::AltrefUpdate}else if is_key{AltrefPacketKind::Key}else{AltrefPacketKind::Inter};
   if got.kind!=expected||key!=is_key||show==hidden||got.source_index!=if hidden{None}else{Some((self.emitted+visible)as u64)}{return Err(bad("VP8 ALTREF schedule mismatch"))}
   let pts=if hidden{None}else{let t=Timestamp::new(id.2.checked_add((self.emitted+visible)as i64).ok_or_else(||cap("VP8 ALTREF PTS"))?,clock());visible+=1;Some(t)};
   // Invisible anchor has unknown PTS/DTS/duration; visible packet has exact
   // caller PTS and duration. No invented decode clock for either kind.
   q.push_back(Packet::new(id.0,id.1,SharedBytes::copy_from_slice(&self.budget,&got.bytes)?,PacketHeader{pts,dts:None,duration:pts.map(|_|Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?);
  }
  if visible!=n{return Err(bad("VP8 ALTREF shown count"))}self.emitted+=n;self.pending.extend(q);Ok(())
 }

}
impl CodecBackend<Frame,Packet> for Session{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.failed||self.ended{return Err(state("VP8 ALTREF sealed/failed"))}if !self.pending.is_empty(){return Ok(SubmitStatus::NeedOutput)}if self.sent>=MAX_FRAMES{return Err(cap("VP8 ALTREF frame cap"))}
  let Frame::Video(v)=f else{return Err(no("VP8 ALTREF CPU video"))};
  if v.presentation().is_some()||v.desc().color!=crate::video::color_for("vp8")||!f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){return Err(no("VP8 ALTREF metadata"))}
  let t=f.pts().ok_or_else(||no("VP8 ALTREF PTS"))?;
  if t.base()!=clock()||f.duration()!=Some(Timestamp::new(1,clock())){return Err(no("VP8 ALTREF exact 25fps"))}
  let id=self.origin.unwrap_or((f.stream(),f.epoch(),t.ticks()));if (id.0,id.1)!=(f.stream(),f.epoch())||id.2.checked_add(self.sent as i64)!=Some(t.ticks())||t.ticks().checked_add(1).is_none(){return Err(no("VP8 ALTREF continuity"))}
  if 128*self.shape.bytes()?+4*MAX_PACKET>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("VP8 ALTREF working memory quota"))}
  let raw=copy_tight(v,self.shape)?;let(w,h)=(self.shape.width as usize,self.shape.height as usize);let z=w*h;
  self.failed=true;
  let packets=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.enc.push_frame(&I420Frame::packed(w as u32,h as u32,&raw[..z],&raw[z..z+z/4],&raw[z+z/4..])))).map_err(|_|bad("VP8 ALTREF panic"))?.map_err(|_|bad("VP8 ALTREF push"))?;
  self.sent+=1;self.origin=Some(id);
  if self.sent%4==0{self.drain(4,packets,id)?}else if !packets.is_empty(){return Err(bad("VP8 ALTREF premature packet"))}
  self.failed=false;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{if self.failed{return Err(state("VP8 ALTREF failed"))}Ok(match self.pending.pop_front(){Some(p)=>PullOutcome::Item(p),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{if self.ended||self.failed{return Err(state("VP8 ALTREF sealed/failed"))}if self.sent<4{return Err(no("VP8 ALTREF requires a complete group"))}
  if self.sent!=self.emitted&&128*self.shape.bytes()?+4*MAX_PACKET>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("VP8 ALTREF flush working memory quota"))}
  self.failed=true;
  let packets=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.enc.finish())).map_err(|_|bad("VP8 ALTREF flush panic"))?.map_err(|_|bad("VP8 ALTREF finish"))?;
  self.drain(self.sent-self.emitted,packets,self.origin.ok_or_else(||bad("VP8 ALTREF missing origin"))?)?;
  self.ended=true;self.failed=false;Ok(())
 }
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Session::new(self.shape,self.budget.clone())?;Ok(())}
}
struct Native(MemoryBudget);
impl EncodeFactory for Native{fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c).is_some(){Support::Supported}else{Support::Unsupported})}fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(Session::new(shape_for(c).ok_or_else(||no("VP8 ALTREF config"))?,self.0.clone())?))}}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ENC.into(),"vp8".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.2.7".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())}
fn cfg(s:VideoShape)->Result<OpenConfig>{use fm_core::params::{CodecParams,CodedSize,VideoParams};use fm_core::provider::BackendPolicy;use fm_core::stream::StreamOptions;OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"vp8",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)}
/// Output each elementary frame as BE32 length + payload; hidden anchors add records.
pub fn fixture(w:u32,h:u32,n:usize,input:&[u8])->Result<Vec<u8>>{
 use fm_core::codec::{Encoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};
 if !profile(s)||!(4..=MAX_FRAMES).contains(&n)||s.bytes()?.checked_mul(n)!=Some(input.len()){return Err(no("VP8 ALTREF fixture geometry/count/extent"))}
 let budget=MemoryBudget::new(16*1024*1024);let cat=crate::catalog(&budget)?;let c=cfg(s)?;let sel=cat.select(&c)?;if sel.capability().id()!=ENC{return Err(state("wrong VP8 ALTREF provider"))}let Instance::Encode(mut e)=sel.open()?.instance else{return Err(state("VP8 ALTREF missing provider"))};
 let mut out=Vec::new();let mut emitted=0;
 let mut append=|p:Packet|->Result<()>{let (key,show)=header(p.payload().as_slice(),s)?;let t=Timestamp::new(emitted as i64-7,clock());if p.pts()!=show.then_some(t)||p.dts().is_some()||p.duration()!=show.then_some(Timestamp::new(1,clock()))||p.flags().key!=key||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0){return Err(bad("VP8 ALTREF output timing"))}out.extend_from_slice(&(p.payload().len()as u32).to_be_bytes());out.extend_from_slice(p.payload().as_slice());emitted+=usize::from(show);Ok(())};
 for(i,pixels)in input.chunks_exact(s.bytes()?).enumerate(){let f=canonical_frame(s,"vp8",StreamId(0),Epoch(0),Some(Timestamp::new(i as i64-7,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&budget,pixels)?)?;if !matches!(e.push(f).map_err(|p|p.error)?,PushOutcome::Accepted){return Err(state("VP8 ALTREF blocked"))}loop{match e.pull()?{PullOutcome::Item(p)=>append(p)?,PullOutcome::NeedInput=>break,PullOutcome::Eof=>return Err(state("VP8 ALTREF early EOF"))}}}
 e.finish()?;loop{match e.pull()?{PullOutcome::Item(p)=>append(p)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("VP8 ALTREF flush incomplete"))}}if emitted!=n{return Err(bad("VP8 ALTREF output count"))}Ok(out)
}
/// Qualification reconstruction with the existing independent Rust VP8
/// decoder, not a separately advertised general-purpose hidden-frame decoder.
pub fn fixture_reconstruct(w:u32,h:u32,n:usize,mut data:&[u8])->Result<Vec<u8>>{
 let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};if !profile(s)||!(4..=MAX_FRAMES).contains(&n){return Err(no("VP8 ALTREF reconstruction config"))}
 let mut d=fabric_vp8::Decoder::new();let mut out=Vec::new();let z=w as usize*h as usize;
 for i in (0..n).step_by(4){
  let group=(n-i).min(4);let anchored=group>=2;let first=i==0;
  for j in 0..group+usize::from(anchored){
   let len=u32::from_be_bytes(data.get(..4).ok_or_else(||bad("VP8 ALTREF record header"))?.try_into().unwrap())as usize;
   if len>MAX_PACKET{return Err(cap("VP8 ALTREF record extent"))}
   let p=data.get(4..4+len).ok_or_else(||bad("VP8 ALTREF truncated record"))?;data=&data[4+len..];
   let (key,show)=header(p,s)?;let hidden=anchored&&j==usize::from(first);if key!=(first&&j==0)||show==hidden{return Err(bad("VP8 ALTREF record schedule"))}
   let f=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||d.decode(p))).map_err(|_|bad("VP8 ALTREF reconstruct panic"))?.map_err(|_|bad("VP8 ALTREF reconstruct failed"))?;
   if hidden{if f.is_some(){return Err(bad("VP8 ALTREF unexpected hidden output"))}continue}
   let f=f.ok_or_else(||bad("VP8 ALTREF missing output"))?;if (f.width,f.height,f.y_stride,f.uv_stride,f.horizontal_scale,f.vertical_scale,f.y.len(),f.u.len(),f.v.len())!=(w as usize,h as usize,w as usize,w as usize/2,0,0,z,z/4,z/4){return Err(bad("VP8 ALTREF reconstruction geometry"))}
   out.extend_from_slice(&f.y);out.extend_from_slice(&f.u);out.extend_from_slice(&f.v);
  }
 }
 if !data.is_empty()||out.len()!=n*s.bytes()?{return Err(bad("VP8 ALTREF reconstruction extent"))}Ok(out)
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn delayed_group_backpressure_tail_reset(){
 let s=VideoShape{width:16,height:16,format:PixelId::Yuv420p8};let b=MemoryBudget::new(16<<20);
 let mut e=Session::new(s,b.clone()).unwrap();let f=|i,ep|canonical_frame(s,"vp8",StreamId(1),Epoch(ep),Some(Timestamp::new(i,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&[128;384]).unwrap()).unwrap();
 e.submit(&f(-3,4)).unwrap();assert!(e.finish().is_err());assert!(matches!(e.receive().unwrap(),PullOutcome::NeedInput));assert!(e.submit(&f(-1,4)).is_err());for i in -2..=0{e.submit(&f(i,4)).unwrap();}
 assert!(matches!(e.submit(&f(1,4)).unwrap(),SubmitStatus::NeedOutput));for expected in [Some(-3),None,Some(-2),Some(-1),Some(0)]{let PullOutcome::Item(p)=e.receive().unwrap()else{panic!("AU")};assert_eq!(p.pts().map(|t|t.ticks()),expected);assert!(p.dts().is_none());}
 e.submit(&f(1,4)).unwrap();assert!(matches!(e.receive().unwrap(),PullOutcome::NeedInput));e.finish().unwrap();let PullOutcome::Item(p)=e.receive().unwrap()else{panic!("tail")};assert_eq!(p.pts().unwrap().ticks(),1);assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));e.discard(Epoch(5)).unwrap();assert!(matches!(e.submit(&f(0,5)).unwrap(),SubmitStatus::Accepted));}
}
