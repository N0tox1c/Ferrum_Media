//! Native bounded RoQ temporal YUV444P8 profile, 30 fps.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
const PROFILE:&str="yuv444-temporal";
const ENC:&str="native.roq.yuv444-temporal.encode";
const DEC:&str="native.roq.yuv444-temporal.decode";
const GOP:usize=8;
const MAX_FRAMES:usize=32;
const MAX_PACKET:usize=280_000;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn clock()->TimeBase{TimeBase::new(1,30).unwrap()}
fn supported(s:VideoShape)->bool{s.format==PixelId::Yuv444p8&&(16..=256).contains(&s.width)&&(16..=256).contains(&s.height)&&s.width%16==0&&s.height%16==0}
fn config(c:&OpenConfig,d:Direction)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="roq"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(30,1).ok(){return None}let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};supported(shape).then_some(shape)
}
struct Life<O>{pending:Option<O>,end:bool,count:usize,next:Option<(StreamId,Epoch,i64)>}
impl<O> Life<O>{fn new()->Self{Self{pending:None,end:false,count:0,next:None}}
 fn ready(&self)->Result<bool>{if self.end{return Err(state("RoQ ended"))}Ok(self.pending.is_none())}
 fn time(&self,s:StreamId,e:Epoch,t:Option<Timestamp>,d:Option<Timestamp>)->Result<(StreamId,Epoch,i64)>{
  if self.count>=MAX_FRAMES{return Err(cap("RoQ sequence frame cap"))}let t=t.ok_or_else(||bad("RoQ PTS required"))?;
  if t.base()!=clock()||d!=Some(Timestamp::new(1,clock()))||self.next.is_some_and(|x|x!=(s,e,t.ticks())){return Err(bad("RoQ discontinuous sequence timing"))}
  Ok((s,e,t.ticks().checked_add(1).ok_or_else(||bad("RoQ timestamp overflow"))?))
 }
 fn commit(&mut self,v:O,next:(StreamId,Epoch,i64)){self.pending=Some(v);self.next=Some(next);self.count+=1}
 fn pull(&mut self)->Result<PullOutcome<O>>{Ok(match self.pending.take(){Some(v)=>PullOutcome::Item(v),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
}
struct D{shape:VideoShape,budget:MemoryBudget,d:crate::roqvideo80::Temporal,life:Life<Frame>}
impl CodecBackend<Packet,Frame> for D{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if !self.life.ready()?{return Ok(SubmitStatus::NeedOutput)}let b=p.payload().as_slice();if b.len()>MAX_PACKET{return Err(cap("RoQ packet size"))}if p.flags().corrupt||p.flags().discard||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("RoQ flags/metadata unsupported"))}
  let id=self.life.time(p.stream(),p.epoch(),p.pts(),p.duration())?;
  if self.shape.bytes()?>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("RoQ decode quota"))}
  let next=self.d.picture(self.shape,b,p.flags().key)?;
  let f=canonical_frame(self.shape,"roq",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&next.prior)?)?;
  self.d=next;self.life.commit(f,id);Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{self.life.pull()}fn finish(&mut self)->Result<()>{self.life.finish()}fn discard(&mut self,_:Epoch)->Result<()>{self.life=Life::new();self.d=crate::roqvideo80::Temporal::default();Ok(())}
}
struct E{shape:VideoShape,budget:MemoryBudget,d:crate::roqvideo80::Temporal,life:Life<Packet>}
impl CodecBackend<Frame,Packet> for E{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if !self.life.ready()?{return Ok(SubmitStatus::NeedOutput)}let Frame::Video(v)=f else{return Err(no("RoQ CPU video frame"))};
  if v.presentation().is_some()||v.desc().color!=crate::video::color_for("roq")||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("RoQ frame annotations"))}
  let id=self.life.time(f.stream(),f.epoch(),f.pts(),f.duration())?;let key=self.life.count%GOP==0;
  let b=crate::roqvideo80::encode_temporal(self.shape,&copy_tight(v,self.shape)?,(!key).then_some(&self.d),self.life.count<=1||self.life.count%GOP!=1)?;
  let next=self.d.picture(self.shape,&b,key)?;
  let p=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&b)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
  self.d=next;self.life.commit(p,id);Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{self.life.pull()}fn finish(&mut self)->Result<()>{self.life.finish()}fn discard(&mut self,_:Epoch)->Result<()>{self.life=Life::new();self.d=crate::roqvideo80::Temporal::default();Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=config(c,Direction::Decode).ok_or_else(||no("RoQ temporal decoder configuration"))?;Ok(Box::new(D{shape:s,budget:self.0.clone(),d:crate::roqvideo80::Temporal::default(),life:Life::new()}))}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let s=config(c,Direction::Encode).ok_or_else(||no("RoQ temporal encoder configuration"))?;Ok(Box::new(E{shape:s,budget:self.0.clone(),d:crate::roqvideo80::Temporal::default(),life:Life::new()}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for(id,op,f)in[(ENC,Operation::Encode,Factory::Encode(Box::new(Native(budget.clone())))),(DEC,Operation::Decode,Factory::Decode(Box::new(Native(budget.clone()))))]{b.register(Capability::new(id.into(),"roq".into(),vec![],MediaKind::Video,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,f)?}Ok(())}
pub fn fixture(enc:bool,w:u32,h:u32,n:usize,mut b:&[u8])->Result<Vec<u8>>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams,CodingHints};use fm_core::provider::{BackendPolicy,Instance};use fm_core::stream::StreamOptions;use fm_core::codec::{Encoder,Decoder,PushOutcome};
 let s=VideoShape{width:w,height:h,format:PixelId::Yuv444p8};if !supported(s)||!(1..=MAX_FRAMES).contains(&n){return Err(no("RoQ fixture geometry/count"))}let budget=MemoryBudget::new(16*1024*1024);let d=if enc{Direction::Encode}else{Direction::Decode};
 let c=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"roq",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(30,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let sel=cat.select(&c)?;if sel.capability().id()!=if enc{ENC}else{DEC}{return Err(state("wrong RoQ temporal provider"))}
 let dur=Some(Timestamp::new(1,clock()));let mut out=Vec::new();
 match sel.open()?.instance{
  Instance::Encode(mut e) if enc=>{let size=s.bytes()?;if b.len()!=size*n{return Err(bad("RoQ fixture raw count"))}
   for(i,b)in b.chunks_exact(size).enumerate(){let t=Some(Timestamp::new(i as i64-3,clock()));let f=canonical_frame(s,"roq",StreamId(0),Epoch(0),t,dur,SharedBytes::copy_from_slice(&budget,b)?)?;
    if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("RoQ fixture E blocked"))}let PullOutcome::Item(p)=e.pull()? else{return Err(state("RoQ missing encoded packet"))};if p.pts()!=t||p.duration()!=dur||p.dts()!=t||p.flags().key!=(i%GOP==0){return Err(state("RoQ packet contract"))}let b=p.payload().as_slice();out.extend_from_slice(&(b.len()as u32).to_le_bytes());out.extend_from_slice(b);
   }e.finish()?;if !matches!(e.pull()?,PullOutcome::Eof){return Err(state("RoQ encode drain"))}},
  Instance::Decode(mut d) if !enc=>{for i in 0..n{let len=u32::from_le_bytes(b.get(..4).ok_or_else(||bad("RoQ fixture packet size"))?.try_into().unwrap())as usize;if len==0||len>MAX_PACKET||len>b.len()-4{return Err(bad("RoQ fixture packet extent"))}let data=&b[4..4+len];b=&b[4+len..];let t=Some(Timestamp::new(i as i64-3,clock()));let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key:i%GOP==0,..Default::default()},..Default::default()},Default::default())?;
   if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("RoQ fixture D blocked"))}let PullOutcome::Item(f)=d.pull()?else{return Err(state("RoQ fixture no frame"))};if f.pts()!=t||f.duration()!=dur{return Err(state("RoQ frame contract"))}let Frame::Video(v)=f else{return Err(state("RoQ frame type"))};out.extend(copy_tight(&v,s)?);
  }if !b.is_empty(){return Err(bad("RoQ fixture trailing input"))}d.finish()?;if !matches!(d.pull()?,PullOutcome::Eof){return Err(state("RoQ decode drain"))}},_=>return Err(state("RoQ fixture direction"))
 }Ok(out)
}
#[test]
fn transaction_and_reset(){
 let s=VideoShape{width:16,height:16,format:PixelId::Yuv444p8};let b=[vec![12;256],vec![34;256],vec![56;256]].concat();
 let budget=MemoryBudget::new(1_000_000);let mut d=D{shape:s,budget:budget.clone(),d:crate::roqvideo80::Temporal::default(),life:Life::new()};
 let k=crate::roqvideo80::encode(s,&b).unwrap();
 let make=|data:&[u8],key:bool,t:i64|Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data).unwrap(),PacketHeader{pts:Some(Timestamp::new(t,clock())),dts:Some(Timestamp::new(t,clock())),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default()).unwrap();
 assert!(matches!(d.submit(&make(&k,true,0)).unwrap(),SubmitStatus::Accepted));
 let inter=crate::roqvideo80::encode_temporal(s,&b,Some(&d.d),true).unwrap();
 assert!(matches!(d.submit(&make(&inter,false,1)).unwrap(),SubmitStatus::NeedOutput));
 assert!(matches!(d.receive().unwrap(),PullOutcome::Item(_)));
 assert!(d.submit(&make(&inter[..inter.len()-1],false,1)).is_err());
 assert!(matches!(d.submit(&make(&inter,false,1)).unwrap(),SubmitStatus::Accepted));
 assert!(matches!(d.receive().unwrap(),PullOutcome::Item(_)));
 d.finish().unwrap();assert!(matches!(d.receive().unwrap(),PullOutcome::Eof));
 d.discard(Epoch(1)).unwrap();assert!(d.submit(&make(&inter,false,0)).is_err());
 assert!(matches!(d.submit(&make(&k,true,0)).unwrap(),SubmitStatus::Accepted));
}
