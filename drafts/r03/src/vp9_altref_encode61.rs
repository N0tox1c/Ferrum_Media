//! Native VP9 Profile 0 ALTREF lookahead group4 or group8; group8 has a closed GOP16 with key renewal.
//! Fixed qindex 1, optional adaptive motion-gated ALTREF with temporal prefilter, strict one shown frame per packet.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use rusty_vp9::{Vp9Encoder,Vp9EncoderConfig,Error};
use std::collections::VecDeque;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
enum Mode{Group4,Group8Gop16,Adaptive8Gop16}
impl Mode{
 fn provider(self)->&'static str{match self{Self::Group4=>"rusty_vp9.vp9.altref-group4.encode",Self::Group8Gop16=>"rusty_vp9.vp9.altref-group8-gop16.encode",Self::Adaptive8Gop16=>"rusty_vp9.vp9.adaptive-altref-group8-gop16.encode"}}
 fn profile(self)->&'static str{match self{Self::Group4=>"altref-group4",Self::Group8Gop16=>"altref-group8-gop16",Self::Adaptive8Gop16=>"adaptive-altref-group8-gop16"}}
 fn lag(self)->usize{match self{Self::Group4=>4,Self::Group8Gop16|Self::Adaptive8Gop16=>8}}
 fn max_frames(self)->usize{match self{Self::Group4=>16,Self::Group8Gop16|Self::Adaptive8Gop16=>32}}
 fn key_interval(self)->u32{match self{Self::Group4=>0,Self::Group8Gop16|Self::Adaptive8Gop16=>16}}
 fn key(self,i:usize)->bool{i==0||(self!=Self::Group4&&i%16==0)}
}
const MAX_PACKET:usize=512*1024;
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&(16..=128).contains(&s.width)&&(16..=128).contains(&s.height)&&s.width%8==0&&s.height%8==0}
fn shape_for(c:&OpenConfig,mode:Mode)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="vp9"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding!=(CodingHints{profile:Some(ProfileId::Named(mode.profile().into())),..Default::default()}){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};profile(shape).then_some(shape)
}
fn context(mode:Mode)->Result<Vp9Encoder>{
 let mut e=Vp9Encoder::default();e.configure(&Vp9EncoderConfig{qindex:Some(1),lag:Some(mode.lag()),arnr_strength:Some(if mode==Mode::Adaptive8Gop16{1.}else{0.}),lag_motion_thresh:Some(if mode==Mode::Adaptive8Gop16{8.}else{0.}),dispatch_budget_ms:Some(0.),two_pass:false,speed:Some(0),keyframe_interval:Some(mode.key_interval()),chain:Some(true),..Default::default()}).map_err(|_|bad("VP9 ALTREF configure"))?;Ok(e)
}
struct Session{shape:VideoShape,mode:Mode,budget:MemoryBudget,enc:Vp9Encoder,pending:VecDeque<Packet>,origin:Option<(StreamId,Epoch,i64)>,sent:usize,emitted:usize,refs:u8,previous_luma:Vec<u8>,motion_sum:u64,motion_count:u64,ended:bool,failed:bool}
impl Session{
 fn new(s:VideoShape,budget:MemoryBudget,mode:Mode)->Result<Self>{if !profile(s){return Err(no("VP9 ALTREF geometry"))}Ok(Self{shape:s,mode,budget,enc:context(mode)?,pending:Default::default(),origin:None,sent:0,emitted:0,refs:0,previous_luma:Vec::new(),motion_sum:0,motion_count:0,ended:false,failed:false})}
 // A forced group, or an active adaptive group, has exactly one hidden ALTREF
 // and one show-existing. Low-motion groups and 1/2-frame tails are plain P.
 // The adaptive threshold is a backend policy, not normative VP9 syntax.
 fn drain(&mut self,n:usize,flush:bool,id:(StreamId,Epoch,i64))->Result<()>{
  let use_arf=n>=3&&(self.mode!=Mode::Adaptive8Gop16||self.motion_sum>=8*self.motion_count);let first=self.mode.key(self.emitted);let mut refs=if first&&n>0{0}else{self.refs};
  let mut q=VecDeque::new();
  for j in 0..n{
   let got=self.enc.next_packet().map_err(|_|bad("VP9 ALTREF packet count"))?;
   let tu=crate::vp9_temporal_decode32::header(&got.data,self.shape,refs)?;refs=tu.refs;
   let key=first&&j==0;let hidden=use_arf&&j==usize::from(first);let existing=use_arf&&j+1==n;
   if got.pts.is_some()||got.keyframe!=key||tu.key!=key||tu.hidden!=usize::from(hidden)||tu.existing!=existing{return Err(bad("VP9 ALTREF temporal schedule mismatch"))}
   let pts=Timestamp::new(id.2.checked_add((self.emitted+j)as i64).ok_or_else(||cap("VP9 ALTREF PTS"))?,clock());
   q.push_back(Packet::new(id.0,id.1,SharedBytes::copy_from_slice(&self.budget,&got.data)?,PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?);
  }
  if !(if flush{matches!(self.enc.next_packet(),Err(Error::Eof))}else{matches!(self.enc.next_packet(),Err(Error::Again))}){return Err(bad("VP9 ALTREF excess packet"))}
  self.previous_luma.clear();self.motion_sum=0;self.motion_count=0;self.refs=refs;self.emitted+=n;self.pending.extend(q);Ok(())
 }
}
impl CodecBackend<Frame,Packet> for Session{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.failed||self.ended{return Err(state("VP9 ALTREF sealed/failed"))}if !self.pending.is_empty(){return Ok(SubmitStatus::NeedOutput)}if self.sent>=self.mode.max_frames(){return Err(cap("VP9 ALTREF frame cap"))}
  let Frame::Video(v)=f else{return Err(no("VP9 ALTREF CPU video"))};
  if v.presentation().is_some()||v.desc().color!=crate::video::color_for("vp9")||!f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){return Err(no("VP9 ALTREF metadata"))}
  let t=f.pts().ok_or_else(||no("VP9 ALTREF PTS"))?;
  if t.base()!=clock()||f.duration()!=Some(Timestamp::new(1,clock())){return Err(no("VP9 ALTREF exact 25fps"))}
  let id=self.origin.unwrap_or((f.stream(),f.epoch(),t.ticks()));if (id.0,id.1)!=(f.stream(),f.epoch())||id.2.checked_add(self.sent as i64)!=Some(t.ticks())||t.ticks().checked_add(1).is_none(){return Err(no("VP9 ALTREF continuity"))}
  if 128*self.shape.bytes()?+self.mode.lag()*MAX_PACKET>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("VP9 ALTREF working memory quota"))}
  let raw=copy_tight(v,self.shape)?;let(w,h)=(self.shape.width as usize,self.shape.height as usize);let z=w*h;
  if self.mode==Mode::Adaptive8Gop16{
   // Independently classify each group from exact visible luma samples;
   // widths/heights are 8-aligned so backend padding does not affect motion.
   if !self.previous_luma.is_empty(){for (&a,&b) in raw[..z].iter().zip(&self.previous_luma).step_by(37){self.motion_sum+=u64::from(a.abs_diff(b));self.motion_count+=1;}}
   self.previous_luma.clear();self.previous_luma.extend_from_slice(&raw[..z]);
  }
  self.failed=true;
  std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.enc.push_frame([&raw[..z],&raw[z..z+z/4],&raw[z+z/4..]],[w,w/2,w/2],w as u32,h as u32))).map_err(|_|bad("VP9 ALTREF panic"))?.map_err(|_|bad("VP9 ALTREF push"))?;
  self.sent+=1;self.origin=Some(id);
  if self.sent%self.mode.lag()==0{self.drain(self.mode.lag(),false,id)?}else if !matches!(self.enc.next_packet(),Err(Error::Again)){return Err(bad("VP9 ALTREF premature packet"))}
  self.failed=false;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{if self.failed{return Err(state("VP9 ALTREF failed"))}Ok(match self.pending.pop_front(){Some(p)=>PullOutcome::Item(p),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{if self.ended||self.failed{return Err(state("VP9 ALTREF sealed/failed"))}if self.sent<self.mode.lag(){return Err(no("VP9 ALTREF requires a complete group"))}
  if self.sent!=self.emitted&&128*self.shape.bytes()?+self.mode.lag()*MAX_PACKET>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("VP9 ALTREF flush working memory quota"))}
  self.failed=true;
  std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.enc.flush())).map_err(|_|bad("VP9 ALTREF flush panic"))?;
  self.drain(self.sent-self.emitted,true,self.origin.ok_or_else(||bad("VP9 ALTREF missing origin"))?)?;
  self.ended=true;self.failed=false;Ok(())
 }
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Session::new(self.shape,self.budget.clone(),self.mode)?;Ok(())}
}
struct Native(MemoryBudget,Mode);
impl EncodeFactory for Native{fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c,self.1).is_some(){Support::Supported}else{Support::Unsupported})}fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(Session::new(shape_for(c,self.1).ok_or_else(||no("VP9 ALTREF config"))?,self.0.clone(),self.1)?))}}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for mode in [Mode::Group4,Mode::Group8Gop16,Mode::Adaptive8Gop16]{b.register(Capability::new(mode.provider().into(),"vp9".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.4.0".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone(),mode))))?;}Ok(())}
fn cfg(s:VideoShape,mode:Mode)->Result<OpenConfig>{use fm_core::params::{CodecParams,CodedSize,VideoParams};use fm_core::provider::BackendPolicy;use fm_core::stream::StreamOptions;OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"vp9",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(mode.profile().into())),..Default::default()}}),..Default::default()})?,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)}
/// Output one BE32 length-prefixed temporal unit per input frame.
pub fn fixture(w:u32,h:u32,n:usize,input:&[u8])->Result<Vec<u8>>{fixture_mode(w,h,n,input,false)}
pub fn fixture_mode(w:u32,h:u32,n:usize,input:&[u8],group8:bool)->Result<Vec<u8>>{
 fixture_profile(w,h,n,input,if group8{Mode::Group8Gop16}else{Mode::Group4})
}
pub fn fixture_adaptive(w:u32,h:u32,n:usize,input:&[u8])->Result<Vec<u8>>{fixture_profile(w,h,n,input,Mode::Adaptive8Gop16)}
fn fixture_profile(w:u32,h:u32,n:usize,input:&[u8],mode:Mode)->Result<Vec<u8>>{
 use fm_core::codec::{Encoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};
 if !profile(s)||!(mode.lag()..=mode.max_frames()).contains(&n)||s.bytes()?.checked_mul(n)!=Some(input.len()){return Err(no("VP9 ALTREF fixture geometry/count/extent"))}
 let budget=MemoryBudget::new(16*1024*1024);let cat=crate::catalog(&budget)?;let c=cfg(s,mode)?;let sel=cat.select(&c)?;if sel.capability().id()!=mode.provider(){return Err(state("wrong VP9 ALTREF provider"))}let Instance::Encode(mut e)=sel.open()?.instance else{return Err(state("VP9 ALTREF missing provider"))};
 let mut out=Vec::new();let mut emitted=0;
 let mut append=|p:Packet|->Result<()>{let t=Timestamp::new(emitted as i64-7,clock());if p.pts()!=Some(t)||p.dts()!=Some(t)||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().key!=mode.key(emitted)||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0){return Err(bad("VP9 ALTREF output timing"))}out.extend_from_slice(&(p.payload().len()as u32).to_be_bytes());out.extend_from_slice(p.payload().as_slice());emitted+=1;Ok(())};
 for(i,pixels)in input.chunks_exact(s.bytes()?).enumerate(){let f=canonical_frame(s,"vp9",StreamId(0),Epoch(0),Some(Timestamp::new(i as i64-7,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&budget,pixels)?)?;if !matches!(e.push(f).map_err(|p|p.error)?,PushOutcome::Accepted){return Err(state("VP9 ALTREF blocked"))}loop{match e.pull()?{PullOutcome::Item(p)=>append(p)?,PullOutcome::NeedInput=>break,PullOutcome::Eof=>return Err(state("VP9 ALTREF early EOF"))}}}
 e.finish()?;loop{match e.pull()?{PullOutcome::Item(p)=>append(p)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("VP9 ALTREF flush incomplete"))}}if emitted!=n{return Err(bad("VP9 ALTREF output count"))}Ok(out)
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn adaptive_group_threshold_and_reset(){
  let s=VideoShape{width:16,height:16,format:PixelId::Yuv420p8};
  let b=MemoryBudget::new(16<<20);
  let c=cfg(s,Mode::Adaptive8Gop16).unwrap();assert_eq!(crate::catalog(&b).unwrap().select(&c).unwrap().capability().id(),Mode::Adaptive8Gop16.provider());
  let mut e=Session::new(s,b.clone(),Mode::Adaptive8Gop16).unwrap();
  let mut refs=0;
  for group in 0..3{
   for i in 0..8 {
    let v=128+if i%2==0{0}else{[7,8,7][group]};
    let f=canonical_frame(s,"vp9",StreamId(0),Epoch(1),Some(Timestamp::new((group*8+i)as i64,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&[v;384]).unwrap()).unwrap();
    assert_eq!(e.submit(&f).unwrap(),SubmitStatus::Accepted);
   }
   if group%2==0{refs=0;}let mut hidden=0;
   for _ in 0..8{let PullOutcome::Item(p)=e.receive().unwrap()else{panic!("missing packet")};let h=crate::vp9_temporal_decode32::header(p.payload().as_slice(),s,refs).unwrap();refs=h.refs;hidden+=h.hidden;}
   assert_eq!(hidden,usize::from(group==1));
  }
  e.finish().unwrap();assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));e.discard(Epoch(2)).unwrap();assert!(e.previous_luma.is_empty());
 }
 #[test]fn group8_renewal_registry_and_backpressure(){
  let s=VideoShape{width:16,height:16,format:PixelId::Yuv420p8};
  let b=MemoryBudget::new(16<<20);
  let c=cfg(s,Mode::Group8Gop16).unwrap();assert!(shape_for(&c,Mode::Group4).is_none());
  assert_eq!(crate::catalog(&b).unwrap().select(&c).unwrap().capability().id(),Mode::Group8Gop16.provider());
  let mut e=Session::new(s,b.clone(),Mode::Group8Gop16).unwrap();
  let f=|i|canonical_frame(s,"vp9",StreamId(0),Epoch(1),Some(Timestamp::new(i,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&[128;384]).unwrap()).unwrap();
  for group in 0..3 {
   for i in 0..8{assert_eq!(e.submit(&f(group*8+i)).unwrap(),SubmitStatus::Accepted);}
   assert_eq!(e.submit(&f((group+1)*8)).unwrap(),SubmitStatus::NeedOutput);
   for i in 0..8{let PullOutcome::Item(p)=e.receive().unwrap()else{panic!("missing packet")};assert_eq!(p.flags().key,Mode::Group8Gop16.key((group*8+i)as usize));}
  }
  e.finish().unwrap();assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));
  e.discard(Epoch(2)).unwrap();assert_eq!(e.mode,Mode::Group8Gop16);
 }
 #[test]fn delayed_group_backpressure_tail_reset(){
 let s=VideoShape{width:16,height:16,format:PixelId::Yuv420p8};let b=MemoryBudget::new(16<<20);
 let mut e=Session::new(s,b.clone(),Mode::Group4).unwrap();let f=|i,ep|canonical_frame(s,"vp9",StreamId(1),Epoch(ep),Some(Timestamp::new(i,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&[128;384]).unwrap()).unwrap();
 e.submit(&f(-3,4)).unwrap();assert!(e.finish().is_err());assert!(matches!(e.receive().unwrap(),PullOutcome::NeedInput));assert!(e.submit(&f(-1,4)).is_err());for i in -2..=0{e.submit(&f(i,4)).unwrap();}
 assert!(matches!(e.submit(&f(1,4)).unwrap(),SubmitStatus::NeedOutput));for i in -3..=0{let PullOutcome::Item(p)=e.receive().unwrap()else{panic!("AU")};assert_eq!(p.pts().unwrap().ticks(),i);}
 e.submit(&f(1,4)).unwrap();assert!(matches!(e.receive().unwrap(),PullOutcome::NeedInput));e.finish().unwrap();let PullOutcome::Item(p)=e.receive().unwrap()else{panic!("tail")};assert_eq!(p.pts().unwrap().ticks(),1);assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));e.discard(Epoch(5)).unwrap();assert!(matches!(e.submit(&f(0,5)).unwrap(),SubmitStatus::Accepted));}
}
