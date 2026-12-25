//! QuickTime Animation previous-picture update for RGB24 and ARGB32 samples.
//! A seven-byte no-change sample repeats a frame. Partial updates preserve all
//! omitted pixels, including transparent RGB. The caller owns the reference;
//! errors never mutate it. Full initial frames use the independent intra path.
use crate::video::VideoShape;
use fm_core::{layout::PixelId, ErrorKind, MediaError, Result};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"qtrle temporal packet/extent")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"qtrle temporal buffer limit")}
fn take<'a>(p:&mut &'a[u8],n:usize)->Result<&'a[u8]>{let(a,b)=p.split_at_checked(n).ok_or_else(bad)?;*p=b;Ok(a)}
fn word(p:&mut &[u8])->Result<usize>{Ok(u16::from_be_bytes(take(p,2)?.try_into().unwrap())as usize)}
pub fn decode(shape:VideoShape,input:&[u8],previous:Option<&[u8]>)->Result<Vec<u8>>{
 let n=shape.bytes()?;let(w,h)=(shape.width as usize,shape.height as usize);
 let c=match shape.format{PixelId::Rgb24=>3,PixelId::Rgba8=>4,_=>return Err(bad())};
 if input.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(limit())}
 let Some(prev)=previous else{return crate::lossless_video08::decode(input,shape)};
 if prev.len()!=n{return Err(bad())}
 let mut p=input;
 if u32::from_be_bytes(take(&mut p,4)?.try_into().unwrap()) as usize!=input.len(){return Err(bad())}
 let flags=word(&mut p)?;
 let(first,count)=match flags{0=>(0,h),8=>{let start=word(&mut p)?;let a=word(&mut p)?;let lines=word(&mut p)?;let b=word(&mut p)?;if a|b!=0||lines==0||start+lines>h{return Err(bad())}(start,lines)},_=>return Err(bad())};
 let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|limit())?;out.extend_from_slice(prev);
 if flags==0 && p==[0]{return Ok(out)}
 for y in first..first+count{
  let mut x=(take(&mut p,1)?[0] as usize).checked_sub(1).ok_or_else(bad)?;if x>w{return Err(bad())}
  loop{let op=take(&mut p,1)?[0] as i8;
   if op==-1{break}
   if op==0{let skip=take(&mut p,1)?[0] as usize;if skip<2||skip-1>w-x{return Err(bad())}x+=skip-1;continue}
   let k=op.unsigned_abs() as usize;if k>w-x{return Err(bad())}
   let data=take(&mut p,if op<0{c}else{k*c})?;
   for i in 0..k{let a=if op<0{0}else{i*c};let d=(y*w+x+i)*c;if c==3{out[d..d+3].copy_from_slice(&data[a..a+3])}else{out[d..d+3].copy_from_slice(&data[a+1..a+4]);out[d+3]=data[a]}}
   x+=k;
  }
 }
 if p!=[0]{return Err(bad())}Ok(out)
}
pub fn sequence(shape:VideoShape,mut packets:&[u8])->Result<Vec<u8>>{
 let n=shape.bytes()?;let mut output:Vec<u8>=Vec::new();let mut frames=0;
 while !packets.is_empty(){frames+=1;if frames>512||output.len()+n>64*1024*1024{return Err(limit())}
  let size=u32::from_be_bytes(packets.get(..4).ok_or_else(bad)?.try_into().unwrap())as usize;
  if size<7{return Err(bad())}let packet=take(&mut packets,size)?;
  let prev=if output.is_empty(){None}else{Some(&output[output.len()-n..])};let frame=decode(shape,packet,prev)?;
  output.try_reserve_exact(n).map_err(|_|limit())?;output.extend_from_slice(&frame);
 }
 if frames==0{return Err(bad())}Ok(output)
}
#[cfg(test)]mod tests{use super::*;#[test]fn repeat_requires_reference(){let s=VideoShape{width:3,height:2,format:PixelId::Rgb24};let packet=[0,0,0,7,0,0,0];assert!(decode(s,&packet,None).is_err());assert_eq!(decode(s,&packet,Some(&[97;18])).unwrap(),[97;18]);}}

use fm_core::{Epoch, Frame, MemoryBudget, Packet, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder, PullOutcome, PushOutcome, SubmitStatus};
use fm_core::params::{FrameRate,MediaParams,ProfileId,CodecParams,CodedSize,VideoParams,CodingHints};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,DecodeFactory,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::stream::StreamOptions;
pub(crate) const PROFILE:&str="rgb-argb-temporal";
const ID:&str="native.qtrle.rgb-argb-temporal.decode";
pub(crate) fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn config(c:&OpenConfig)->Option<VideoShape>{config_direction(c,Direction::Decode)}
pub(crate) fn config_direction(c:&OpenConfig,d:Direction)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="qtrle"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
 (matches!(shape.format,PixelId::Rgb24|PixelId::Rgba8)&&shape.bytes().is_ok()).then_some(shape)
}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"QTRLE temporal lifecycle")}
struct Native(MemoryBudget);
struct Backend{shape:VideoShape,budget:MemoryBudget,prior:Option<SharedBytes>,pending:Option<Frame>,end:bool,next:Option<i64>,count:usize}
impl CodecBackend<Packet,Frame> for Backend{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.end{return Err(state())}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let t=p.pts().ok_or_else(bad)?;if t.base()!=clock()||p.dts()!=Some(t)||p.duration()!=Some(Timestamp::new(1,clock()))||self.next.is_some_and(|x|x!=t.ticks())||p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(bad())}
  if self.count>=512{return Err(limit())}let next=t.ticks().checked_add(1).ok_or_else(bad)?;
  let raw=if p.flags().key{decode(self.shape,p.payload().as_slice(),None)?}else{if self.prior.is_none(){return Err(bad())}decode(self.shape,p.payload().as_slice(),self.prior.as_ref().map(|b|b.as_slice()))?};
  let bytes=SharedBytes::copy_from_slice(&self.budget,&raw)?;
  let frame=crate::video::canonical_frame(self.shape,"qtrle",p.stream(),p.epoch(),p.pts(),p.duration(),bytes.clone())?;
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
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ID.into(),"qtrle".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())}
pub(crate) fn cfg(s:VideoShape,profile:&str,d:Direction)->Result<OpenConfig>{OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"qtrle",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(profile.into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)}
fn packet(b:&MemoryBudget,p:&[u8],epoch:u64,i:i64,key:bool)->Result<Packet>{let t=Some(Timestamp::new(i,clock()));Packet::new(StreamId(0),Epoch(epoch),SharedBytes::copy_from_slice(b,p)?,PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())}
pub fn catalog_fixture(s:VideoShape,mut packets:&[u8])->Result<Vec<u8>>{
 let n=s.bytes()?;let budget=MemoryBudget::new(96*1024*1024);let cat=crate::catalog(&budget)?;
 let config=cfg(s,PROFILE,Direction::Decode)?;let sel=cat.select(&config)?;if sel.capability().id()!=ID{return Err(state())}
 if cat.select(&cfg(s,"unknown-qtrle-temporal",Direction::Decode)?).is_ok(){return Err(state())}
 let Instance::Decode(mut dec)=sel.open()?.instance else{return Err(state())};
 let mut out=Vec::new();let mut i=0i64;let mut pending=None;let mut first=None;
 while !packets.is_empty(){
  if i>=512||out.len()+n>64*1024*1024{return Err(limit())}
  let size=u32::from_be_bytes(packets.get(..4).ok_or_else(bad)?.try_into().unwrap())as usize;if size<7{return Err(bad())}let p=take(&mut packets,size)?;
  // Complete refresh samples may be keyframes; the caller sets the key bit.
  // This fixture treats only the initial frame as a declared key.
  if i==0{first=Some(p)}
  let t=i-5;let pkt=packet(&budget,p,0,t,i==0)?;
  if let Some(old)=pending.take(){
   let PushOutcome::NeedOutput(pkt)=dec.push(pkt).map_err(|e|e.error)? else{return Err(state())};
   pull_frame(&mut dec,s,0,old,&mut out)?;
   if !matches!(dec.push(pkt).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state())}
  }else if !matches!(dec.push(pkt).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state())}
  pending=Some(t);i+=1;
 }
 let last=pending.ok_or_else(bad)?;dec.finish()?;pull_frame(&mut dec,s,0,last,&mut out)?;
 if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state())}
 // Reset after EOF discards the old reference. A repeat cannot bootstrap.
 dec.reset(Epoch(1))?;
 if dec.push(packet(&budget,&[0,0,0,7,0,0,0],1,0,false)?).is_ok(){return Err(state())}
 dec.reset(Epoch(2))?;
 if !matches!(dec.push(packet(&budget,first.ok_or_else(bad)?,2,99,true)?).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state())}
 let mut recovered=Vec::new();pull_frame(&mut dec,s,2,99,&mut recovered)?;if recovered!=out[..n]{return Err(state())}
 // Non-contiguous PTS must reject even for otherwise valid refresh.
 if dec.push(packet(&budget,first.ok_or_else(bad)?,2,101,true)?).is_ok(){return Err(state())}
 Ok(out)
}
fn pull_frame(dec:&mut impl Decoder,s:VideoShape,epoch:u64,t:i64,out:&mut Vec<u8>)->Result<()>{
 let PullOutcome::Item(f)=dec.pull()?else{return Err(state())};if f.stream()!=StreamId(0)||f.epoch()!=Epoch(epoch)||f.pts()!=Some(Timestamp::new(t,clock()))||f.duration()!=Some(Timestamp::new(1,clock())){return Err(state())}
 let Frame::Video(v)=f else{return Err(state())};out.extend(crate::video::copy_tight(&v,s)?);Ok(())
}
