//! Q-team QPEG, independent wire-grammar implementation. Intra mode 0x10
//! and delta mode 0 only, fixed BGR0 palette in codec extradata, RGB24 output.
//! Bottom-up row raster; literal/RLE variable lengths, delta lookup table
//! from the packet, three skip lengths and end-of-picture. No motion mode
//! or proprietary-derived motion-size tables, palette updates or demux.
//! Format grammar verified against synthetic AVI and external FFmpeg9.1:
//! https://ffmpeg.org/doxygen/trunk/qpeg_8c_source.html
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
const ID:&str="native.qpeg.decode";
const MAX_FRAMES:usize=64;
const MAX_PACKET:usize=2*1024*1024;
const EXTRADATA:usize=1024;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn supported(s:VideoShape)->bool{s.format==PixelId::Rgb24&&(1..=640).contains(&s.width)&&(1..=480).contains(&s.height)&&s.bytes().is_ok()}
fn palette(extra:&[u8])->Option<Vec<u8>>{
 if extra.len()!=EXTRADATA{return None}
 let mut rgb=Vec::with_capacity(768);for x in extra.chunks_exact(4){if x[3]!=0{return None}rgb.extend([x[2],x[1],x[0]])}Some(rgb)
}
fn config(c:&OpenConfig)->Option<(VideoShape,TimeBase,Vec<u8>)>{
 let s=c.stream();if c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="qpeg"||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let clock=s.time_base()?;let p=s.params()?;if p.coding!=Default::default(){return None}
 let MediaParams::Video(v)=&p.media else{return None};let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
 if !supported(shape)||!(1..=60).any(|fps|TimeBase::new(1,fps).ok()==Some(clock)&&FrameRate::new(fps,1).ok()==v.nominal_fps){return None}
 Some((shape,clock,palette(s.extradata()?.as_slice())?))
}
fn take<'a>(b:&mut &'a[u8],n:usize)->Result<&'a[u8]>{let v=b.get(..n).ok_or_else(||bad("QPEG truncated command"))?;*b=&b[n..];Ok(v)}
enum Op{Literal(usize),Fill(usize,u8),Skip(usize),Stop}
fn word(b:&mut &[u8])->Result<usize>{Ok(usize::from(u16::from_be_bytes(take(b,2)?.try_into().unwrap())))}
fn command(b:&mut &[u8],mode:u8,table:&[u8])->Result<Op>{
 let op=take(b,1)?[0];let x=usize::from(op);
 if mode==0x10{
  if op==0xfc{return Ok(Op::Stop)}
  if op>=0xe0{
   let count=match op{0xf8..=0xff=>(x&7)*65536+word(b)?+2,0xf0..=0xf7=>(x&15)*256+usize::from(take(b,1)?[0])+2,_=>(x&31)+2};
   return Ok(Op::Fill(count,take(b,1)?[0]))
  }
  let n=match op{0xc0..=0xdf=>(x&63)*65536+word(b)?+1,0x80..=0xbf=>(x&127)*256+usize::from(take(b,1)?[0])+1,_=>x+1};return Ok(Op::Literal(n))
 }
 Ok(match op{
  0=>Op::Skip(1),
  1..=0x7f=>Op::Fill(1,table[x]),
  0x80=>Op::Skip(64+usize::from(take(b,1)?[0])),
  0x81=>Op::Skip(320+usize::from(take(b,1)?[0])),
  0x82..=0xbf=>Op::Skip(x&63),
  0xc0..=0xdf=>Op::Literal((x&31)+1),
  0xe0=>Op::Stop,
  _=>Op::Fill((x&31)+1,take(b,1)?[0])
 })
}
fn picture(s:VideoShape,prior:&[u8],mut b:&[u8],key:bool)->Result<Vec<u8>>{
 if !supported(s)||b.len()<135||b.len()>MAX_PACKET{return Err(bad("QPEG packet extent"))}
 let head=take(&mut b,134)?;let mode=head[133];let table=&head[4..132];
 if !matches!(mode,0|0x10)||key!=(mode==0x10){return Err(no("QPEG only intra and no-motion delta modes; key flag must match"))}
 let pixels=s.bytes()?/3;let intra=mode==0x10;if !intra&&prior.len()!=pixels{return Err(state("QPEG missing reference"))}
 // Store indices in the bottom-up wire raster. Flip row order on RGB output.
 let mut out=if intra{vec![0;pixels]}else{prior.to_vec()};let mut at=0;let mut stop=false;
 while !b.is_empty(){
  match command(&mut b,mode,table)?{
   Op::Stop=>{if !b.is_empty()||intra&&at!=pixels{return Err(bad("QPEG invalid stop"))}stop=true;break;}
   Op::Literal(n)=>{if n>pixels-at{return Err(bad("QPEG literal extent"))}out[at..at+n].copy_from_slice(take(&mut b,n)?);at+=n;}
   Op::Fill(n,v)=>{if n>pixels-at{return Err(bad("QPEG fill extent"))}out[at..at+n].fill(v);at+=n;}
   Op::Skip(n)=>{if intra||n>pixels-at{return Err(bad("QPEG skip extent/reference"))}at+=n;}
  }
 }
 if !stop&&at!=pixels{return Err(bad("QPEG incomplete raster without stop"))}Ok(out)
}
struct D{shape:VideoShape,palette:Vec<u8>,prior:Vec<u8>,budget:MemoryBudget,clock:TimeBase,pending:Option<Frame>,ended:bool,count:usize,next:Option<(StreamId,Epoch,i64)>}
impl D{fn new(shape:VideoShape,palette:Vec<u8>,budget:MemoryBudget,clock:TimeBase)->Self{Self{shape,palette,prior:Vec::new(),budget,clock,pending:None,ended:false,count:0,next:None}}}
impl CodecBackend<Packet,Frame> for D{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.ended{return Err(state("QPEG ended"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}if self.count>=MAX_FRAMES{return Err(cap("QPEG frame cap"))}
  if p.flags().corrupt||p.flags().discard||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("QPEG flags/annotations"))}
  let t=p.pts().ok_or_else(||bad("QPEG missing PTS"))?;
  if t.base()!=self.clock||p.duration()!=Some(Timestamp::new(1,self.clock))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),t.ticks())){return Err(bad("QPEG discontinuous timestamps"))}
  let next=t.ticks().checked_add(1).ok_or_else(||bad("QPEG timestamp overflow"))?;let bytes=self.shape.bytes()?;
  if bytes>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("QPEG decode quota"))}
  let prior=picture(self.shape,&self.prior,p.payload().as_slice(),p.flags().key)?;
  let mut raw=Vec::with_capacity(bytes);for row in prior.chunks_exact(self.shape.width as usize).rev(){for &x in row{let at=usize::from(x)*3;raw.extend_from_slice(&self.palette[at..at+3]);}}
  let frame=canonical_frame(self.shape,"qpeg",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&raw)?)?;
  self.prior=prior;self.pending=Some(frame);self.count+=1;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.ended=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.prior.clear();self.pending=None;self.ended=false;self.count=0;self.next=None;Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let(s,clock,pal)=config(c).ok_or_else(||no("QPEG unsupported configuration"))?;Ok(Box::new(D::new(s,pal,self.0.clone(),clock)))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ID.into(),"qpeg".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())}
/// Test record: real 1024-byte configuration then u32-le extent+packet.
pub fn fixture(w:u32,h:u32,fps:u32,n:usize,mut b:&[u8])->Result<Vec<u8>>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams};use fm_core::provider::{BackendPolicy,Instance};use fm_core::stream::StreamOptions;use fm_core::codec::{Decoder,PushOutcome};
 let shape=VideoShape{width:w,height:h,format:PixelId::Rgb24};
 if !supported(shape)||!(1..=60).contains(&fps)||!(1..=MAX_FRAMES).contains(&n){return Err(no("QPEG fixture geometry/rate/count"))}
 let budget=MemoryBudget::new(16*1024*1024);let clock=TimeBase::new(1,fps)?;let extra=SharedBytes::copy_from_slice(&budget,take(&mut b,EXTRADATA)?)?;
 let c=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"qpeg",StreamOptions{time_base:Some(clock),extradata:Some(extra),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(PixelId::Rgb24),nominal_fps:FrameRate::new(fps,1).ok()}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let sel=cat.select(&c)?;if sel.capability().id()!=ID{return Err(state("wrong QPEG provider"))}
 let Instance::Decode(mut d)=sel.open()?.instance else{return Err(state("wrong QPEG instance"))};
 let mut out=Vec::new();let dur=Some(Timestamp::new(1,clock));
 for i in 0..n{
  let len=u32::from_le_bytes(take(&mut b,4)?.try_into().unwrap())as usize;if len==0||len>MAX_PACKET{return Err(bad("QPEG fixture packet extent"))}
  let data=take(&mut b,len)?;let key=data.get(133)==Some(&0x10);let t=Some(Timestamp::new(i as i64-3,clock));let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
  if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("QPEG fixture blocked"))}
  let PullOutcome::Item(f)=d.pull()?else{return Err(state("QPEG fixture frame missing"))};
  if f.pts()!=t||f.duration()!=dur{return Err(state("QPEG fixture timing"))}let Frame::Video(v)=f else{return Err(state("QPEG fixture frame type"))};out.extend(copy_tight(&v,shape)?);
 }
 if !b.is_empty(){return Err(bad("QPEG fixture trailing bytes"))}d.finish()?;if !matches!(d.pull()?,PullOutcome::Eof){return Err(state("QPEG fixture drain"))}Ok(out)
}
#[test]
fn raster_and_delta(){
 let s=VideoShape{width:7,height:5,format:PixelId::Rgb24};let mut p=vec![0;134];p[133]=0x10;p.extend([0xf0,33,17]);let out=picture(s,&[],&p,true).unwrap();assert_eq!(out,vec![17;35]);
 let mut q=vec![0;134];q[4+2]=43;q.extend([0x83,2,0xc0,44,0xe0]);let next=picture(s,&out,&q,false).unwrap();assert_eq!(&next[..7],&[17,17,17,43,44,17,17]);assert!(picture(s,&out,&q[..q.len()-1],false).is_err());assert!(picture(s,&[],&q,false).is_err());
}
