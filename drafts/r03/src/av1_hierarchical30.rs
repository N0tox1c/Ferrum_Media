//! Bounded Main-profile AV1 hierarchical encoder; each packet is one temporal unit,
//! with one displayed frame and optionally earlier-decoded hidden reference frames.
//! PTS/DTS describe the temporal unit, not individual internal coded frames.
use crate::video::{VideoShape,copy_tight,canonical_frame};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use rav1e::prelude::{Config,Context,EncoderConfig,EncoderStatus,FrameType,PixelRange,Rational};
use std::collections::VecDeque;
use std::panic::{catch_unwind,AssertUnwindSafe};
const MAX_PACKET:usize=512*1024;
pub const MAX_FRAMES:usize=32;
const ENC:&str="rav1e.av1.hierarchical.encode";
const PROFILE:&str="hierarchical-gop8";
const ENC10:&str="rav1e.av1.hierarchical10.encode";
const PROFILE10:&str="hierarchical-gop8-10bit";
const ENC444:&str="rav1e.av1.hierarchical444.encode";
const PROFILE444:&str="hierarchical-gop8-444";
const ENC42210:&str="rav1e.av1.hierarchical42210.encode";
const PROFILE42210:&str="hierarchical-gop8-42210";
const ENCGRAY12:&str="rav1e.av1.hierarchicalgray12.encode";
const PROFILEGRAY12:&str="hierarchical-gop8-gray12";
const ENCGRAY10:&str="rav1e.av1.hierarchicalgray10.encode";
const PROFILEGRAY10:&str="hierarchical-gop8-gray10";
const ENCGRAY8:&str="rav1e.av1.hierarchicalgray8.encode";
const PROFILEGRAY8:&str="hierarchical-gop8-gray8";
const ENC44412:&str="rav1e.av1.hierarchical44412.encode";
const PROFILE44412:&str="hierarchical-gop8-44412";
const ENC42012:&str="rav1e.av1.hierarchical42012.encode";
const PROFILE42012:&str="hierarchical-gop8-42012";
const GOP:usize=8;
pub(crate) const GOP16:usize=16;
pub(crate) const GOP32:usize=32;
pub(crate) fn gop16_profile(pixel:PixelId)->Option<&'static str>{match pixel{
 PixelId::Yuv420p10Le=>Some("hierarchical-gop16-10bit"),PixelId::Yuv420p12Le=>Some("hierarchical-gop16-42012"),PixelId::Yuv444p12Le=>Some("hierarchical-gop16-44412"),PixelId::Yuv420p8=>Some("hierarchical-gop16-4208"),PixelId::Yuv444p8=>Some("hierarchical-gop16-4448"),PixelId::Yuv422p10Le=>Some("hierarchical-gop16-42210"),PixelId::Gray8=>Some("hierarchical-gop16-gray8"),PixelId::Gray10Le=>Some("hierarchical-gop16-gray10"),PixelId::Gray12Le=>Some("hierarchical-gop16-gray12"),_=>None,
}}
fn gop16_id(pixel:PixelId)->Option<&'static str>{match pixel{
 PixelId::Yuv420p10Le=>Some("rav1e.av1.hierarchical-gop16-10bit.encode"),PixelId::Yuv420p12Le=>Some("rav1e.av1.hierarchical-gop16-42012.encode"),PixelId::Yuv444p12Le=>Some("rav1e.av1.hierarchical-gop16-44412.encode"),PixelId::Yuv420p8=>Some("rav1e.av1.hierarchical-gop16-4208.encode"),PixelId::Yuv444p8=>Some("rav1e.av1.hierarchical-gop16-4448.encode"),PixelId::Yuv422p10Le=>Some("rav1e.av1.hierarchical-gop16-42210.encode"),PixelId::Gray8=>Some("rav1e.av1.hierarchical-gop16-gray8.encode"),PixelId::Gray10Le=>Some("rav1e.av1.hierarchical-gop16-gray10.encode"),PixelId::Gray12Le=>Some("rav1e.av1.hierarchical-gop16-gray12.encode"),_=>None,
}}
pub(crate) fn gop32_profile(pixel:PixelId)->Option<&'static str>{match pixel{
 PixelId::Yuv420p8=>Some("hierarchical-gop32-4208"),PixelId::Yuv420p10Le=>Some("hierarchical-gop32-42010"),PixelId::Yuv420p12Le=>Some("hierarchical-gop32-42012"),PixelId::Yuv422p10Le=>Some("hierarchical-gop32-42210"),PixelId::Yuv444p8=>Some("hierarchical-gop32-4448"),PixelId::Yuv444p12Le=>Some("hierarchical-gop32-44412"),PixelId::Gray8=>Some("hierarchical-gop32-gray8"),PixelId::Gray10Le=>Some("hierarchical-gop32-gray10"),PixelId::Gray12Le=>Some("hierarchical-gop32-gray12"),_=>None,
}}
fn gop32_id(pixel:PixelId)->Option<&'static str>{match pixel{
 PixelId::Yuv420p8=>Some("rav1e.av1.hierarchical-gop32-4208.encode"),PixelId::Yuv420p10Le=>Some("rav1e.av1.hierarchical-gop32-42010.encode"),PixelId::Yuv420p12Le=>Some("rav1e.av1.hierarchical-gop32-42012.encode"),PixelId::Yuv422p10Le=>Some("rav1e.av1.hierarchical-gop32-42210.encode"),PixelId::Yuv444p8=>Some("rav1e.av1.hierarchical-gop32-4448.encode"),PixelId::Yuv444p12Le=>Some("rav1e.av1.hierarchical-gop32-44412.encode"),PixelId::Gray8=>Some("rav1e.av1.hierarchical-gop32-gray8.encode"),PixelId::Gray10Le=>Some("rav1e.av1.hierarchical-gop32-gray10.encode"),PixelId::Gray12Le=>Some("rav1e.av1.hierarchical-gop32-gray12.encode"),_=>None,
}}
pub(crate) const GOP32_FORMATS:[PixelId;9]=[PixelId::Yuv420p8,PixelId::Yuv420p10Le,PixelId::Yuv420p12Le,PixelId::Yuv422p10Le,PixelId::Yuv444p8,PixelId::Yuv444p12Le,PixelId::Gray8,PixelId::Gray10Le,PixelId::Gray12Le];
pub(crate) fn frame_cap(gop:usize)->usize{match gop{GOP32=>96,GOP16=>64,_=>MAX_FRAMES}}


fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn internal(m:&'static str)->MediaError{MediaError::new(ErrorKind::Internal,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{matches!(s.format,PixelId::Yuv420p8|PixelId::Yuv420p10Le|PixelId::Yuv444p8|PixelId::Yuv422p10Le|PixelId::Yuv420p12Le|PixelId::Gray8|PixelId::Gray10Le|PixelId::Gray12Le|PixelId::Yuv444p12Le)&&(16..=160).contains(&s.width)&&(16..=128).contains(&s.height)&&s.width%2==0&&s.height%2==0}
#[cfg(test)]fn shape_for(c:&OpenConfig)->Option<VideoShape>{shape_for_gop(c,GOP)}
fn shape_for_gop(c:&OpenConfig,gop:usize)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="av1"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some(){return None}let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};(profile(shape)&&matches!(&p.coding.profile, Some(ProfileId::Named(x)) if Some(x.as_str())==if gop==GOP32{gop32_profile(shape.format)}else if gop==GOP16{gop16_profile(shape.format)}else{Some(match shape.format {PixelId::Yuv420p10Le=>PROFILE10,PixelId::Yuv444p8=>PROFILE444,PixelId::Yuv422p10Le=>PROFILE42210,PixelId::Gray12Le=>PROFILEGRAY12,PixelId::Gray10Le=>PROFILEGRAY10,PixelId::Gray8=>PROFILEGRAY8,PixelId::Yuv444p12Le=>PROFILE44412,PixelId::Yuv420p12Le=>PROFILE42012,_=>PROFILE})})).then_some(shape)
}
fn context<T:rav1e::prelude::Pixel>(s:VideoShape,gop:usize)->Result<Context<T>>{
 if !profile(s){return Err(no("AV1 hierarchical shape"))}
 let mut e=EncoderConfig::with_speed_preset(10);e.width=s.width as usize;e.height=s.height as usize;e.bit_depth=crate::av1_encode::bit_depth(s);e.pixel_range=PixelRange::Limited;e.chroma_sampling=crate::av1_encode::sampling(s);
 e.still_picture=false;e.enable_timing_info=true;e.time_base=Rational::new(1,25);e.low_latency=false;e.min_key_frame_interval=gop as u64;e.max_key_frame_interval=gop as u64;e.quantizer=24;e.bitrate=0;
 catch_unwind(AssertUnwindSafe(||Config::new().with_encoder_config(e).with_threads(1).new_context())).map_err(|_|internal("rav1e context panic"))?.map_err(|_|internal("rav1e hierarchical initialization"))
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
struct Tu{key:bool,hidden:usize,existing:bool}
/// Inspect only trusted rav1e output; cap packet and OBU lengths and guarantee one shown picture at the end.
fn inspect_profile(mut bytes:&[u8],seq_profile:u8)->Result<Tu>{
 if bytes.is_empty()||bytes.len()>MAX_PACKET{return Err(cap("AV1 TU extent"))}
 let mut got=Tu::default();let mut td=false;let mut seq=false;let mut shown=false;let mut obus=0;
 while let Some((&h,rest))=bytes.split_first(){
  bytes=rest;obus+=1;if obus>16||h&0x87!=2||shown{return Err(internal("AV1 unexpected OBU framing/order"))}
  let mut n=0usize;for i in 0..4{let (&b,r)=bytes.split_first().ok_or_else(||internal("AV1 missing OBU extent"))?;bytes=r;n|=usize::from(b&127)<<(7*i);if b&128==0{break}if i==3{return Err(internal("AV1 OBU extent cap"))}}
  let (p,r)=bytes.split_at_checked(n).ok_or_else(||internal("AV1 truncated OBU"))?;bytes=r;
  match(h>>3)&15{
   2 if obus==1&&p.is_empty()=>td=true,
   1 if td&&obus==2&&!seq&&p.first().is_some_and(|x|x>>3==(seq_profile<<2))=>seq=true,
   3 if td&&!seq&&p.first().is_some_and(|x|x&0x80!=0)=>{got.existing=true;shown=true;}
   6 if td&&!p.is_empty()=>{
    let x=p[0];if x&0x80!=0{return Err(internal("AV1 unexpected frame OBU show-existing"))}
    let ft=(x>>5)&3;let show=x&0x10!=0;
    if ft>1||ft==0&&(!seq||!show||got.hidden!=0)||ft==1&&seq{return Err(internal("AV1 unexpected frame type"))}
    if show{got.key=ft==0;shown=true}else{got.hidden+=1;if got.hidden>4{return Err(internal("AV1 hidden reference cap"))}}
   },
   _=>return Err(internal("AV1 unsupported output OBU")),
  }
 }
 if !td||!shown||seq!=got.key{return Err(internal("AV1 temporal unit missing display or sequence header"))}Ok(got)
}
#[cfg(test)]
fn inspect(bytes:&[u8])->Result<Tu>{inspect_profile(bytes,0)}
#[derive(Clone,Copy)]
struct Meta{stream:StreamId,epoch:Epoch,pts:Timestamp,duration:Timestamp}
struct Session<T:rav1e::prelude::Pixel>{shape:VideoShape,gop:usize,budget:MemoryBudget,ctx:Context<T>,queued:VecDeque<Meta>,sent:usize,returned:usize,origin:Option<(StreamId,Epoch,i64)>,draining:bool,ended:bool,failed:bool}
impl<T:rav1e::prelude::Pixel> Session<T>{
 #[cfg(test)]fn new(s:VideoShape,b:MemoryBudget)->Result<Self>{Self::new_gop(s,b,GOP)}
 fn new_gop(s:VideoShape,b:MemoryBudget,gop:usize)->Result<Self>{Ok(Self{shape:s,gop,budget:b,ctx:context(s,gop)?,queued:VecDeque::new(),sent:0,returned:0,origin:None,draining:false,ended:false,failed:false})}
}
impl<T:rav1e::prelude::Pixel> CodecBackend<Frame,Packet> for Session<T>{
 fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
  if self.failed||self.draining||self.ended{return Err(state("AV1 hierarchical sealed or failed"))}
  if self.sent>=frame_cap(self.gop){return Err(cap("AV1 hierarchical frame cap"))}
  let Frame::Video(video)=frame else{return Err(no("AV1 hierarchical CPU video"))};
  if video.presentation().is_some()||video.desc().color!=crate::av1_encode::color()||!frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(no("AV1 hierarchical frame attributes"))}
  let pts=frame.pts().ok_or_else(||no("AV1 hierarchical PTS required"))?;let duration=frame.duration().ok_or_else(||no("AV1 hierarchical duration required"))?;
  let id=self.origin.unwrap_or((frame.stream(),frame.epoch(),pts.ticks()));
  if pts.base()!=clock()||duration!=Timestamp::new(1,clock())||id.0!=frame.stream()||id.1!=frame.epoch()||id.2.checked_add(self.sent as i64)!=Some(pts.ticks())||pts.ticks().checked_add(1).is_none(){return Err(no("AV1 hierarchical timestamp/identity discontinuity"))}
  // Geometry, queue length and TU extent bound internal work independently of the caller's SharedBytes quota.
  if self.shape.bytes()?+MAX_PACKET>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("AV1 hierarchical quota"))}
  self.queued.try_reserve(1).map_err(|_|cap("AV1 hierarchical metadata allocation"))?;
  let raw=copy_tight(video,self.shape)?;let w=self.shape.width as usize;let h=self.shape.height as usize;
  let bw=if crate::av1_encode::bit_depth(self.shape)>8 {2}else{1};
  if bw==2 && raw.chunks_exact(2).any(|p|p[1]>=(1u8<<(crate::av1_encode::bit_depth(self.shape)-8))){return Err(no("AV1 sample exceeds negotiated depth"))}
  self.failed=true;
  catch_unwind(AssertUnwindSafe(||{
    let mut f=self.ctx.new_frame();if crate::av1_encode::monochrome(self.shape){f.planes[0].copy_from_raw_u8(&raw,w*bw,bw);}else{let (y,uv)=raw.split_at(w*h*bw);let (cw,ch)=crate::av1_encode::chroma_extent(self.shape);let(u,v)=uv.split_at(cw*ch*bw);
    for (p,(src,stride)) in f.planes.iter_mut().zip([(y,w),(u,cw),(v,cw)]){p.copy_from_raw_u8(src,stride*bw,bw);}}
    self.ctx.send_frame(f)
  })).map_err(|_|internal("rav1e hierarchical submit panic"))?.map_err(|_|internal("rav1e hierarchical submit"))?;
  self.queued.push_back(Meta{stream:frame.stream(),epoch:frame.epoch(),pts,duration});self.sent+=1;self.origin=Some(id);self.failed=false;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{
  if self.failed{return Err(state("AV1 hierarchical failed; reset required"))}if self.ended{return Ok(PullOutcome::Eof)}
  if !self.queued.is_empty()&&MAX_PACKET>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("AV1 hierarchical packet quota"))}
  self.failed=true;
  for _ in 0..64{
   let got=catch_unwind(AssertUnwindSafe(||self.ctx.receive_packet())).map_err(|_|internal("rav1e hierarchical receive panic"))?;
   match got{
    Ok(p)=>{
     let m=*self.queued.front().ok_or_else(||internal("AV1 hierarchical output without input"))?;
     let t=inspect_profile(&p.data,crate::av1_decode11::sequence_profile(self.shape) as u8)?;
     if p.input_frameno!=self.returned as u64||t.key!=(self.returned%self.gop==0)||!matches!(p.frame_type,FrameType::KEY|FrameType::INTER)||(p.frame_type==FrameType::KEY)!=t.key{return Err(internal("AV1 hierarchical TU order/type mismatch"))}
     let pkt=Packet::new(m.stream,m.epoch,SharedBytes::copy_from_slice(&self.budget,&p.data)?,PacketHeader{pts:Some(m.pts),dts:Some(m.pts),duration:Some(m.duration),flags:PacketFlags{key:t.key,..Default::default()},..Default::default()},Default::default())?;
     self.queued.pop_front();self.returned+=1;self.failed=false;return Ok(PullOutcome::Item(pkt))
    }
    Err(EncoderStatus::Encoded)=>(),
    Err(EncoderStatus::NeedMoreData) if !self.draining=>{self.failed=false;return Ok(PullOutcome::NeedInput)}
    Err(EncoderStatus::LimitReached) if self.draining&&self.queued.is_empty()&&self.returned==self.sent=>{self.ended=true;self.failed=false;return Ok(PullOutcome::Eof)}
    _=>return Err(internal("AV1 hierarchical unexpected receive status")),
   }
  }Err(internal("AV1 hierarchical receive progress cap"))
 }
 fn finish(&mut self)->Result<()>{if self.draining||self.failed||self.ended{return Err(state("AV1 hierarchical sealed or failed"))}self.failed=true;catch_unwind(AssertUnwindSafe(||self.ctx.send_frame(None))).map_err(|_|internal("rav1e hierarchical drain panic"))?.map_err(|_|internal("rav1e hierarchical drain"))?;self.draining=true;self.failed=false;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.ctx=context(self.shape,self.gop)?;self.queued.clear();self.sent=0;self.returned=0;self.origin=None;self.draining=false;self.ended=false;self.failed=false;Ok(())}
}
struct Native(MemoryBudget, PixelId,usize);
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for_gop(c,self.2).is_some_and(|s|s.format==self.1){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let s=shape_for_gop(c,self.2).filter(|s|s.format==self.1).ok_or_else(||no("AV1 hierarchical configuration"))?;if crate::av1_encode::bit_depth(s)>8{Ok(Box::new(Session::<u16>::new_gop(s,self.0.clone(),self.2)?))}else{Ok(Box::new(Session::<u8>::new_gop(s,self.0.clone(),self.2)?))}}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for (id,fmt) in [(ENC,PixelId::Yuv420p8),(ENC10,PixelId::Yuv420p10Le),(ENC444,PixelId::Yuv444p8),(ENC42210,PixelId::Yuv422p10Le),(ENCGRAY12,PixelId::Gray12Le),(ENCGRAY10,PixelId::Gray10Le),(ENCGRAY8,PixelId::Gray8),(ENC44412,PixelId::Yuv444p12Le),(ENC42012,PixelId::Yuv420p12Le)]{b.register(Capability::new(id.into(),"av1".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.8.1".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone(),fmt,GOP))))?;}for fmt in [PixelId::Yuv420p10Le,PixelId::Yuv420p12Le,PixelId::Yuv444p12Le,PixelId::Yuv420p8,PixelId::Yuv444p8,PixelId::Yuv422p10Le,PixelId::Gray8,PixelId::Gray10Le,PixelId::Gray12Le]{b.register(Capability::new(gop16_id(fmt).unwrap().into(),"av1".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.8.1".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone(),fmt,GOP16))))?;}for fmt in GOP32_FORMATS{b.register(Capability::new(gop32_id(fmt).unwrap().into(),"av1".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.8.1".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone(),fmt,GOP32))))?;}Ok(())}
fn cfg(s:VideoShape,profile:&str)->Result<OpenConfig>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams,CodingHints};use fm_core::provider::BackendPolicy;use fm_core::stream::StreamOptions;
 OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"av1",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(profile.into())),..Default::default()}}),..Default::default()})?,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)
}
pub fn fixture_encode(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Yuv420p8,PROFILE,ENC)}
pub fn fixture_encode10(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Yuv420p10Le,PROFILE10,ENC10)}
pub fn fixture_encode444(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Yuv444p8,PROFILE444,ENC444)}
pub fn fixture_encode42210(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Yuv422p10Le,PROFILE42210,ENC42210)}
pub fn fixture_encode42012(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Yuv420p12Le,PROFILE42012,ENC42012)}
pub fn fixture_encode44412(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Yuv444p12Le,PROFILE44412,ENC44412)}
pub fn fixture_encodegray8(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Gray8,PROFILEGRAY8,ENCGRAY8)}
pub fn fixture_encodegray10(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Gray10Le,PROFILEGRAY10,ENCGRAY10)}
pub fn fixture_encodegray12(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Gray12Le,PROFILEGRAY12,ENCGRAY12)}
pub fn fixture_encode_gop32(w:u32,h:u32,count:usize,input:&[u8],format:PixelId)->Result<Vec<u8>>{
 fixture_gop(w,h,count,input,format,gop32_profile(format).ok_or_else(||no("AV1 GOP32 profile"))?,gop32_id(format).unwrap(),GOP32)
}
pub fn fixture_encode_gop16(w:u32,h:u32,count:usize,input:&[u8],format:PixelId)->Result<Vec<u8>>{
 fixture_gop(w,h,count,input,format,gop16_profile(format).ok_or_else(||no("AV1 GOP16 profile"))?,gop16_id(format).unwrap(),GOP16)
}
fn fixture(w:u32,h:u32,count:usize,input:&[u8],format:PixelId,profile_name:&str,id:&str)->Result<Vec<u8>>{fixture_gop(w,h,count,input,format,profile_name,id,GOP)}
fn fixture_gop(w:u32,h:u32,count:usize,input:&[u8],format:PixelId,profile_name:&str,id:&str,gop:usize)->Result<Vec<u8>>{
 use fm_core::codec::{Encoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format};if !profile(s)||!(1..=frame_cap(gop)).contains(&count)||s.bytes()?.checked_mul(count)!=Some(input.len()){return Err(no("AV1 hierarchical fixture extent"))}
 let budget=MemoryBudget::new(64*1024*1024);let cat=crate::catalog(&budget)?;let c=cfg(s,profile_name)?;let selected=cat.select(&c)?;if selected.capability().id()!=id{return Err(internal("AV1 hierarchical incorrect provider"))}
 let Instance::Encode(mut e)=selected.open()?.instance else{return Err(internal("AV1 hierarchical encoder missing"))};
 let mut out=vec![];let mut emitted=0;
 let mut record=|p:Packet|->Result<()>{
  if emitted>=count||p.pts()!=Some(Timestamp::new(emitted as i64,clock()))||p.pts()!=p.dts()||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().key!=(emitted%gop==0){return Err(internal("AV1 hierarchical fixture timing"))}
  let n=p.payload().len();if n>MAX_PACKET||out.len().checked_add(n+4).is_none_or(|x|x>(MAX_PACKET+4)*frame_cap(gop)){return Err(cap("AV1 hierarchical fixture packet extent"))}
  out.try_reserve(n+4).map_err(|_|cap("AV1 hierarchical fixture allocation"))?;out.extend((n as u32).to_be_bytes());out.extend(p.payload().as_slice());emitted+=1;Ok(())
 };
 for(i,b)in input.chunks_exact(s.bytes()?).enumerate(){
  let f=canonical_frame(s,"av1",StreamId(0),Epoch(0),Some(Timestamp::new(i as i64,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&budget,b)?)?;
  if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("AV1 hierarchical input blocked"))}
  loop{match e.pull()?{PullOutcome::Item(p)=>record(p)?,PullOutcome::NeedInput=>break,_=>return Err(state("AV1 hierarchical premature EOF"))}}
 }
 e.finish()?;loop{match e.pull()?{PullOutcome::Item(p)=>record(p)?,PullOutcome::Eof=>break,_=>return Err(state("AV1 hierarchical drain requested input"))}}
 if emitted!=count{return Err(internal("AV1 hierarchical missing TUs"))}Ok(out)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn s()->VideoShape{VideoShape{width:32,height:32,format:PixelId::Yuv420p8}}
 fn frame(b:&MemoryBudget,ep:u64,t:i64)->Frame{
  let raw:Vec<u8>=(0..s().bytes().unwrap()).map(|i|(16+(i+t.rem_euclid(5)as usize)%200)as u8).collect();
  canonical_frame(s(),"av1",StreamId(0),Epoch(ep),Some(Timestamp::new(t,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(b,&raw).unwrap()).unwrap()
 }
 #[test]fn gop32_exact_provider_and_cap(){
  for format in GOP32_FORMATS{
   let shape=VideoShape{format,..s()};let c=cfg(shape,gop32_profile(format).unwrap()).unwrap();let b=MemoryBudget::new(16<<20);
   assert_eq!(shape_for_gop(&c,GOP32),Some(shape));assert!(shape_for_gop(&c,GOP16).is_none());assert!(shape_for(&c).is_none());
   assert_eq!(crate::catalog(&b).unwrap().select(&c).unwrap().capability().id(),gop32_id(format).unwrap());
   if crate::av1_encode::bit_depth(shape)>8{let mut e=Session::<u16>::new_gop(shape,b,GOP32).unwrap();e.discard(Epoch(3)).unwrap();assert_eq!(e.gop,GOP32);}else{let mut e=Session::<u8>::new_gop(shape,b,GOP32).unwrap();e.discard(Epoch(3)).unwrap();assert_eq!(e.gop,GOP32);}
  }
  assert_eq!(frame_cap(GOP32),96);assert!(gop32_profile(PixelId::Rgb24).is_none());
 }
 #[test]fn gop16_exact_provider_isolation(){
  for format in [PixelId::Yuv420p10Le,PixelId::Yuv420p12Le,PixelId::Yuv444p12Le,PixelId::Yuv420p8,PixelId::Yuv444p8,PixelId::Yuv422p10Le,PixelId::Gray8,PixelId::Gray10Le,PixelId::Gray12Le]{
   let shape=VideoShape{format,..s()};let c=cfg(shape,gop16_profile(format).unwrap()).unwrap();
   let b=MemoryBudget::new(16<<20);
   assert_eq!(shape_for_gop(&c,GOP16),Some(shape));assert!(shape_for(&c).is_none());
   assert_eq!(crate::catalog(&b).unwrap().select(&c).unwrap().capability().id(),gop16_id(format).unwrap());
   if crate::av1_encode::bit_depth(shape)>8{let mut e=Session::<u16>::new_gop(shape,b,GOP16).unwrap();e.discard(Epoch(3)).unwrap();assert_eq!(e.gop,GOP16);}else{let mut e=Session::<u8>::new_gop(shape,b,GOP16).unwrap();e.discard(Epoch(3)).unwrap();assert_eq!(e.gop,GOP16);}
  }
  assert_eq!(frame_cap(GOP16),64);assert!(gop16_profile(PixelId::Rgb24).is_none());
 }
 #[test]fn explicit_profile_and_tu_framing(){
  assert_eq!(shape_for(&cfg(s(),PROFILE).unwrap()),Some(s()));assert!(shape_for(&cfg(s(),"other").unwrap()).is_none());
  let key=[0x12,0,0x0a,1,0,0x32,1,0x10];assert_eq!(inspect(&key).unwrap(),Tu{key:true,hidden:0,existing:false});
  let tu=[0x12,0,0x32,1,0x20,0x1a,1,0x80];assert_eq!(inspect(&tu).unwrap(),Tu{key:false,hidden:1,existing:true});
  assert!(inspect(&tu[..5]).is_err());let mut trailing=tu.to_vec();trailing.extend([0x32,1,0x30]);assert!(inspect(&trailing).is_err());assert!(inspect(&[0x12,0,0x32,0xff,0xff,0xff,0xff]).is_err());
 }
 #[test]fn delayed_hidden_reference_drain_and_reset(){
  let b=MemoryBudget::new(8*1024*1024);let mut e=Session::<u8>::new(s(),b.clone()).unwrap();
  assert!(matches!(e.receive().unwrap(),PullOutcome::NeedInput));assert!(matches!(e.submit(&frame(&b,0,-3)).unwrap(),SubmitStatus::Accepted));assert!(matches!(e.receive().unwrap(),PullOutcome::NeedInput));
  assert!(e.submit(&frame(&b,0,-1)).is_err());assert!(e.submit(&frame(&b,1,-2)).is_err());
  let mut out=vec![];for t in -2..14{e.submit(&frame(&b,0,t)).unwrap();loop{match e.receive().unwrap(){PullOutcome::Item(p)=>out.push(p),PullOutcome::NeedInput=>break,_=>panic!()}}}
  e.finish().unwrap();loop{match e.receive().unwrap(){PullOutcome::Item(p)=>out.push(p),PullOutcome::Eof=>break,_=>panic!()}}
  assert_eq!(out.len(),17);assert!(out.iter().any(|p|inspect(p.payload().as_slice()).unwrap().hidden>0));assert!(out.iter().any(|p|inspect(p.payload().as_slice()).unwrap().existing));
  for (i,p) in out.iter().enumerate(){assert_eq!(p.flags().key,i%GOP==0);assert_eq!(p.pts().unwrap().ticks(),i as i64-3);assert_eq!(p.pts(),p.dts());}
  e.discard(Epoch(1)).unwrap();e.submit(&frame(&b,1,123)).unwrap();e.finish().unwrap();let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(p.flags().key);assert_eq!(p.epoch(),Epoch(1));assert_eq!(p.pts().unwrap().ticks(),123);assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));
 }
 #[test]fn ten_bit_negotiation_and_atomic_sample_rejection(){
  let shape=VideoShape{format:PixelId::Yuv420p10Le,..s()};
  assert!(shape_for(&cfg(shape,PROFILE).unwrap()).is_none());
  assert!(shape_for(&cfg(s(),PROFILE10).unwrap()).is_none());
  let budget=MemoryBudget::new(8*1024*1024);let mut e=Session::<u16>::new(shape,budget.clone()).unwrap();
  let make=|word:u16| {
   let data=word.to_le_bytes().repeat(shape.bytes().unwrap()/2);
   canonical_frame(shape,"av1",StreamId(0),Epoch(0),Some(Timestamp::new(0,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&budget,&data).unwrap()).unwrap()
  };
  assert_eq!(e.submit(&make(1024)).unwrap_err().kind,ErrorKind::Unsupported);
  assert_eq!(e.sent,0); assert!(!e.failed);
  assert!(matches!(e.submit(&make(771)).unwrap(),SubmitStatus::Accepted));
  e.finish().unwrap();let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(p.flags().key);
  assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));
 }
 #[test]fn preflight_limit_preserves_state(){
  let b=MemoryBudget::new(8*1024*1024);let mut e=Session::<u8>::new(s(),MemoryBudget::new(1024)).unwrap();
  assert_eq!(e.submit(&frame(&b,0,0)).unwrap_err().kind,ErrorKind::ResourceLimit);assert_eq!(e.sent,0);assert!(e.queued.is_empty());assert!(matches!(e.receive().unwrap(),PullOutcome::NeedInput));
 }
}
