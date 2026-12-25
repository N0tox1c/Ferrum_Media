//! CamStudio CSCD LZO1X temporal BGR24: full key frame or wrapping
//! byte-wise difference to previous picture. DWORD padding is not visible.
//! No other compression methods, codecs, bit depths, or private headers.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch,Frame,MemoryBudget,Packet,SharedBytes,StreamId,TimeBase,Timestamp,MediaError,ErrorKind,Result};
use fm_core::codec::{Decoder,PullOutcome,PushOutcome,SubmitStatus};
use fm_core::params::{FrameRate,MediaParams,ProfileId,CodecParams,CodedSize,VideoParams,CodingHints};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,DecodeFactory,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::stream::StreamOptions;
use fm_core::layout::PixelId;
pub(crate) const PROFILE:&str="lzo-bgr24-temporal";
const ID:&str="native.cscd.lzo-bgr24-temporal.decode";
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"CSCD temporal input")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"CSCD temporal lifecycle")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"CSCD temporal bounds")}
pub(crate) fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn config(c:&OpenConfig)->Option<VideoShape>{config_direction(c,Direction::Decode)}
pub(crate) fn config_direction(c:&OpenConfig,d:Direction)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="cscd"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};crate::cscd60::supported(shape).then_some(shape)
}
fn picture(shape:VideoShape,p:&[u8],prior:Option<&[u8]>,key:bool)->Result<Vec<u8>>{
 if p.get(..2)!=Some(if key{&[1,0]}else{&[0,0]}){return Err(bad())}
 if !key&&prior.is_none(){return Err(bad())}
 let mut out=crate::cscd60::decode_residual(shape,p)?;
 if !key{let old=prior.ok_or_else(bad)?;if old.len()!=out.len(){return Err(bad())}for(a,b)in out.iter_mut().zip(old){*a=a.wrapping_add(*b)}}
 Ok(out)
}
struct Native(MemoryBudget);
struct Backend{shape:VideoShape,budget:MemoryBudget,prior:Option<SharedBytes>,pending:Option<Frame>,end:bool,next:Option<i64>,count:usize}
impl CodecBackend<Packet,Frame> for Backend{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.end{return Err(state())}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let t=p.pts().ok_or_else(bad)?;if t.base()!=clock()||p.dts()!=Some(t)||p.duration()!=Some(Timestamp::new(1,clock()))||self.next.is_some_and(|x|x!=t.ticks())||p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(bad())}
  if self.count>=512{return Err(cap())}let next=t.ticks().checked_add(1).ok_or_else(bad)?;
  let raw=picture(self.shape,p.payload().as_slice(),self.prior.as_ref().map(|b|b.as_slice()),p.flags().key)?;
  let bytes=SharedBytes::copy_from_slice(&self.budget,&raw)?;
  let frame=canonical_frame(self.shape,"cscd",p.stream(),p.epoch(),p.pts(),p.duration(),bytes.clone())?;
  self.prior=Some(bytes);self.pending=Some(frame);self.next=Some(next);self.count+=1;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;self.prior=None;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.prior=None;self.pending=None;self.end=false;self.next=None;self.count=0;Ok(())}
}
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=config(c).ok_or_else(bad)?;Ok(Box::new(Backend{shape:s,budget:self.0.clone(),prior:None,pending:None,end:false,next:None,count:0}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ID.into(),"cscd".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())}
pub(crate) fn cfg(s:VideoShape,profile:&str,d:Direction)->Result<OpenConfig>{OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"cscd",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(profile.into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)}
fn packet(b:&MemoryBudget,p:&[u8],epoch:u64,i:i64,key:bool)->Result<Packet>{let t=Some(Timestamp::new(i,clock()));Packet::new(StreamId(0),Epoch(epoch),SharedBytes::copy_from_slice(b,p)?,PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())}
fn pull(dec:&mut impl Decoder,s:VideoShape,epoch:u64,t:i64,out:&mut Vec<u8>)->Result<()>{
 let PullOutcome::Item(f)=dec.pull()?else{return Err(state())};if f.stream()!=StreamId(0)||f.epoch()!=Epoch(epoch)||f.pts()!=Some(Timestamp::new(t,clock()))||f.duration()!=Some(Timestamp::new(1,clock())){return Err(state())}
 let Frame::Video(v)=f else{return Err(state())};out.extend(copy_tight(&v,s)?);Ok(())
}
pub fn fixture(w:u32,h:u32,mut b:&[u8])->Result<Vec<u8>>{
 let s=VideoShape{width:w,height:h,format:PixelId::Bgr24};let n=s.bytes()?;
 let budget=MemoryBudget::new(96*1024*1024);let cat=crate::catalog(&budget)?;let config=cfg(s,PROFILE,Direction::Decode)?;let sel=cat.select(&config)?;
 if sel.capability().id()!=ID||cat.select(&cfg(s,"bad",Direction::Decode)?).is_ok(){return Err(state())}
 let Instance::Decode(mut dec)=sel.open()?.instance else{return Err(state())};
 let mut out=Vec::new();let mut i=0i64;let mut pending=None;let mut first=None;let mut delta=None;
 while !b.is_empty(){if i>=512||(i as usize+1)*n>64*1024*1024{return Err(cap())}
  // Explicit independent key flag + BE sample size.
  let h=b.get(..5).ok_or_else(bad)?;let len=u32::from_be_bytes(h[1..5].try_into().unwrap())as usize;let key=match h[0]{0=>false,1=>true,_=>return Err(bad())};
  if len==0||len>crate::MAX_CODED_VIDEO_BYTES{return Err(bad())}let p=b.get(5..5+len).ok_or_else(bad)?;b=&b[5+len..];if i==0{first=Some(p)}if !key{delta=Some(p)}
  let t=i-5;let pkt=packet(&budget,p,0,t,key)?;
  if let Some(old)=pending.take(){let PushOutcome::NeedOutput(pkt)=dec.push(pkt).map_err(|e|e.error)?else{return Err(state())};pull(&mut dec,s,0,old,&mut out)?;if !matches!(dec.push(pkt).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state())}}
  else if !matches!(dec.push(pkt).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state())}
  pending=Some(t);i+=1;
 }
 dec.finish()?;pull(&mut dec,s,0,pending.ok_or_else(bad)?,&mut out)?;
 if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state())}dec.reset(Epoch(1))?;
 if let Some(p)=delta{if dec.push(packet(&budget,p,1,0,false)?).is_ok(){return Err(state())}dec.reset(Epoch(2))?}
 let ep=if delta.is_some(){2}else{1};let first=first.ok_or_else(bad)?;
 if !matches!(dec.push(packet(&budget,first,ep,99,true)?).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state())}
 let mut got=Vec::new();pull(&mut dec,s,ep,99,&mut got)?;if got!=out[..n]{return Err(state())}
 if dec.push(packet(&budget,first,ep,101,true)?).is_ok(){return Err(state())}Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn wrapped_residual(){let s=VideoShape{width:1,height:1,format:PixelId::Bgr24};let p=[0,0,21,255,1,128,0,17,0,0];assert_eq!(picture(s,&p,Some(&[2,255,128]),false).unwrap(),[1,0,0]);assert!(picture(s,&p,None,false).is_err());assert!(picture(s,&p,Some(&[2,255,128]),true).is_err());}}
