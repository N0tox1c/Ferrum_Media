//! VMware VMnc screen video, independently authored RFB rectangle parser.
//! Canonical RGB888 in 32-bit RFB pixels, both byte orders; full-key WMVi
//! descriptor and complete coverage, followed by raw/Hextile rectangle
//! updates. No cursor pseudo-encodings, palette/16-bit, screen resize,
//! proprietary tables or RFB network transport. Strict bounded RFC6143
//! Hextile state, with external FFmpeg9.1 oracle for VMnc container mapping.
//! https://www.rfc-editor.org/rfc/rfc6143.html §7.7.1, §7.7.4
//! https://ffmpeg.org/doxygen/trunk/vmnc_8c_source.html
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
const ID:&str="native.vmnc.decode";
const MAX_FRAMES:usize=32;
const MAX_PACKET:usize=16*1024*1024;
const MAX_RECTS:usize=256;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn supported(s:VideoShape)->bool{s.format==PixelId::Rgb24&&(1..=1920).contains(&s.width)&&(1..=1080).contains(&s.height)&&s.bytes().is_ok()}
fn config(c:&OpenConfig)->Option<(VideoShape,TimeBase)>{
 let s=c.stream();if c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="vmnc"||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let clock=s.time_base()?;let p=s.params()?;if p.coding!=Default::default(){return None}
 let MediaParams::Video(v)=&p.media else{return None};let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
 if !supported(shape)||!(1..=60).any(|fps|TimeBase::new(1,fps).ok()==Some(clock)&&FrameRate::new(fps,1).ok()==v.nominal_fps){return None}
 Some((shape,clock))
}
fn take<'a>(b:&mut &'a[u8],n:usize)->Result<&'a[u8]>{let v=b.get(..n).ok_or_else(||bad("VMnc truncated command"))?;*b=&b[n..];Ok(v)}
#[derive(Clone,Copy)]
struct Rect{x:usize,y:usize,w:usize,h:usize}
impl Rect{
 fn area(self)->usize{self.w*self.h}
 fn within(self,w:usize,h:usize)->bool{self.w!=0&&self.h!=0&&self.x+self.w<=w&&self.y+self.h<=h}
}
fn word(b:&mut &[u8])->Result<usize>{Ok(usize::from(u16::from_be_bytes(take(b,2)?.try_into().unwrap())))}
fn pixel(b:&mut &[u8],be:bool)->Result<[u8;3]>{
 let q:[u8;4]=take(b,4)?.try_into().unwrap();let v=if be{u32::from_be_bytes(q)}else{u32::from_le_bytes(q)};
 Ok([(v>>16)as u8,(v>>8)as u8,v as u8])
}
fn paint(dst:&mut[u8],stride:usize,r:Rect,c:[u8;3]){
 for y in r.y..r.y+r.h{let a=3*(y*stride+r.x);for p in dst[a..a+3*r.w].chunks_exact_mut(3){p.copy_from_slice(&c)}}
}
fn raw(dst:&mut[u8],stride:usize,r:Rect,b:&mut &[u8],be:bool)->Result<()>{
 for y in r.y..r.y+r.h{let a=3*(y*stride+r.x);for p in dst[a..a+3*r.w].chunks_exact_mut(3){p.copy_from_slice(&pixel(b,be)?);}}Ok(())
}
fn hextile(dst:&mut[u8],stride:usize,r:Rect,b:&mut &[u8],be:bool)->Result<()>{
 // RFB 6143 §7.7.4: background and foreground state is rectangle-local,
 // and a raw tile invalidates both. Colored subrectangles invalidate fg.
 let(mut bg,mut fg)=(None,None);
 for y in (0..r.h).step_by(16){for x in (0..r.w).step_by(16){
  let t=Rect{x:r.x+x,y:r.y+y,w:(r.w-x).min(16),h:(r.h-y).min(16)};
  let flags=take(b,1)?[0];if flags&!31!=0{return Err(bad("VMnc invalid Hextile flags"))}
  if flags&1!=0{if flags!=1{return Err(no("VMnc canonical raw tile flags required"))}raw(dst,stride,t,b,be)?;bg=None;fg=None;continue}
  let colored=flags&16!=0;let has_sub=flags&8!=0;
  if colored&&(!has_sub||flags&4!=0){return Err(bad("VMnc conflicting Hextile flags"))}
  if flags&2!=0{bg=Some(pixel(b,be)?)}if flags&4!=0{fg=Some(pixel(b,be)?)}
  paint(dst,stride,t,bg.ok_or_else(||bad("VMnc undefined Hextile background"))?);
  let count=if has_sub{usize::from(take(b,1)?[0])}else{0};let mut work=0;
  for _ in 0..count{
   let c=if colored{pixel(b,be)?}else{fg.ok_or_else(||bad("VMnc undefined Hextile foreground"))?};
   let a=take(b,2)?;let q=Rect{x:usize::from(a[0]>>4),y:usize::from(a[0]&15),w:usize::from(a[1]>>4)+1,h:usize::from(a[1]&15)+1};
   if !q.within(t.w,t.h){return Err(bad("VMnc Hextile subrectangle outside tile"))}
   work+=q.area();if work>16*t.area(){return Err(cap("VMnc Hextile overlapping work cap"))}
   paint(dst,stride,Rect{x:t.x+q.x,y:t.y+q.y,..q},c);
  }
  if colored{fg=None}
 }}Ok(())
}
#[derive(Clone,Default)]
struct Picture{rgb:Vec<u8>,be:bool}
impl Picture{
 fn next(&self,s:VideoShape,mut b:&[u8],key:bool)->Result<Self>{
  if !supported(s)||b.len()>MAX_PACKET||take(&mut b,2)?!=[0,0]{return Err(bad("VMnc packet header/extent"))}
  let count=word(&mut b)?;if count==0||count>MAX_RECTS||12*count>b.len(){return Err(bad("VMnc rectangle count"))}
  let(w,h)=(s.width as usize,s.height as usize);let pixels=w*h;
  if !key&&self.rgb.len()!=3*pixels{return Err(state("VMnc missing initialized reference"))}
  let mut rgb=if key{vec![0;3*pixels]}else{self.rgb.clone()};let mut coverage=if key{vec![false;pixels]}else{Vec::new()};
  let mut be=self.be;let mut total=0usize;
  for i in 0..count{
   let r=Rect{x:word(&mut b)?,y:word(&mut b)?,w:word(&mut b)?,h:word(&mut b)?};
   let enc=u32::from_be_bytes(take(&mut b,4)?.try_into().unwrap());
   if key&&i==0{
    if enc!=u32::from_be_bytes(*b"WMVi")||r.x!=0||r.y!=0||r.w!=w||r.h!=h{return Err(bad("VMnc key requires full-frame WMVi descriptor"))}
    let pf=take(&mut b,16)?;
    if pf[..2]!=[32,24]||pf[2]>1||pf[3..]!=[1,0,255,0,255,0,255,16,8,0,0,0,0]{return Err(no("VMnc only RGB888 32-bit RFB descriptor admitted"))}
    be=pf[2]!=0;continue
   }
   if !r.within(w,h){return Err(bad("VMnc rectangle outside picture"))}
   total+=r.area();if total>4*pixels{return Err(cap("VMnc overlapping rectangles work cap"))}
   match enc{0=>raw(&mut rgb,w,r,&mut b,be)?,5=>hextile(&mut rgb,w,r,&mut b,be)?,_=>return Err(no("VMnc unsupported rectangle encoding"))}
   if key{for y in r.y..r.y+r.h{coverage[y*w+r.x..y*w+r.x+r.w].fill(true)}}
  }
  if !b.is_empty()||key&&coverage.iter().any(|&v|!v){return Err(bad("VMnc trailing data or incomplete key coverage"))}
  Ok(Self{rgb,be})
 }
}
struct D{shape:VideoShape,picture:Picture,budget:MemoryBudget,clock:TimeBase,pending:Option<Frame>,ended:bool,count:usize,next:Option<(StreamId,Epoch,i64)>}
impl D{fn new(shape:VideoShape,budget:MemoryBudget,clock:TimeBase)->Self{Self{shape,picture:Picture::default(),budget,clock,pending:None,ended:false,count:0,next:None}}}
impl CodecBackend<Packet,Frame> for D{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.ended{return Err(state("VMnc ended"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}if self.count>=MAX_FRAMES{return Err(cap("VMnc frame cap"))}
  if p.flags().corrupt||p.flags().discard||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("VMnc flags/annotations"))}
  let t=p.pts().ok_or_else(||bad("VMnc missing PTS"))?;
  if t.base()!=self.clock||p.duration()!=Some(Timestamp::new(1,self.clock))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),t.ticks())){return Err(bad("VMnc discontinuous timestamps"))}
  let next=t.ticks().checked_add(1).ok_or_else(||bad("VMnc timestamp overflow"))?;let bytes=self.shape.bytes()?;
  if bytes>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("VMnc decode quota"))}
  let picture=self.picture.next(self.shape,p.payload().as_slice(),p.flags().key)?;
  let frame=canonical_frame(self.shape,"vmnc",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&picture.rgb)?)?;
  self.picture=picture;self.pending=Some(frame);self.count+=1;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.ended=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.picture=Picture::default();self.pending=None;self.ended=false;self.count=0;self.next=None;Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let(s,clock)=config(c).ok_or_else(||no("VMnc unsupported configuration"))?;Ok(Box::new(D::new(s,self.0.clone(),clock)))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ID.into(),"vmnc".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())}
/// Test record: u32-le extent+packet.
pub fn fixture(w:u32,h:u32,fps:u32,n:usize,mut b:&[u8])->Result<Vec<u8>>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams};use fm_core::provider::{BackendPolicy,Instance};use fm_core::stream::StreamOptions;use fm_core::codec::{Decoder,PushOutcome};
 let shape=VideoShape{width:w,height:h,format:PixelId::Rgb24};
 if !supported(shape)||!(1..=60).contains(&fps)||!(1..=MAX_FRAMES).contains(&n){return Err(no("VMnc fixture geometry/rate/count"))}
 let budget=MemoryBudget::new(32*1024*1024);let clock=TimeBase::new(1,fps)?;if shape.bytes()?.checked_mul(n).is_none_or(|x|x>64*1024*1024){return Err(cap("VMnc fixture output cap"))}
 let c=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"vmnc",StreamOptions{time_base:Some(clock),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(PixelId::Rgb24),nominal_fps:FrameRate::new(fps,1).ok()}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let sel=cat.select(&c)?;if sel.capability().id()!=ID{return Err(state("wrong VMnc provider"))}
 let Instance::Decode(mut d)=sel.open()?.instance else{return Err(state("wrong VMnc instance"))};
 let mut out=Vec::new();let dur=Some(Timestamp::new(1,clock));
 for i in 0..n{
  let len=u32::from_le_bytes(take(&mut b,4)?.try_into().unwrap())as usize;if len==0||len>MAX_PACKET{return Err(bad("VMnc fixture packet extent"))}
  let data=take(&mut b,len)?;let key=data.get(12..16)==Some(b"WMVi");let t=Some(Timestamp::new(i as i64-3,clock));let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
  if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("VMnc fixture blocked"))}
  let PullOutcome::Item(f)=d.pull()?else{return Err(state("VMnc fixture frame missing"))};
  if f.pts()!=t||f.duration()!=dur{return Err(state("VMnc fixture timing"))}let Frame::Video(v)=f else{return Err(state("VMnc fixture frame type"))};out.extend(copy_tight(&v,shape)?);
 }
 if !b.is_empty(){return Err(bad("VMnc fixture trailing bytes"))}d.finish()?;if !matches!(d.pull()?,PullOutcome::Eof){return Err(state("VMnc fixture drain"))}Ok(out)
}
#[test]
fn raw_and_delta_rollback(){
 let s=VideoShape{width:3,height:2,format:PixelId::Rgb24};
 let mut key=vec![0,0,0,2,0,0,0,0,0,3,0,2];key.extend(b"WMVi");key.extend([32,24,0,1,0,255,0,255,0,255,16,8,0,0,0,0]);key.extend([0,0,0,0,0,3,0,2,0,0,0,0]);key.extend([9,8,7,0].repeat(6));
 let p=Picture::default().next(s,&key,true).unwrap();assert_eq!(p.rgb,[7,8,9].repeat(6));
 let q=[0,0,0,1,0,1,0,0,0,1,0,2,0,0,0,5,2,3,4,5,0];
 let n=p.next(s,&q,false).unwrap();assert_eq!(&n.rgb[3..6],&[5,4,3]);assert_eq!(&n.rgb[12..15],&[5,4,3]);assert!(p.next(s,&q[..q.len()-1],false).is_err());assert_eq!(p.rgb,[7,8,9].repeat(6));
}
