//! Low-delay VP9 Profile 0 and Profile 2 (10/12-bit). One shown frame per packet, fixed geometry,
//! one backend and eight reference slots for the lifetime of an epoch.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams};
use fm_core::provider::{CatalogBuilder,Direction,DecodeFactory,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use rusty_vp9::{Vp9Decoder,Error};

#[path = "vp9_sequence_encode12.rs"] mod encoder;
pub use encoder::fixture_encode;
pub const MAX_FRAMES:usize=32;
const MAX_PACKET:usize=512*1024;
const ID:&str="rusty_vp9.vp9.sequence.decode";
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{matches!(s.format,PixelId::Yuv420p8|PixelId::Yuv420p10Le|PixelId::Yuv420p12Le|PixelId::Yuv422p8|PixelId::Yuv444p8|PixelId::Yuv444p12Le|PixelId::Yuv422p10Le)&&(16..=320).contains(&s.width)&&(16..=240).contains(&s.height)&&s.width%2==0&&s.height%2==0}
fn shape_for(c:&OpenConfig)->Option<VideoShape>{
    let s=c.stream();
    if c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||
       s.codec_name()!="vp9"||s.time_base()!=Some(clock())||s.extradata().is_some()||s.codec_tag().is_some()||
       !s.metadata().is_empty()||!s.side_data().is_empty(){return None}
    let p=s.params()?;if p.coding!=Default::default(){return None}
    let MediaParams::Video(v)=&p.media else{return None};
    if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
    let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
    profile(shape).then_some(shape)
}
struct Bits<'a>(&'a [u8],usize);
impl Bits<'_>{
 fn take(&mut self,n:usize)->Result<u32>{
  let mut v=0; for _ in 0..n{let b=self.0.get(self.1/8).ok_or_else(||bad("VP9 truncated header"))?;
  v=v*2+u32::from((b>>(7-self.1%8))&1);self.1+=1;}Ok(v)
 }
 fn geometry(&mut self,s:VideoShape)->Result<()>{if (self.take(16)?+1,self.take(16)?+1)!=(s.width,s.height){return Err(unsupported("VP9 changed geometry"))}Ok(())}
}
/// Parse the dependency's allocation-driving frame-size and display syntax
/// before push. A mask bit denotes a previously validated, same-sized frame.
fn header(data:&[u8],s:VideoShape,refs:u8)->Result<(bool,u8)>{
 if data.len()>MAX_PACKET{return Err(limit("VP9 packet cap"))}
 let mut b=Bits(data,0); if b.take(2)?!=2{return Err(bad("VP9 frame marker"))}
 if let Some(&m)=data.last(){if m&0xe0==0xc0{let n=2+usize::from((m&7)+1)*usize::from(((m>>3)&3)+1);
 if data.len()>=n && data[data.len()-n]==m{return Err(unsupported("VP9 superframe index"))}}}
 if b.take(2)?!=crate::vp9_decode10::prefix_bits(s)||(crate::vp9_decode10::extra_profile_bit(s)&&b.take(1)?!=0)||b.take(1)?!=0{return Err(unsupported("VP9 profile or show-existing"))}
 let key=b.take(1)?==0; if b.take(1)?!=1{return Err(unsupported("VP9 hidden frame"))}
 let resilient=b.take(1)?!=0;
 let refresh=if key{
  if b.take(24)?!=0x498342{return Err(bad("VP9 sync code"))}
  if crate::vp9_decode10::bit_depth(s)>8&&b.take(1)?!=u32::from(crate::vp9_decode10::bit_depth(s)==12){return Err(unsupported("VP9 bit depth differs from negotiated profile"))}
  if b.take(3)?!=1||b.take(1)?!=0{return Err(unsupported("VP9 requires BT.601 limited range"))}
  if crate::vp9_decode10::explicit_chroma(s){
      if (b.take(1)?,b.take(1)?)!=crate::vp9_decode10::subsampling(s)||b.take(1)?!=0{return Err(unsupported("VP9 chroma syntax differs from negotiated profile"))}
  }
  b.geometry(s)?;255
 }else{
  if refs==0{return Err(bad("VP9 epoch requires initial keyframe"))}
  if !resilient{b.take(2)?;}
  let mask=b.take(8)? as u8;
  for _ in 0..3{let i=b.take(3)?;if refs&(1<<i)==0{return Err(bad("VP9 missing reference slot"))}b.take(1)?;}
  let mut inherited=false;for _ in 0..3{if b.take(1)?!=0{inherited=true;break}}
  if !inherited{b.geometry(s)?}mask
 };
 if b.take(1)?!=0{b.geometry(s)?}
 Ok((key,refs|refresh))
}
fn payload(d:&mut Vp9Decoder,s:VideoShape,data:&[u8],pts:i64)->Result<Vec<u8>>{
 d.push(data,Some(pts)).map_err(|_|bad("VP9 packet rejected"))?;
 let f=d.next_frame().map_err(|_|bad("VP9 coded frame rejected"))?;
 if (f.width,f.height,f.bit_depth,f.subsampling_x,f.subsampling_y,f.pts)!=(s.width,s.height,crate::vp9_decode10::bit_depth(s),crate::vp9_decode10::subsampling(s).0,crate::vp9_decode10::subsampling(s).1,Some(pts))
 ||f.planes.len()!=3||f.strides.len()!=3{return Err(bad("VP9 frame layout/timing mismatch"))}
 let mut out=Vec::new();out.try_reserve_exact(s.bytes()?).map_err(|_|limit("VP9 output allocation"))?;
 for i in 0..3{let p=s.format.plane_shape(i,s.width as usize,s.height as usize)?;
 if f.strides[i]!=p.row_bytes||f.planes[i].len()!=p.tight_bytes{return Err(bad("VP9 plane extent"))}out.extend_from_slice(&f.planes[i]);}
 if !matches!(d.next_frame(),Err(Error::Again)){return Err(bad("VP9 extra output"))} Ok(out)
}
struct Native(MemoryBudget);
struct Session{shape:VideoShape,budget:MemoryBudget,dec:Vp9Decoder,pending:Option<Frame>,origin:Option<(StreamId,Epoch,i64)>,sent:usize,refs:u8,ended:bool,failed:bool}
impl Session{
 fn new(shape:VideoShape,budget:MemoryBudget)->Self{Self{shape,budget,dec:Vp9Decoder::new(),pending:None,origin:None,sent:0,refs:0,ended:false,failed:false}}
}
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(Session::new(shape_for(c).ok_or_else(||unsupported("VP9 sequence configuration"))?,self.0.clone())))}
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.failed||self.ended{return Err(state("VP9 sequence sealed or failed"))}
  if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
  if self.sent>=MAX_FRAMES{return Err(limit("VP9 sequence frame cap"))}
  if p.flags().discard||p.flags().corrupt||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(unsupported("VP9 unexpected flags/annotations"))}
  let pts=p.pts().ok_or_else(||unsupported("VP9 requires PTS"))?;
  if p.dts()!=Some(pts)||pts.base()!=clock()||p.duration()!=Some(Timestamp::new(1,clock())){return Err(unsupported("VP9 requires contiguous 25 fps PTS/DTS"))}
  let id=self.origin.unwrap_or((p.stream(),p.epoch(),pts.ticks()));
  if (id.0,id.1)!=(p.stream(),p.epoch())||id.2.checked_add(self.sent as i64)!=Some(pts.ticks()){return Err(unsupported("VP9 discontinuity requires reset"))}
  pts.ticks().checked_add(1).ok_or_else(||limit("VP9 endpoint overflow"))?;
  let bytes=p.payload().as_slice();let(key,refs)=header(bytes,self.shape,self.refs)?;
  if key!=p.flags().key{return Err(bad("VP9 key flag disagrees with bitstream"))}
  // Actual output charged to shared budget. Backend scratch is bounded by
  // coded size, packet cap and fixed number of reference slots, not charged.
  if self.shape.bytes()?>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit("VP9 output budget"))}
  self.failed=true;
  let out=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||payload(&mut self.dec,self.shape,bytes,pts.ticks()))).map_err(|_|bad("VP9 backend failed"))??;
  self.pending=Some(canonical_frame(self.shape,"vp9",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&out)?)?);
  self.origin=Some(id);self.sent+=1;self.refs=refs;self.failed=false;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{if self.failed{return Err(state("VP9 failed; reset required"))}Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{if self.ended||self.failed{return Err(state("VP9 sealed or failed"))}
 self.failed=true;self.dec.flush();if !matches!(self.dec.next_frame(),Err(Error::Eof)){return Err(bad("VP9 unexpected tail"))}self.ended=true;self.failed=false;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.shape,self.budget.clone());Ok(())}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ID.into(),"vp9".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.4.0".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;encoder::register(b,budget)}
fn fixture_config(s:VideoShape,rate:Option<FrameRate>)->Result<OpenConfig>{
    use fm_core::params::{CodecParams,CodedSize,VideoParams};
    use fm_core::provider::BackendPolicy;
    use fm_core::stream::StreamOptions;
    OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"vp9",StreamOptions{
        time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{
            coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:rate}),coding:Default::default()}),..Default::default()})?,
            Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
/// Complete packet boundaries: repeat BE32 length followed by exactly one VP9 frame.
pub fn fixture_decode(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
 fixture_decode_format(w,h,count,input,PixelId::Yuv420p8)
}
pub fn fixture_decode_high(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
 fixture_decode_format(w,h,count,input,PixelId::Yuv420p10Le)
}
pub fn fixture_decode_12(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
 fixture_decode_format(w,h,count,input,PixelId::Yuv420p12Le)
}
pub fn fixture_decode_chroma(w:u32,h:u32,count:usize,input:&[u8],format:PixelId)->Result<Vec<u8>>{
 fixture_decode_format(w,h,count,input,format)
}
fn fixture_decode_format(w:u32,h:u32,count:usize,mut input:&[u8],format:PixelId)->Result<Vec<u8>>{
 use fm_core::codec::{Decoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format};if !profile(s)||!(1..=MAX_FRAMES).contains(&count){return Err(unsupported("VP9 fixture shape/count"))}
 let budget=MemoryBudget::new(16*1024*1024);let cat=crate::catalog(&budget)?;let c=fixture_config(s,FrameRate::new(25,1).ok())?;
 let selected=cat.select(&c)?;if selected.capability().id()!=ID{return Err(state("wrong VP9 sequence provider"))}
 let Instance::Decode(mut dec)=selected.open()?.instance else{return Err(state("VP9 decoder missing"))};
 let mut out=Vec::new();out.try_reserve_exact(s.bytes()?*count).map_err(|_|limit("VP9 fixture allocation"))?;
 for i in 0..count{let sz=u32::from_be_bytes(input.get(..4).ok_or_else(||bad("VP9 missing packet length"))?.try_into().unwrap()) as usize;
 if sz>MAX_PACKET{return Err(limit("VP9 fixture packet cap"))}
 let data=input.get(4..4+sz).ok_or_else(||bad("VP9 truncated packet"))?;input=&input[4+sz..];
 let pts=Timestamp::new(i as i64,clock());let dur=Timestamp::new(1,clock());
 let key=data.first().is_some_and(|b|b & (if crate::vp9_decode10::extra_profile_bit(s){2}else{4})==0);
 let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(dur),position:None,flags:PacketFlags{key,..Default::default()}},Default::default())?;
 if !matches!(dec.push(p).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state("VP9 unexpectedly blocked"))}
 let PullOutcome::Item(Frame::Video(v))=dec.pull()? else{return Err(bad("VP9 missing shown frame"))};
 let f=Frame::Video(v);if f.pts()!=Some(pts)||f.duration()!=Some(dur)||f.stream()!=StreamId(0)||f.epoch()!=Epoch(0){return Err(bad("VP9 output identity/timing"))}
 if let Frame::Video(v)=f{out.extend_from_slice(&copy_tight(&v,s)?);}
 if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(bad("VP9 unexpected output count"))}
 }
 if !input.is_empty(){return Err(bad("VP9 trailing packet"))}dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(bad("VP9 unexpected flush output"))}Ok(out)
}
#[cfg(test)]
mod tests{
 use super::*;
 // Generated from a uniform gray 64x64 YUV420p8 input by the checker’s
 // independent libvpx-vp9 generator (BT.601 limited). No media asset.
 const K:&[u8]=&[130,73,131,66,32,3,240,3,246,0,56,36,28,24,74,0,0,48,96,0,0,19,184,24,0,0,0];
 const P:&[u8]=&[134,0,64,146,156,0,80,0,0,3,32,0,0,84,112];
 fn shape()->VideoShape{VideoShape{width:64,height:64,format:PixelId::Yuv420p8}}
 fn packet(b:&MemoryBudget,d:&[u8],i:i64,epoch:u64)->Packet{
 let t=Timestamp::new(i,clock());Packet::new(StreamId(3),Epoch(epoch),SharedBytes::copy_from_slice(b,d).unwrap(),PacketHeader{pts:Some(t),dts:Some(t),duration:Some(Timestamp::new(1,clock())),position:None,flags:PacketFlags{key:d[0]&4==0,..Default::default()}},Default::default()).unwrap()}
 fn start()->(Session,MemoryBudget){let b=MemoryBudget::new(1024*1024);(Session::new(shape(),b.clone()),b)}
 #[test]fn transport_rejects_non_display_and_size_change(){
 let s=shape();assert!(header(P,s,0).is_err());assert!(header(&K[..7],s,0).is_err());
 let mut d=K.to_vec();d[0]|=8;assert!(header(&d,s,0).is_err());d[0]=K[0]&!2;assert!(header(&d,s,0).is_err());
 d=K.to_vec();d.extend_from_slice(&[0xc0,K.len() as u8,0xc0]);assert!(header(&d,s,0).is_err());
 assert!(header(K,VideoShape{width:48,..s},0).is_err());
 assert_eq!(header(K,s,0).unwrap(),(true,255));assert_eq!(header(P,s,255).unwrap(),(false,255));
 }
 #[test]fn references_backpressure_and_reset(){
 let(mut s,b)=start();let k=packet(&b,K,-2,7);let p=packet(&b,P,-1,7);
 assert!(s.submit(&p).is_err());assert!(matches!(s.submit(&k).unwrap(),SubmitStatus::Accepted));
 assert!(matches!(s.submit(&p).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(first)=s.receive().unwrap()else{panic!()};assert_eq!(first.pts(),k.pts());
 assert!(s.submit(&packet(&b,P,2,7)).is_err());assert!(matches!(s.submit(&p).unwrap(),SubmitStatus::Accepted));
 s.finish().unwrap();let PullOutcome::Item(f)=s.receive().unwrap()else{panic!()};assert_eq!(f.pts(),p.pts());
 assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));s.discard(Epoch(8)).unwrap();
 assert!(s.submit(&packet(&b,P,0,8)).is_err());assert!(s.submit(&packet(&b,K,0,8)).is_ok());
 }
 #[test]fn syntax_error_after_submit_poisons_until_reset(){
 let(mut s,b)=start();let truncated=&K[..11];assert!(header(truncated,shape(),0).is_ok());
 assert!(s.submit(&packet(&b,truncated,0,0)).is_err());assert!(s.failed);
 assert!(s.submit(&packet(&b,K,0,0)).is_err());s.discard(Epoch(1)).unwrap();assert!(s.submit(&packet(&b,K,0,1)).is_ok());
 }
 #[test]fn finite_epoch_and_input_quota(){let(mut s,b)=start();
 for i in 0..MAX_FRAMES {s.submit(&packet(&b,if i==0{K}else{P},i as i64,0)).unwrap();s.receive().unwrap();}
 assert!(s.submit(&packet(&b,P,MAX_FRAMES as i64,0)).is_err());
 let mut t=Session::new(shape(),MemoryBudget::new(64));assert!(t.submit(&packet(&b,K,0,0)).is_err());assert!(!t.failed);
 }
}
