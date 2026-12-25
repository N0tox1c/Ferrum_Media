//! Brute Force & Ignorance (BFI) indexed video record decoder, independently
//! authored from wire grammar and synthetic oracle observations. Complete
//! RGB6 palette in codec configuration, top-down RGB24 expansion. Literal,
//! overlapping backward-copy (LZ), alternating-color pair and temporal skip
//! chains with short/extended lengths; optional stop retaining suffix.
//! Initial raster fully initialized; no audio/container/seek/concealment.
//! https://ffmpeg.org/doxygen/trunk/libavcodec_2bfi_8c_source.html
//! https://ffmpeg.org/doxygen/trunk/libavformat_2bfi_8c_source.html
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
const ID:&str="native.bfi.decode";
const MAX_FRAMES:usize=64;
const MAX_PACKET:usize=2*1024*1024;
const EXTRADATA:usize=768;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn supported(s:VideoShape)->bool{s.format==PixelId::Rgb24&&(1..=640).contains(&s.width)&&(1..=480).contains(&s.height)&&s.bytes().is_ok()}
fn palette(extra:&[u8])->Option<Vec<u8>>{
 if extra.len()!=EXTRADATA||extra.iter().any(|&v|v>63){return None}
 Some(extra.iter().map(|&v|(v<<2)|(v>>4)).collect())
}
fn config(c:&OpenConfig)->Option<(VideoShape,TimeBase,Vec<u8>)>{
 let s=c.stream();if c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="bfi"||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let clock=s.time_base()?;let p=s.params()?;if p.coding!=Default::default(){return None}
 let MediaParams::Video(v)=&p.media else{return None};let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
 if !supported(shape)||!(1..=60).any(|fps|TimeBase::new(1,fps).ok()==Some(clock)&&FrameRate::new(fps,1).ok()==v.nominal_fps){return None}
 Some((shape,clock,palette(s.extradata()?.as_slice())?))
}
fn take<'a>(b:&mut &'a[u8],n:usize)->Result<&'a[u8]>{let v=b.get(..n).ok_or_else(||bad("BFI truncated command"))?;*b=&b[n..];Ok(v)}
fn word(b:&mut &[u8])->Result<usize>{Ok(usize::from(u16::from_le_bytes(take(b,2)?.try_into().unwrap())))}
enum Op{Literal(usize),Back(usize,usize),Skip(usize),Pair(usize,u8,u8),Stop}
fn command(b:&mut &[u8])->Result<Op>{
 let flag=take(b,1)?[0];let mode=flag>>6;let short=usize::from(flag&63);
 if mode==1{
  let(count,dist)=if short==0{(usize::from(take(b,1)?[0]),word(b)?)}else{(short,usize::from(take(b,1)?[0]))};
  if count==0||dist==0{return Err(bad("BFI empty back chain/offset"))}
  return Ok(Op::Back(count*4,dist))
 }
 let count=if short==0{word(b)?}else{short};
 if count==0{return if mode==2{Ok(Op::Stop)}else{Err(bad("BFI empty chain"))}}
 Ok(match mode{
  0=>Op::Literal(count),
  2=>Op::Skip(count),
  3=>{let colors=take(b,2)?;Op::Pair(count,colors[0],colors[1])},
  _=>unreachable!()
 })
}
fn picture(s:VideoShape,prior:&[u8],mut b:&[u8],key:bool)->Result<Vec<u8>>{
 if !supported(s)||b.len()<5||b.len()>MAX_PACKET{return Err(bad("BFI packet extent"))}
 let pixels=s.bytes()?/3;let expected=u32::from_le_bytes(take(&mut b,4)?.try_into().unwrap())as usize;
 if expected!=pixels{return Err(bad("BFI unpacked raster extent"))}
 let first=prior.is_empty();if !first&&(key||prior.len()!=pixels){return Err(no("BFI later key/reference unsupported"))}
 let mut out=if first{vec![0;pixels]}else{prior.to_vec()};let mut at=0;let mut stop=false;
 while !b.is_empty(){
  match command(&mut b)?{
   Op::Stop=>{if !b.is_empty()||first&&at!=pixels{return Err(bad("BFI invalid stop"))}stop=true;break;}
   Op::Literal(n)=>{if n>pixels-at{return Err(bad("BFI literal extent"))}out[at..at+n].copy_from_slice(take(&mut b,n)?);at+=n;}
   Op::Back(n,dist)=>{
    if n>pixels-at||dist>at{return Err(bad("BFI back chain extent/reference"))}
    // Forward overlapping copies are intentional LZ-style replication of
    // newly reconstructed prefix, including preserved previous-frame pixels.
    for i in at..at+n{out[i]=out[i-dist]}at+=n;
   }
   Op::Skip(n)=>{if first||n>pixels-at{return Err(bad("BFI skip extent/reference"))}at+=n;}
   Op::Pair(n,a,c)=>{if n>(pixels-at)/2{return Err(bad("BFI pair extent"))}for p in out[at..at+2*n].chunks_exact_mut(2){p.copy_from_slice(&[a,c])}at+=2*n;}
  }
 }
 if !stop&&at!=pixels{return Err(bad("BFI incomplete raster without stop"))}Ok(out)
}
struct D{shape:VideoShape,palette:Vec<u8>,prior:Vec<u8>,budget:MemoryBudget,clock:TimeBase,pending:Option<Frame>,ended:bool,count:usize,next:Option<(StreamId,Epoch,i64)>}
impl D{fn new(shape:VideoShape,palette:Vec<u8>,budget:MemoryBudget,clock:TimeBase)->Self{Self{shape,palette,prior:Vec::new(),budget,clock,pending:None,ended:false,count:0,next:None}}}
impl CodecBackend<Packet,Frame> for D{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.ended{return Err(state("BFI ended"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}if self.count>=MAX_FRAMES{return Err(cap("BFI frame cap"))}
  if p.flags().corrupt||p.flags().discard||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("BFI flags/annotations"))}
  let t=p.pts().ok_or_else(||bad("BFI missing PTS"))?;
  if t.base()!=self.clock||p.duration()!=Some(Timestamp::new(1,self.clock))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),t.ticks())){return Err(bad("BFI discontinuous timestamps"))}
  let next=t.ticks().checked_add(1).ok_or_else(||bad("BFI timestamp overflow"))?;let bytes=self.shape.bytes()?;
  if bytes>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("BFI decode quota"))}
  let prior=picture(self.shape,&self.prior,p.payload().as_slice(),p.flags().key)?;
  let mut raw=Vec::with_capacity(bytes);for &x in &prior{let at=usize::from(x)*3;raw.extend_from_slice(&self.palette[at..at+3]);}
  let frame=canonical_frame(self.shape,"bfi",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&raw)?)?;
  self.prior=prior;self.pending=Some(frame);self.count+=1;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.ended=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.prior.clear();self.pending=None;self.ended=false;self.count=0;self.next=None;Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let(s,clock,pal)=config(c).ok_or_else(||no("BFI unsupported configuration"))?;Ok(Box::new(D::new(s,pal,self.0.clone(),clock)))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ID.into(),"bfi".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())}
/// Test record: real 768-byte RGB6 configuration then u32-le extent+packet.
pub fn fixture(w:u32,h:u32,fps:u32,n:usize,mut b:&[u8])->Result<Vec<u8>>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams};use fm_core::provider::{BackendPolicy,Instance};use fm_core::stream::StreamOptions;use fm_core::codec::{Decoder,PushOutcome};
 let shape=VideoShape{width:w,height:h,format:PixelId::Rgb24};
 if !supported(shape)||!(1..=60).contains(&fps)||!(1..=MAX_FRAMES).contains(&n){return Err(no("BFI fixture geometry/rate/count"))}
 let budget=MemoryBudget::new(16*1024*1024);let clock=TimeBase::new(1,fps)?;let extra=SharedBytes::copy_from_slice(&budget,take(&mut b,EXTRADATA)?)?;
 let c=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"bfi",StreamOptions{time_base:Some(clock),extradata:Some(extra),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(PixelId::Rgb24),nominal_fps:FrameRate::new(fps,1).ok()}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let sel=cat.select(&c)?;if sel.capability().id()!=ID{return Err(state("wrong BFI provider"))}
 let Instance::Decode(mut d)=sel.open()?.instance else{return Err(state("wrong BFI instance"))};
 let mut out=Vec::new();let dur=Some(Timestamp::new(1,clock));
 for i in 0..n{
  let len=u32::from_le_bytes(take(&mut b,4)?.try_into().unwrap())as usize;if len==0||len>MAX_PACKET{return Err(bad("BFI fixture packet extent"))}
  let data=take(&mut b,len)?;let key=i==0;let t=Some(Timestamp::new(i as i64-3,clock));let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
  if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("BFI fixture blocked"))}
  let PullOutcome::Item(f)=d.pull()?else{return Err(state("BFI fixture frame missing"))};
  if f.pts()!=t||f.duration()!=dur{return Err(state("BFI fixture timing"))}let Frame::Video(v)=f else{return Err(state("BFI fixture frame type"))};out.extend(copy_tight(&v,shape)?);
 }
 if !b.is_empty(){return Err(bad("BFI fixture trailing bytes"))}d.finish()?;if !matches!(d.pull()?,PullOutcome::Eof){return Err(state("BFI fixture drain"))}Ok(out)
}
#[test]
fn overlapping_copy_and_preserve(){
 let s=VideoShape{width:7,height:5,format:PixelId::Rgb24};let mut p=35u32.to_le_bytes().to_vec();p.extend([3,5,7,9,0x48,3,0x80,0,0]);let out=picture(s,&[],&p,true).unwrap();assert_eq!(&out[..9],&[5,7,9,5,7,9,5,7,9]);
 let mut q=35u32.to_le_bytes().to_vec();q.extend([0x83,0xc1,17,18,0x42,2,0x80,0,0]);let next=picture(s,&out,&q,false).unwrap();assert_eq!(&next[..9],&[5,7,9,17,18,17,18,17,18]);assert!(picture(s,&out,&q[..q.len()-1],false).is_err());assert!(picture(s,&[],&q,true).is_err());
}
