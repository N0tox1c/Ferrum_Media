//! Native HEVC Main progressive 4:2:0 8-bit, closed dyadic mini-GOP8.
//! One leading IDR, then each [P8,B4,B2,B1,B3,B6,B5,B7] interval. Fixed QP12,
//! exact 25fps display timestamps and decode-order DTS. No partial final
//! mini-GOP, no rate control, no interlaced, crop, or metadata claims.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use oxideav_h265::encoder::{pyramid::{PyramidEncoder,PyramidAu},inter::YuvFrame};
use std::collections::VecDeque;
pub const MAX_FRAMES:usize=33;
const MAX_PACKET:usize=512*1024;
const ENC:&str="oxideav-h265.hevc.pyramid8.encode";
const PROFILE:&str="hierarchical-b8";
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&(16..=128).contains(&s.width)&&(16..=128).contains(&s.height)&&s.width%16==0&&s.height%16==0}
fn rank(i:usize)->usize{if i==0{0}else{((i-1)/8)*8+[8,4,2,1,3,6,5,7][(i-1)%8]}}
fn shape_for(c:&OpenConfig)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="hevc"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding!=(CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};profile(shape).then_some(shape)
}
fn backend(s:VideoShape)->Result<PyramidEncoder>{PyramidEncoder::new(s.width as usize,s.height as usize,12,8).map(|p|p.with_refs(1).with_layer_qp_step(1).with_frame_rate(25,1)).map_err(|_|bad("HEVC pyramid initialization"))}
struct Session{shape:VideoShape,budget:MemoryBudget,enc:PyramidEncoder,pending:VecDeque<Packet>,origin:Option<(StreamId,Epoch,i64)>,sent:usize,produced:usize,ended:bool,failed:bool}
impl Session {
 fn new(shape:VideoShape,budget:MemoryBudget)->Result<Self>{Ok(Self{shape,budget,enc:backend(shape)?,pending:Default::default(),origin:None,sent:0,produced:0,ended:false,failed:false})}
 fn harvest(&mut self,aus:Vec<PyramidAu>,id:(StreamId,Epoch,i64))->Result<()> {
  for au in aus {let i=self.produced;let r=rank(i);if au.display_order!=r||r>=self.sent||au.keyframe!=(i==0)||au.layer!=if i==0{0}else{[0,1,2,3,3,2,3,3][(i-1)%8]}||au.au.len()<6||au.au.len()>MAX_PACKET||(!au.au.starts_with(&[0,0,0,1])&&!au.au.starts_with(&[0,0,1])){return Err(bad("HEVC pyramid backend violated schedule/packet profile"))}
   let pts=Timestamp::new(id.2.checked_add(r as i64).ok_or_else(||cap("HEVC pyramid PTS overflow"))?,clock());let dts=Timestamp::new(id.2.checked_sub(3).and_then(|x|x.checked_add(i as i64)).ok_or_else(||cap("HEVC pyramid DTS overflow"))?,clock());
   let p=Packet::new(id.0,id.1,SharedBytes::copy_from_slice(&self.budget,&au.au)?,PacketHeader{pts:Some(pts),dts:Some(dts),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key:au.keyframe,..Default::default()},..Default::default()},Default::default())?;
   self.pending.push_back(p);self.produced+=1;
  }Ok(())
 }
}
impl CodecBackend<Frame,Packet> for Session{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.failed||self.ended{return Err(state("HEVC pyramid sealed/failed"))}if !self.pending.is_empty(){return Ok(SubmitStatus::NeedOutput)}if self.sent>=MAX_FRAMES{return Err(cap("HEVC pyramid frame cap"))}
  let Frame::Video(v)=f else{return Err(no("HEVC pyramid CPU video required"))};if v.presentation().is_some()||v.desc().color!=crate::video::color_for("hevc")||!f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){return Err(no("HEVC pyramid metadata unsupported"))}
  let t=f.pts().ok_or_else(||no("HEVC pyramid PTS required"))?;if t.base()!=clock()||f.duration()!=Some(Timestamp::new(1,clock())){return Err(no("HEVC pyramid exact 25fps"))}
  let id=self.origin.unwrap_or((f.stream(),f.epoch(),t.ticks()));if (id.0,id.1)!=(f.stream(),f.epoch())||id.2.checked_add(self.sent as i64)!=Some(t.ticks())||id.2.checked_sub(3).is_none()||t.ticks().checked_add(1).is_none(){return Err(no("HEVC pyramid timestamp discontinuity/overflow"))}
  if 16*self.shape.bytes()?+8*MAX_PACKET>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("HEVC pyramid quota"))}
  let raw=copy_tight(v,self.shape)?;let n=self.shape.width as usize*self.shape.height as usize;
  self.failed=true;let aus=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.enc.encode_frame(&YuvFrame{y:&raw[..n],cb:&raw[n..n+n/4],cr:&raw[n+n/4..]}))).map_err(|_|bad("HEVC pyramid backend panic"))?.map_err(|_|bad("HEVC pyramid backend encode"))?;
  let wanted=if self.sent==0{1}else if self.sent%8==0{8}else{0};if aus.len()!=wanted{return Err(bad("HEVC pyramid backend output count"))}self.sent+=1;self.harvest(aus,id)?;self.origin=Some(id);self.failed=false;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{if self.failed{return Err(state("HEVC pyramid failed"))}Ok(match self.pending.pop_front(){Some(p)=>PullOutcome::Item(p),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{if self.ended||self.failed{return Err(state("HEVC pyramid sealed/failed"))}if self.sent<9||(self.sent-1)%8!=0||self.produced!=self.sent{return Err(no("HEVC pyramid requires complete mini-GOP8"))}self.failed=true;let unexpected=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.enc.flush())).map_err(|_|bad("HEVC pyramid flush panic"))?;if !unexpected.is_empty(){return Err(bad("HEVC pyramid unexpected drain output"))}self.ended=true;self.failed=false;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Session::new(self.shape,self.budget.clone())?;Ok(())}
}
struct Native(MemoryBudget);
impl EncodeFactory for Native{fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c).is_some(){Support::Supported}else{Support::Unsupported})}fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(Session::new(shape_for(c).ok_or_else(||no("HEVC pyramid configuration"))?,self.0.clone())?))}}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ENC.into(),"hevc".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.0.15".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())}
fn cfg(s:VideoShape)->Result<OpenConfig>{use fm_core::params::{CodecParams,CodedSize,VideoParams};use fm_core::provider::BackendPolicy;use fm_core::stream::StreamOptions;OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"hevc",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)}
/// Output records: i64 PTS, i64 DTS, key byte, u32 length, AU (BE).
pub fn fixture(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
 use fm_core::codec::{Encoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};if !profile(s)||!(9..=MAX_FRAMES).contains(&count)||(count-1)%8!=0||s.bytes()?.checked_mul(count)!=Some(input.len()){return Err(no("HEVC pyramid fixture profile/extent"))}
 let budget=MemoryBudget::new(16*1024*1024);let cat=crate::catalog(&budget)?;let c=cfg(s)?;let sel=cat.select(&c)?;if sel.capability().id()!=ENC{return Err(state("wrong HEVC pyramid provider"))}let Instance::Encode(mut e)=sel.open()?.instance else{return Err(state("missing HEVC pyramid provider"))};let mut out=Vec::new();let mut emitted=0;
 let mut append=|p:Packet|->Result<()>{let t=rank(emitted) as i64-7;let d=emitted as i64-10;if p.pts()!=Some(Timestamp::new(t,clock()))||p.dts()!=Some(Timestamp::new(d,clock()))||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().key!=(emitted==0)||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0){return Err(state("HEVC pyramid output timeline"))}out.extend_from_slice(&t.to_be_bytes());out.extend_from_slice(&d.to_be_bytes());out.push(u8::from(p.flags().key));out.extend_from_slice(&(p.payload().len() as u32).to_be_bytes());out.extend_from_slice(p.payload().as_slice());emitted+=1;Ok(())};
 for (i,pixels) in input.chunks_exact(s.bytes()?).enumerate(){let f=canonical_frame(s,"hevc",StreamId(0),Epoch(0),Some(Timestamp::new(i as i64-7,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&budget,pixels)?)?;if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("HEVC pyramid blocked"))}loop{match e.pull()?{PullOutcome::Item(p)=>append(p)?,PullOutcome::NeedInput=>break,PullOutcome::Eof=>return Err(state("HEVC pyramid premature EOF"))}}}
 e.finish()?;if !matches!(e.pull()?,PullOutcome::Eof)||emitted!=count{return Err(state("HEVC pyramid final count"))}Ok(out)
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn pressure_and_partial_finish(){let s=VideoShape{width:16,height:16,format:PixelId::Yuv420p8};let b=MemoryBudget::new(16*1024*1024);let mut e=Session::new(s,b.clone()).unwrap();let f=|i,ep|canonical_frame(s,"hevc",StreamId(1),Epoch(ep),Some(Timestamp::new(i,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&[128;384]).unwrap()).unwrap();assert!(matches!(e.submit(&f(-3,4)).unwrap(),SubmitStatus::Accepted));assert!(matches!(e.submit(&f(-2,4)).unwrap(),SubmitStatus::NeedOutput));let PullOutcome::Item(p)=e.receive().unwrap()else{panic!("IDR")};assert_eq!(p.dts().unwrap().ticks(),-6);assert!(e.finish().is_err());assert!(e.submit(&f(-1,4)).is_err());for i in -2..6{assert!(matches!(e.submit(&f(i,4)).unwrap(),SubmitStatus::Accepted));}e.finish().unwrap();for i in [5,1,-1,-2,0,3,2,4]{let PullOutcome::Item(p)=e.receive().unwrap()else{panic!("AU")};assert_eq!(p.pts().unwrap().ticks(),i);}assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));e.discard(Epoch(5)).unwrap();assert!(matches!(e.submit(&f(0,5)).unwrap(),SubmitStatus::Accepted));}
 #[test]fn real_bidirectional_mode_selection(){let s=VideoShape{width:64,height:48,format:PixelId::Yuv420p8};let mut enc=backend(s).unwrap();let mut order=Vec::new();let mut bi=0;for i in 0..9{let y:Vec<u8>=(0..48).flat_map(|y|(0..64).map(move|x|(16+(x*2+y*3+i*2)%220)as u8)).collect();let cb:Vec<u8>=(0..24).flat_map(|y|(0..32).map(move|x|(32+(x*3+y*2+i)%188)as u8)).collect();let cr:Vec<u8>=(0..24).flat_map(|y|(0..32).map(move|x|(48+(x as i32*2-y as i32*3-i as i32).rem_euclid(173))as u8)).collect();for au in enc.encode_frame(&YuvFrame{y:&y,cb:&cb,cr:&cr}).unwrap(){order.push(au.display_order);bi+=au.stats.bi;}}assert_eq!(order,[0,8,4,2,1,3,6,5,7]);assert!(bi>0,"fixture must actually elect bidirectional motion");}

 #[test]fn schedule_is_permutation_and_dts_precedes_pts(){for g in 0..4{let mut p:Vec<_>=(1+8*g..=8+8*g).map(rank).collect();p.sort_unstable();assert_eq!(p,(1+8*g..=8+8*g).collect::<Vec<_>>());}for i in 0..MAX_FRAMES {assert!(rank(i)+3>=i);}assert!((0..MAX_FRAMES).any(|i|rank(i)+3==i));}

}
