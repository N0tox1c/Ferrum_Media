//! Native VP8 version-0 temporal decoder: independent hidden ALTREF packets
//! update references without producing frames. Caller supplies displayed PTS;
//! hidden packets are untimed, packet order determines decode order.
use crate::video::{canonical_frame,copy_tight,VideoShape};
use fabric_vp8::Decoder as Engine;
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use oxideav_vp8::{Vp8FrameHeader,Vp8CodedHeader,ScaleCode};
const ID:&str="fabric_vp8.vp8.altref-temporal.decode";
const PROFILE:&str="altref-temporal";
const MAX_VISIBLE:usize=64;
const MAX_HIDDEN:usize=32;
const MAX_PACKET:usize=512*1024;
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&(16..=320).contains(&s.width)&&(16..=240).contains(&s.height)&&s.width%2==0&&s.height%2==0}
fn shape_for(c:&OpenConfig)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="vp8"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding!=(CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};profile(shape).then_some(shape)
}
fn header(data:&[u8],s:VideoShape)->Result<(bool,bool)>{
 if data.len()>MAX_PACKET{return Err(cap("VP8 temporal AU cap"))}
 let h=Vp8FrameHeader::parse(data).map_err(|_|bad("VP8 temporal frame tag"))?;
 if h.version!=0{return Err(no("VP8 temporal version"))}
 if h.key_frame&&(!h.show_frame||h.width!=Some(s.width as u16)||h.height!=Some(s.height as u16)||h.horizontal_scale!=Some(ScaleCode::None)||h.vertical_scale!=Some(ScaleCode::None)){return Err(no("VP8 temporal geometry"))}
 let off=h.header_bytes_consumed;let n=h.first_partition_size as usize;
 if n==0||off+n>=data.len(){return Err(bad("VP8 temporal first partition extent"))}
 let coded=Vp8CodedHeader::parse(&data[off..off+n],h.key_frame).map_err(|_|bad("VP8 temporal coded header"))?;
 if coded.color_space==Some(true){return Err(no("VP8 temporal color"))}
 if !h.show_frame&&(coded.refresh_alternate_frame!=Some(true)||coded.refresh_last!=Some(false)||coded.refresh_golden_frame!=Some(false)){return Err(no("VP8 hidden frame must update ALTREF only"))}
 if coded.copy_buffer_to_golden.is_some_and(|x|x>2)||coded.copy_buffer_to_alternate.is_some_and(|x|x>2){return Err(bad("VP8 temporal reserved reference copy"))}
 Ok((h.key_frame,h.show_frame))
}
struct Session{shape:VideoShape,budget:MemoryBudget,dec:Engine,pending:Option<Frame>,origin:Option<(StreamId,Epoch,i64)>,shown:usize,hidden:usize,waiting:bool,ended:bool,failed:bool}
impl Session{fn new(s:VideoShape,b:MemoryBudget)->Self{Self{shape:s,budget:b,dec:Engine::new(),pending:None,origin:None,shown:0,hidden:0,waiting:false,ended:false,failed:false}}}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.failed||self.ended{return Err(state("VP8 temporal sealed/failed"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
  if p.flags().discard||p.flags().corrupt||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("VP8 temporal flags/annotations"))}
  let (key,show)=header(p.payload().as_slice(),self.shape)?;
  if p.flags().key!=key||self.origin.is_none()&&!key||key&&self.waiting{return Err(bad("VP8 temporal key/anchor sequence"))}
  if show&&self.shown==MAX_VISIBLE||!show&&self.hidden==MAX_HIDDEN{return Err(cap("VP8 temporal count"))}
  if self.origin.is_some_and(|id|(id.0,id.1)!=(p.stream(),p.epoch())){return Err(no("VP8 temporal stream identity"))}
  let pts=if show{
   let t=p.pts().ok_or_else(||no("VP8 temporal shown PTS"))?;
   if t.base()!=clock()||p.dts().is_some_and(|d|d!=t)||p.duration()!=Some(Timestamp::new(1,clock()))||t.ticks().checked_add(1).is_none(){return Err(no("VP8 temporal shown clock"))}
   if self.origin.is_some_and(|id|id.2.checked_add(self.shown as i64)!=Some(t.ticks())){return Err(no("VP8 temporal PTS continuity"))}Some(t)
  }else{
   if self.waiting||p.pts().is_some()||p.dts().is_some()||p.duration().is_some(){return Err(no("VP8 temporal hidden timing/sequence"))}None
  };
  if 32*self.shape.bytes()?+2*p.payload().len()>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("VP8 temporal output/scratch quota"))}
  self.failed=true;
  if key{self.dec=Engine::new()}
  let f=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.dec.decode(p.payload().as_slice()))).map_err(|_|bad("VP8 temporal backend panic"))?.map_err(|_|bad("VP8 temporal decode failed"))?;
  if show {
   let f=f.ok_or_else(||bad("VP8 temporal missing shown frame"))?;
   let(w,h)=(self.shape.width as usize,self.shape.height as usize);let z=w*h;
   if (f.width,f.height,f.y_stride,f.uv_stride,f.horizontal_scale,f.vertical_scale,f.y.len(),f.u.len(),f.v.len())!=(w,h,w,w/2,0,0,z,z/4,z/4){return Err(bad("VP8 temporal output geometry"))}
   let mut out=f.y;out.extend_from_slice(&f.u);out.extend_from_slice(&f.v);
   self.pending=Some(canonical_frame(self.shape,"vp8",p.stream(),p.epoch(),pts,p.duration(),SharedBytes::copy_from_slice(&self.budget,&out)?)?);
   if self.origin.is_none(){self.origin=Some((p.stream(),p.epoch(),pts.unwrap().ticks()))}self.shown+=1;self.waiting=false;
  }else{if f.is_some(){return Err(bad("VP8 hidden frame produced output"))}self.hidden+=1;self.waiting=true;}
  self.failed=false;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{if self.failed{return Err(state("VP8 temporal failed"))}Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{if self.ended||self.failed{return Err(state("VP8 temporal sealed/failed"))}if self.waiting||self.shown==0{return Err(bad("VP8 temporal incomplete sequence"))}self.ended=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Session::new(self.shape,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c).is_some(){Support::Supported}else{Support::Unsupported})}fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(Session::new(shape_for(c).ok_or_else(||no("VP8 temporal config"))?,self.0.clone())))}}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ID.into(),"vp8".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.1.3".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())}
fn cfg(s:VideoShape)->Result<OpenConfig>{use fm_core::params::{CodecParams,CodedSize,VideoParams};use fm_core::provider::BackendPolicy;use fm_core::stream::StreamOptions;OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"vp8",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)}
/// Record: flag byte [key:1, shown:2], BE signed PTS (zero if hidden),
/// BE32 length, AU. Output records BE signed PTS + tightly packed I420.
pub fn fixture(w:u32,h:u32,n:usize,mut data:&[u8])->Result<Vec<u8>>{
 use fm_core::codec::{Decoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};if !profile(s)||!(1..=MAX_VISIBLE+MAX_HIDDEN).contains(&n){return Err(no("VP8 temporal fixture geometry/count"))}
 let b=MemoryBudget::new(16<<20);let cat=crate::catalog(&b)?;let c=cfg(s)?;let sel=cat.select(&c)?;if sel.capability().id()!=ID{return Err(state("wrong VP8 temporal provider"))}let Instance::Decode(mut d)=sel.open()?.instance else{return Err(state("VP8 temporal decoder missing"))};
 let mut out=Vec::new();let mut shown=0;let mut expected=0;
 let mut append=|f:Frame|->Result<()>{let t=f.pts().ok_or_else(||bad("VP8 temporal output PTS"))?;if t.base()!=clock()||f.duration()!=Some(Timestamp::new(1,clock()))||f.stream()!=StreamId(0)||f.epoch()!=Epoch(0){return Err(bad("VP8 temporal output identity"))}let Frame::Video(v)=f else{return Err(bad("VP8 temporal nonvideo"))};out.extend_from_slice(&t.ticks().to_be_bytes());out.extend_from_slice(&copy_tight(&v,s)?);shown+=1;Ok(())};
 for _ in 0..n{
  let h=data.get(..13).ok_or_else(||bad("VP8 temporal fixture header"))?;if h[0]>3{return Err(bad("VP8 temporal fixture flags"))}
  let key=h[0]&1!=0;let show=h[0]&2!=0;let ticks=i64::from_be_bytes(h[1..9].try_into().unwrap());if !show&&ticks!=0{return Err(bad("VP8 temporal fixture hidden timestamp"))}
  let len=u32::from_be_bytes(h[9..13].try_into().unwrap())as usize;if len>MAX_PACKET{return Err(cap("VP8 temporal fixture AU cap"))}
  let au=data.get(13..13+len).ok_or_else(||bad("VP8 temporal fixture extent"))?;data=&data[13+len..];if header(au,s)?!=(key,show){return Err(bad("VP8 temporal fixture visibility mismatch"))}
  let t=show.then_some(Timestamp::new(ticks,clock()));expected+=usize::from(show);
  let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&b,au)?,PacketHeader{pts:t,dts:None,duration:t.map(|_|Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
  if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("VP8 temporal blocked"))}
  match d.pull()?{PullOutcome::Item(f) if show=>append(f)?,PullOutcome::NeedInput if !show=>continue,_=>return Err(bad("VP8 temporal output visibility"))}
  if !matches!(d.pull()?,PullOutcome::NeedInput){return Err(bad("VP8 temporal extra output"))}
 }
 if !data.is_empty(){return Err(bad("VP8 temporal trailing input"))}d.finish()?;if !matches!(d.pull()?,PullOutcome::Eof)||shown!=expected{return Err(bad("VP8 temporal drain/count"))}Ok(out)
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn hidden_backpressure_timing_and_reset(){
 let s=VideoShape{width:16,height:16,format:PixelId::Yuv420p8};let b=MemoryBudget::new(16<<20);let raw=[128;384*4];let packed=crate::vp8_altref_encode62::fixture(16,16,4,&raw).unwrap();
 let mut p=&packed[..];let mut a=vec![];while !p.is_empty(){let n=u32::from_be_bytes(p[..4].try_into().unwrap())as usize;a.push(&p[4..4+n]);p=&p[4+n..];}assert_eq!(a.len(),5);
 let mk=|a:&[u8],t:Option<i64>,key,ep|Packet::new(StreamId(1),Epoch(ep),SharedBytes::copy_from_slice(&b,a).unwrap(),PacketHeader{pts:t.map(|i|Timestamp::new(i,clock())),duration:t.map(|_|Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default()).unwrap();
 let mut d=Session::new(s,b.clone());assert!(d.submit(&mk(a[1],None,false,3)).is_err());d.submit(&mk(a[0],Some(-3),true,3)).unwrap();assert!(matches!(d.submit(&mk(a[1],None,false,3)).unwrap(),SubmitStatus::NeedOutput));assert!(matches!(d.receive().unwrap(),PullOutcome::Item(_)));assert!(d.submit(&mk(a[1],Some(-2),false,3)).is_err());d.submit(&mk(a[1],None,false,3)).unwrap();assert!(matches!(d.receive().unwrap(),PullOutcome::NeedInput));assert!(d.finish().is_err());assert!(d.submit(&mk(a[1],None,false,3)).is_err());
 for(i,au)in a[2..].iter().enumerate(){d.submit(&mk(au,Some(i as i64-2),false,3)).unwrap();let PullOutcome::Item(f)=d.receive().unwrap()else{panic!("missing shown")};assert_eq!(f.pts().unwrap().ticks(),i as i64-2);}d.finish().unwrap();assert!(matches!(d.receive().unwrap(),PullOutcome::Eof));d.discard(Epoch(4)).unwrap();assert!(d.submit(&mk(a[1],None,false,4)).is_err());d.submit(&mk(a[0],Some(0),true,4)).unwrap();
 }
}
