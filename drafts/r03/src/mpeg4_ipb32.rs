//! Bounded progressive MPEG-4 Part 2 Advanced Simple I/P/B decode.
//! One AU per packet, two retained references + one delayed shown anchor.
//! Fixed 25fps, contiguous decode DTS and display PTS; maximum 2 B pictures
//! between anchors. Separate half-pel and QPEL selection. No GMC, interlace, uncoded or packed VOPs.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use oxideav_mpeg4video::{decoder::Mpeg4VideoDecoder,compat::DecodeOptions,framestore::DecodedFrame,vol::{self,AspectRatio,SpriteEnable,VolHeader},vop::{VopHeader,parse_group_of_vop_header},VopCodingType};
const ID:&str="oxideav-mpeg4video.mpeg4.ipb.decode";
const QID:&str="oxideav-mpeg4video.mpeg4.qpel-ipb.decode";
const QPROFILE:&str="advanced-simple-qpel-ipb";
const MID:&str="oxideav-mpeg4video.mpeg4.matrix-ipb.decode";
const MPROFILE:&str="advanced-simple-matrix-ipb";
const PROFILE:&str="advanced-simple-ipb";
pub const MAX_FRAMES:usize=32;
pub const MAX_PACKET:usize=512*1024;
pub const MAX_INPUT:usize=MAX_FRAMES*(MAX_PACKET+20);
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&(32..=256).contains(&s.width)&&(32..=256).contains(&s.height)&&s.width%16==0&&s.height%16==0}
fn shape_for(c:&OpenConfig,q:bool,m:bool)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="mpeg4"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==(if m{MPROFILE}else if q{QPROFILE}else{PROFILE})){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};profile(shape).then_some(shape)
}
fn vol_gate(v:&VolHeader,s:VideoShape,q:bool,m:bool)->Result<()>{
 if u32::from(v.width)!=s.width||u32::from(v.height)!=s.height||v.aspect_ratio!=AspectRatio::Square||
 v.video_object_type_indication!=17||!matches!(v.video_object_layer_verid,2|5)||v.video_object_layer_shape!=0||
 v.not_8_bit||v.bits_per_pixel!=8||v.quant_precision!=5||v.quant_type!=m||v.intra_quant_mat.is_some()||v.nonintra_quant_mat.is_some()||v.sprite_enable!=SpriteEnable::NotUsed||
 v.interlaced||!v.obmc_disable||v.quarter_sample!=q||v.data_partitioned||v.reversible_vlc||!v.complexity_estimation_disable||v.newpred_enable||v.reduced_resolution_vop_enable||v.scalability||
 !v.vol_control.as_ref().is_some_and(|v|!v.low_delay&&v.chroma_format==1)||v.time_increment_resolution!=25||v.fixed_vop_time_increment.is_some_and(|x|x!=1){
 return Err(no("MPEG4 IPB requires progressive Advanced Simple 420 at 25Hz"))}Ok(())
}
// All prefix parsing/clock checks happen before the stateful codec receives
// the packet. One immutable raw VOL, bounded start-code units, no extra VOP.
#[derive(Clone,Default)]
struct Header{q:bool,m:bool,level:Option<u8>,vol:Option<VolHeader>,vol_wire:Vec<u8>,visual_wire:Vec<u8>,sync:u32,b_base:u32}
impl Header{
 fn inspect(&mut self,s:VideoShape,b:&[u8])->Result<(VopCodingType,usize)>{
  if b.len()>MAX_PACKET{return Err(cap("MPEG4 IPB packet cap"))}
  let mut at=0;let mut units=0;let mut seen=0u32;let mut gov=false;
  while at<b.len(){
   units+=1;if units>16{return Err(cap("MPEG4 IPB prefix unit cap"))}
   if b.get(at..at+3)!=Some(&[0,0,1])||at+4>b.len(){return Err(bad("MPEG4 IPB start-code alignment"))}
   let end=b[at+4..].windows(3).position(|w|w==[0,0,1]).map_or(b.len(),|i|at+4+i);
   let unit=&b[at..end];let code=b[at+3];let mark=match code{0xb0=>1,0xb5=>2,0..=0x1f=>4,0x20..=0x2f=>8,0xb2=>16,0xb3=>32,0xb6=>64,_=>return Err(no("MPEG4 IPB unsupported start code"))};
   if seen&mark!=0{return Err(bad("MPEG4 IPB duplicate unit"))}seen|=mark;
   match code{
    0xb0=>{
     if unit.len()!=5||!(0xf0..=0xf5).contains(&unit[4])||self.level.is_some_and(|x|x!=unit[4]){return Err(no("MPEG4 IPB ASP VOS profile"))}
     self.level=Some(unit[4]);
    },
    0xb5=>{
     if unit.len()>32{return Err(cap("MPEG4 visual object header cap"))}
     let v=vol::parse_visual_object_header(unit).map_err(|_|bad("MPEG4 visual object header"))?;
     if v.video_signal_type.is_some()||(!self.visual_wire.is_empty()&&self.visual_wire!=unit){return Err(no("MPEG4 IPB color or visual-object change unsupported"))}
     self.visual_wire=unit.to_vec();
    },
    0x00..=0x1f=>{if unit!=[0,0,1,0]{return Err(no("MPEG4 IPB object layer ID"))}},
    0x20..=0x2f=>{
     if code!=0x20||unit.len()>256||(!self.vol_wire.is_empty()&&self.vol_wire!=unit){return Err(no("MPEG4 IPB VOL change or extent"))}
     let v=vol::parse_video_object_layer(unit,self.level.ok_or_else(||bad("MPEG4 IPB missing VOS"))?).map_err(|_|bad("MPEG4 IPB VOL"))?;
     vol_gate(&v,s,self.q,self.m)?;self.vol=Some(v);self.vol_wire=unit.to_vec();
    },
    0xb2=>{if unit.len()>1024{return Err(cap("MPEG4 IPB user-data cap"))}},
    0xb3=>{
     if unit.len()!=7{return Err(bad("MPEG4 IPB GOV extent"))}
     let g=parse_group_of_vop_header(unit).map_err(|_|bad("MPEG4 IPB GOV"))?;
     if g.broken_link||g.time_code.hours!=0||g.time_code.minutes!=0||g.time_code.seconds>1{return Err(no("MPEG4 IPB GOV clock/discontinuity"))}
     self.sync=u32::from(g.time_code.seconds);self.b_base=self.sync;gov=true;
    },
    0xb6=>{
     if end!=b.len(){return Err(no("MPEG4 IPB AU must contain exactly one terminal VOP"))}
     let v=VopHeader::from_vol(&self.vol.ok_or_else(||bad("MPEG4 IPB missing VOL"))?,unit).map_err(|_|bad("MPEG4 IPB VOP header"))?;
     if !v.coded||v.coding_type==VopCodingType::S||v.modulo_time_base>1||v.time_increment>=25||v.quant==0{return Err(no("MPEG4 IPB unsupported VOP type/tools"))}
     if (gov||seen&15!=0)&&v.coding_type!=VopCodingType::I{return Err(no("MPEG4 IPB configuration only at I anchors"))}
     let base=if v.coding_type==VopCodingType::B{self.b_base}else{self.sync};
     let tick=base.checked_add(v.modulo_time_base).and_then(|x|x.checked_mul(25)).and_then(|x|x.checked_add(u32::from(v.time_increment))).ok_or_else(||bad("MPEG4 IPB bitstream clock overflow"))?;
     if v.coding_type!=VopCodingType::B{self.b_base=self.sync;self.sync=base+v.modulo_time_base}
     return Ok((v.coding_type,tick as usize))
    },_=>unreachable!()
   }
   at=end;
  }
  Err(bad("MPEG4 IPB no VOP"))
 }
}
struct Session{
 shape:VideoShape,budget:MemoryBudget,d:Mpeg4VideoDecoder,header:Header,pending:Option<Frame>,
 origin:Option<(StreamId,Epoch,i64)>,sent:usize,shown:usize,kind:[Option<VopCodingType>;MAX_FRAMES],
 before:Option<usize>,anchor:Option<usize>,ended:bool,flushed:bool,failed:bool
}
impl Session{
 fn new(s:VideoShape,budget:MemoryBudget,q:bool,m:bool)->Self{Self{shape:s,budget,d:Mpeg4VideoDecoder::with_options(DecodeOptions::ecosystem()),header:Header{q,m,..Header::default()},pending:None,origin:None,sent:0,shown:0,kind:[None;MAX_FRAMES],before:None,anchor:None,ended:false,flushed:false,failed:false}}
 fn budget(&self)->Result<()>{if self.shape.bytes()?>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("MPEG4 IPB output quota"))}Ok(())}
 fn show(&mut self,v:DecodedFrame)->Result<Frame>{
  let (s,e,origin)=self.origin.ok_or_else(||state("MPEG4 IPB origin missing"))?;
  let pts=origin.checked_add(self.shown as i64).ok_or_else(||bad("MPEG4 IPB display clock overflow"))?;
  let expected=self.kind.get(self.shown).copied().flatten().ok_or_else(||bad("MPEG4 IPB missing display picture"))?;
  let (w,h)=(self.shape.width as usize,self.shape.height as usize);
  if (v.width(),v.height())!=(w,h)||v.coding_type()!=expected||v.pts()!=Some(pts)||v.pts_ticks()!=Some(self.shown as i64)||v.luma_samples().len()!=w*h||v.cb_samples().len()!=w*h/4||v.cr_samples().len()!=w*h/4{return Err(bad("MPEG4 IPB decoded display clock/geometry/type"))}
  let raw=[v.luma_samples(),v.cb_samples(),v.cr_samples()].concat();
  let f=canonical_frame(self.shape,"mpeg4",s,e,Some(Timestamp::new(pts,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&self.budget,&raw)?)?;self.shown+=1;Ok(f)
 }
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.ended||self.failed{return Err(state("MPEG4 IPB sealed or failed"))}
  if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
  if self.sent>=MAX_FRAMES{return Err(cap("MPEG4 IPB frame cap"))}
  if p.flags().discard||p.flags().corrupt||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("MPEG4 IPB flags/annotations"))}
  let pts=p.pts().ok_or_else(||no("MPEG4 IPB PTS required"))?;let dts=p.dts().ok_or_else(||no("MPEG4 IPB DTS required"))?;
  let id=self.origin.unwrap_or((p.stream(),p.epoch(),pts.ticks()));
  if (id.0,id.1)!=(p.stream(),p.epoch())||pts.base()!=clock()||dts.base()!=clock()||p.duration()!=Some(Timestamp::new(1,clock()))||id.2.checked_sub(1).and_then(|x|x.checked_add(self.sent as i64))!=Some(dts.ticks())||
   !pts.ticks().checked_sub(dts.ticks()).is_some_and(|x|(0..=3).contains(&x))||pts.ticks().checked_add(1).is_none(){return Err(no("MPEG4 IPB decode clock/identity discontinuity"))}
  let index=pts.ticks().checked_sub(id.2).and_then(|x|usize::try_from(x).ok()).ok_or_else(||bad("MPEG4 IPB display PTS before origin"))?;
  if index>=MAX_FRAMES||self.kind[index].is_some(){return Err(bad("MPEG4 IPB duplicate/out-of-range display PTS"))}
  let mut header=self.header.clone();let bytes=p.payload().as_slice();let(kind,tick)=header.inspect(self.shape,bytes)?;
  if tick!=index||p.flags().key!=(kind==VopCodingType::I){return Err(bad("MPEG4 IPB key/bitstream clock disagrees with packet"))}
  let (before,anchor)=if self.sent==0{
   if kind!=VopCodingType::I||index!=0{return Err(no("MPEG4 IPB initial I required"))}(None,Some(0))
  }else if kind==VopCodingType::B{
   let (Some(b),Some(a))=(self.before,self.anchor)else{return Err(bad("MPEG4 IPB bracketing anchors missing"))};
   if index<=b||index>=a||index!=self.shown{return Err(bad("MPEG4 IPB B display order outside anchors"))}(self.before,self.anchor)
  }else{
   let a=self.anchor.ok_or_else(||state("MPEG4 IPB anchor missing"))?;
   if index<=a||index>a+3||self.shown!=a{return Err(bad("MPEG4 IPB anchor gap or missing B"))}(Some(a),Some(index))
  };
  self.budget()?;
  self.failed=true;
  let frames=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.d.decode_with_pts(bytes,Some(pts.ticks())))).map_err(|_|bad("MPEG4 IPB backend panic"))?.map_err(|_|bad("MPEG4 IPB reconstruction failed"))?;
  let want=usize::from(self.sent!=0);if frames.len()!=want{return Err(bad("MPEG4 IPB backend reordered frame count"))}
  self.origin=Some(id);self.kind[index]=Some(kind);self.header=header;self.before=before;self.anchor=anchor;
  if let Some(v)=frames.into_iter().next(){self.pending=Some(self.show(v)?);}
  self.sent+=1;self.failed=false;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{
  if self.failed{return Err(state("MPEG4 IPB failed; reset required"))}
  if let Some(f)=self.pending.take(){return Ok(PullOutcome::Item(f))}
  if !self.ended{return Ok(PullOutcome::NeedInput)}
  if self.flushed||self.sent==0{return Ok(PullOutcome::Eof)}
  self.budget()?;self.failed=true;
  let mut frames=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.d.flush())).map_err(|_|bad("MPEG4 IPB flush panic"))?;
  if frames.len()!=1||self.shown+1!=self.sent{return Err(bad("MPEG4 IPB flush count/timing"))}
  let f=self.show(frames.pop().unwrap())?;self.flushed=true;self.failed=false;Ok(PullOutcome::Item(f))
 }
 fn finish(&mut self)->Result<()>{if self.failed||self.ended{return Err(state("MPEG4 IPB sealed or failed"))}if self.kind[..self.sent].iter().any(Option::is_none){return Err(bad("MPEG4 IPB missing display picture at drain"))}self.ended=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.shape,self.budget.clone(),self.header.q,self.header.m);Ok(())}
}
struct Native(MemoryBudget,bool,bool);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c,self.1,self.2).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(Session::new(shape_for(c,self.1,self.2).ok_or_else(||no("MPEG4 IPB decode configuration"))?,self.0.clone(),self.1,self.2)))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for (q,m) in [(false,false),(true,false),(false,true)]{b.register(Capability::new((if m{MID}else if q{QID}else{ID}).into(),"mpeg4".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.1.8".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone(),q,m))))?;}Ok(())}
fn cfg(s:VideoShape,q:bool,m:bool)->Result<OpenConfig>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams,CodingHints};use fm_core::provider::BackendPolicy;use fm_core::stream::StreamOptions;
 OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"mpeg4",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named((if m{MPROFILE}else if q{QPROFILE}else{PROFILE}).into())),..Default::default()}}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
pub fn fixture(w:u16,h:u16,input:&[u8])->Result<Vec<u8>>{fixture_mode(w,h,input,false)}
pub fn fixture_mode(w:u16,h:u16,input:&[u8],q:bool)->Result<Vec<u8>>{fixture_extended(w,h,input,q,false)}
pub fn fixture_extended(w:u16,h:u16,mut input:&[u8],q:bool,m:bool)->Result<Vec<u8>>{
 use fm_core::codec::{Decoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w.into(),height:h.into(),format:PixelId::Yuv420p8};if !profile(s)||input.is_empty(){return Err(no("MPEG4 IPB fixture shape/count"))}
 let budget=MemoryBudget::new(16*1024*1024);let cat=crate::catalog(&budget)?;let c=cfg(s,q,m)?;
 let chosen=cat.select(&c)?;if chosen.capability().id()!=(if m{MID}else if q{QID}else{ID}){return Err(state("wrong MPEG4 IPB provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("MPEG4 IPB decoder missing"))};
 let mut out=Vec::new();let mut count=0usize;let mut expected=None::<i64>;let mut shown=0usize;
 let push_frame=|f:Frame,out:&mut Vec<u8>,expected:&mut Option<i64>,shown:&mut usize|->Result<()>{
  let pts=f.pts().ok_or_else(||bad("MPEG4 IPB output PTS"))?;
  if pts.base()!=clock()||Some(pts.ticks())!=*expected||f.duration()!=Some(Timestamp::new(1,clock()))||f.stream()!=StreamId(0)||f.epoch()!=Epoch(0){return Err(bad("MPEG4 IPB fixture display identity"))}
  *expected=pts.ticks().checked_add(1);*shown+=1;
  let Frame::Video(v)=f else{return Err(bad("MPEG4 IPB output video required"))};out.extend(copy_tight(&v,s)?);Ok(())
 };
 while !input.is_empty(){
  count+=1;if count>MAX_FRAMES||input.len()<20{return Err(bad("MPEG4 IPB fixture record count/extent"))}
  let pts=i64::from_le_bytes(input[..8].try_into().unwrap());let dts=i64::from_le_bytes(input[8..16].try_into().unwrap());let n=u32::from_le_bytes(input[16..20].try_into().unwrap())as usize;
  if n>MAX_PACKET||n>input.len()-20{return Err(bad("MPEG4 IPB fixture record size"))}let data=&input[20..20+n];input=&input[20+n..];
  if count==1{expected=Some(pts)}
  let pos=data.windows(4).position(|w|w==[0,0,1,0xb6]).ok_or_else(||bad("MPEG4 IPB missing VOP"))?;
  let key=data.get(pos+4).ok_or_else(||bad("MPEG4 IPB truncated VOP"))?>>6==0;
  let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:Some(Timestamp::new(pts,clock())),dts:Some(Timestamp::new(dts,clock())),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
  if !matches!(dec.push(p).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state("MPEG4 IPB unexpected blocked ingress"))}
  loop{match dec.pull()?{PullOutcome::Item(f)=>push_frame(f,&mut out,&mut expected,&mut shown)?,PullOutcome::NeedInput=>break,PullOutcome::Eof=>return Err(state("MPEG4 IPB premature EOF"))}}
  if shown!=count-1{return Err(bad("MPEG4 IPB expected one delayed anchor"))}
 }
 dec.finish()?;
 loop{match dec.pull()?{PullOutcome::Item(f)=>push_frame(f,&mut out,&mut expected,&mut shown)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("MPEG4 IPB missing flush"))}}
 if shown!=count{return Err(bad("MPEG4 IPB fixture count mismatch"))}Ok(out)
}
#[cfg(test)]
mod tests{
 use super::*;
 // Generated solely for this unit test, FFmpeg9.1 signed-build oracle:
 // -f lavfi -i color=gray:size=32x32:rate=25 -frames:v 3
 // -c:v mpeg4 -bf 1 -g 100 -q:v 5 -threads 1 -f m4v.
 // Coded order I0, P2, B1; no external media.
 const I:&[u8]=&[0,0,1,176,241,0,0,1,181,169,19,0,0,1,0,0,0,1,32,8,212,141,8,0,205,1,4,4,20,24,63,0,0,1,178,76,97,118,99,54,51,46,50,52,46,49,48,48,0,0,1,179,0,16,7,0,0,1,182,16,96,177,230,223,198,219,127,27,109,252,109,183,239];
 const P:&[u8]=&[0,0,1,182,81,112,83,239];
 const B:&[u8]=&[0,0,1,182,144,224,164,191];
 fn p(budget:&MemoryBudget,bytes:&[u8],pts:i64,dts:i64,key:bool,ep:u64)->Packet{
  Packet::new(StreamId(3),Epoch(ep),SharedBytes::copy_from_slice(budget,bytes).unwrap(),PacketHeader{pts:Some(Timestamp::new(pts,clock())),dts:Some(Timestamp::new(dts,clock())),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default()).unwrap()
 }
 #[test]fn delayed_anchor_display_pressure_and_reset(){
  let b=MemoryBudget::new(1<<20);let s=VideoShape{width:32,height:32,format:PixelId::Yuv420p8};let mut d=Session::new(s,b.clone(),false,false);
  assert!(matches!(d.submit(&p(&b,I,-5,-6,true,7)).unwrap(),SubmitStatus::Accepted));assert!(matches!(d.receive().unwrap(),PullOutcome::NeedInput));
  assert!(d.submit(&p(&b,B,-4,-5,false,7)).is_err());
  assert!(d.submit(&p(&b,P,-3,-4,false,7)).is_err());
  assert!(matches!(d.submit(&p(&b,P,-3,-5,false,7)).unwrap(),SubmitStatus::Accepted));
  assert!(matches!(d.submit(&p(&b,B,-4,-4,false,7)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(f)=d.receive().unwrap()else{panic!("delayed I missing")};assert_eq!(f.pts().unwrap().ticks(),-5);
  assert!(d.finish().is_err()); // missing B display time between I and P
  assert!(d.submit(&p(&b,B,-3,-4,false,7)).is_err()); // duplicate display PTS
  assert!(matches!(d.submit(&p(&b,B,-4,-4,false,7)).unwrap(),SubmitStatus::Accepted));
  let PullOutcome::Item(f)=d.receive().unwrap()else{panic!("B missing")};assert_eq!(f.pts().unwrap().ticks(),-4);
  d.finish().unwrap();let PullOutcome::Item(f)=d.receive().unwrap()else{panic!("last anchor missing")};assert_eq!(f.pts().unwrap().ticks(),-3);assert!(matches!(d.receive().unwrap(),PullOutcome::Eof));
  d.discard(Epoch(8)).unwrap();assert!(matches!(d.submit(&p(&b,I,50,49,true,8)).unwrap(),SubmitStatus::Accepted));assert!(matches!(d.receive().unwrap(),PullOutcome::NeedInput));d.finish().unwrap();
  let PullOutcome::Item(f)=d.receive().unwrap()else{panic!("reset flush missing")};assert_eq!(f.pts().unwrap().ticks(),50);assert_eq!(f.epoch(),Epoch(8));
 }
 #[test]fn registered_fixture_reorders_real_b(){
  let mut records=Vec::new();for (pts,dts,b) in [(-5i64,-6i64,I),(-3,-5,P),(-4,-4,B)]{records.extend(pts.to_le_bytes());records.extend(dts.to_le_bytes());records.extend((b.len()as u32).to_le_bytes());records.extend(b)}
  assert_eq!(fixture(32,32,&records).unwrap().len(),32*32*3/2*3);
 }
}
