//! Simbiosis IMAX indexed video, sequential 320x160 RGB24 expansion.
//! Wire commands: short/extended skip, literal, run and bounded history copy.
//! The dictionary holds the first 32 KiB of literal symbols across packets,
//! not run or copied symbols. Palette side-data is canonical BGRA 256 entries
//! (all alpha 255), opaque namespace IMAX type 1, consumed on each update.
//! Requires complete raster accounting and a fully initialized first image;
//! no seek, damaged-frame concealment or container support. Format grammar
//! cross-checked against FFmpeg public IMX decoder/demuxer documentation:
//! https://ffmpeg.org/doxygen/trunk/libavcodec_2imx_8c_source.html
//! https://ffmpeg.org/doxygen/trunk/libavformat_2imx_8c_source.html
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader,PacketAnnotations,SideData,SideDataKind};
use fm_core::params::{FrameRate,MediaParams};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
const ID:&str="native.simbiosis_imx.decode";
const PIXELS:usize=320*160;
const MAX_PACKET:usize=2*PIXELS;
const MAX_FRAMES:usize=64;
pub const PALETTE:SideDataKind=SideDataKind::Opaque{namespace:*b"IMAX",type_id:1};
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn shape()->VideoShape{VideoShape{width:320,height:160,format:PixelId::Rgb24}}
fn config(c:&OpenConfig)->Option<TimeBase>{
 let s=c.stream();if c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="simbiosis_imx"||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let clock=s.time_base()?;let p=s.params()?;if p.coding!=Default::default(){return None}
 let MediaParams::Video(v)=&p.media else{return None};let z=v.coded?;
 if z.width!=320||z.height!=160||v.pixel_id!=Some(PixelId::Rgb24){return None}
 (1..=60).find(|&fps|TimeBase::new(1,fps).ok()==Some(clock)&&FrameRate::new(fps as u32,1).ok()==v.nominal_fps).map(|_|clock)
}
#[derive(Clone,Default)]
struct Picture{indices:Vec<u8>,history:Vec<u8>,palette:Vec<u8>}
fn take<'a>(b:&mut &'a[u8],n:usize)->Result<&'a[u8]>{let v=b.get(..n).ok_or_else(||bad("IMAX truncated command"))?;*b=&b[n..];Ok(v)}
impl Picture{
 fn next(&self,mut b:&[u8],pal:Option<&[u8]>,key:bool)->Result<Self>{
  if b.is_empty()||b.len()>MAX_PACKET{return Err(bad("IMAX packet size"))}
  let first=self.indices.is_empty();if first!=key{return Err(no("IMAX sequential initial key required; later keys unsupported"))}
  let palette=match pal{Some(p) if p.len()==1024&&p.chunks_exact(4).all(|x|x[3]==255)=>p.to_vec(),Some(_)=>return Err(bad("IMAX palette BGRA extent/alpha")),None if !first=>self.palette.clone(),None=>return Err(bad("IMAX initial palette missing"))};
  let mut indices=if first{vec![0;PIXELS]}else{self.indices.clone()};let mut history=self.history.clone();let mut at=0;
  while !b.is_empty(){
   let command=take(&mut b,1)?[0];let mode=command>>6;let low=usize::from(command&63);
   let count=match (mode,low){(3,_)=>low*64+usize::from(take(&mut b,1)?[0]),(1,0)=>0,_=>low};
   if mode==1&&low==0{
    let off=u16::from_le_bytes(take(&mut b,2)?.try_into().unwrap())as usize;let n=usize::from(take(&mut b,1)?[0]);
    if first||n==0||off+n>history.len()||n>PIXELS-at{return Err(bad("IMAX invalid history copy"))}
    indices[at..at+n].copy_from_slice(&history[off..off+n]);at+=n;continue
   }
   if count==0||count>PIXELS-at{return Err(bad("IMAX command raster extent"))}
   match mode{
    0|3=>if first{return Err(bad("IMAX initial frame cannot skip"))},
    1=>{let src=take(&mut b,count)?;indices[at..at+count].copy_from_slice(src);let n=count.min(32768-history.len());history.extend_from_slice(&src[..n]);},
    2=>{let value=take(&mut b,1)?[0];indices[at..at+count].fill(value);}
    _=>unreachable!()
   }at+=count;
  }
  if at!=PIXELS{return Err(bad("IMAX incomplete raster"))}
  Ok(Self{indices,history,palette})
 }
 fn rgb(&self)->Vec<u8>{
  let mut out=Vec::with_capacity(3*PIXELS);
  for &i in &self.indices{let p=4*usize::from(i);out.extend([self.palette[p+2],self.palette[p+1],self.palette[p]])}out
 }
}
struct D{picture:Picture,budget:MemoryBudget,clock:TimeBase,pending:Option<Frame>,ended:bool,count:usize,next:Option<(StreamId,Epoch,i64)>}
impl D{fn new(budget:MemoryBudget,clock:TimeBase)->Self{Self{picture:Picture::default(),budget,clock,pending:None,ended:false,count:0,next:None}}}
impl CodecBackend<Packet,Frame> for D{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.ended{return Err(state("IMAX ended"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}if self.count>=MAX_FRAMES{return Err(cap("IMAX frame cap"))}
  if p.flags().corrupt||p.flags().discard||p.dts()!=p.pts()||!p.metadata().is_empty(){return Err(no("IMAX flags/metadata unsupported"))}
  let palette=match p.side_data(){[]=>None,[x] if x.kind==PALETTE=>Some(x.data.as_slice()),_=>return Err(no("IMAX unexpected side data"))};
  let t=p.pts().ok_or_else(||bad("IMAX missing PTS"))?;
  if t.base()!=self.clock||p.duration()!=Some(Timestamp::new(1,self.clock))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),t.ticks())){return Err(bad("IMAX discontinuous timestamps"))}
  let next=t.ticks().checked_add(1).ok_or_else(||bad("IMAX timestamp overflow"))?;
  if 3*PIXELS>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("IMAX decode quota"))}
  let picture=self.picture.next(p.payload().as_slice(),palette,p.flags().key)?;
  let raw=picture.rgb();let frame=canonical_frame(shape(),"simbiosis_imx",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&raw)?)?;
  self.picture=picture;self.pending=Some(frame);self.count+=1;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.ended=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.budget.clone(),self.clock);Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let clock=config(c).ok_or_else(||no("IMAX unsupported configuration"))?;Ok(Box::new(D::new(self.0.clone(),clock)))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ID.into(),"simbiosis_imx".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())}
/// Test record: one-byte palette flag, optional complete BGRA table,
/// little-endian u32 packet extent and exact wire payload.
pub fn fixture(fps:u32,n:usize,mut b:&[u8])->Result<Vec<u8>>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams};use fm_core::provider::{BackendPolicy,Instance};use fm_core::stream::StreamOptions;use fm_core::codec::{Decoder,PushOutcome};
 if !(1..=60).contains(&fps)||!(1..=MAX_FRAMES).contains(&n){return Err(no("IMAX fixture rate/count"))}
 let budget=MemoryBudget::new(16*1024*1024);let clock=TimeBase::new(1,fps)?;let c=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"simbiosis_imx",StreamOptions{time_base:Some(clock),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:320,height:160}),pixel_id:Some(PixelId::Rgb24),nominal_fps:FrameRate::new(fps,1).ok()}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let sel=cat.select(&c)?;if sel.capability().id()!=ID{return Err(state("wrong IMAX provider"))}
 let Instance::Decode(mut d)=sel.open()?.instance else{return Err(state("wrong IMAX instance"))};
 let mut out=Vec::new();let dur=Some(Timestamp::new(1,clock));
 for i in 0..n{
  let flag=take(&mut b,1)?[0];let mut annotations=PacketAnnotations::default();
  match flag{0=>{},1=>annotations.push_side(SideData{kind:PALETTE,data:SharedBytes::copy_from_slice(&budget,take(&mut b,1024)?)?})?,_=>return Err(bad("IMAX fixture palette flag"))}
  let len=u32::from_le_bytes(take(&mut b,4)?.try_into().unwrap())as usize;
  if len==0||len>MAX_PACKET{return Err(bad("IMAX fixture packet extent"))}
  let t=Some(Timestamp::new(i as i64-3,clock));let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,take(&mut b,len)?)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key:i==0,..Default::default()},..Default::default()},annotations)?;
  if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("IMAX fixture blocked"))}
  let PullOutcome::Item(f)=d.pull()?else{return Err(state("IMAX fixture frame missing"))};
  if f.pts()!=t||f.duration()!=dur{return Err(state("IMAX fixture timing"))}let Frame::Video(v)=f else{return Err(state("IMAX fixture frame type"))};out.extend(copy_tight(&v,shape())?);
 }
 if !b.is_empty(){return Err(bad("IMAX fixture trailing bytes"))}d.finish()?;if !matches!(d.pull()?,PullOutcome::Eof){return Err(state("IMAX fixture drain"))}Ok(out)
}
#[test]
fn dictionary_and_rollback(){
 let pal=[0,0,0,255].repeat(256);let mut key=Vec::new();for _ in 0..800{key.extend([0x81,7]);key.push(0x7f);key.extend([17;63]);}
 let p=Picture::default().next(&key,Some(&pal),true).unwrap();assert_eq!(p.history.len(),32768);assert_eq!(p.indices.len(),PIXELS);assert_eq!(p.indices[0],7);
 let mut delta=vec![0x40,0xff,0x7f,1];let mut left=PIXELS-1;
 while left>0{let n=left.min(4095);delta.extend([0xc0|(n/64)as u8,(n%64)as u8]);left-=n}
 assert_eq!(p.next(&delta,None,false).unwrap().indices[0],17);assert!(p.next(&delta[..delta.len()-1],None,false).is_err());assert_eq!(p.indices[0],7);
}
