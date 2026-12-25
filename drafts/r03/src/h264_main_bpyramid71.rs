//! Native AVC Main/High CABAC batch encoder; two or three closed 7-frame GOPs with reference B pyramid and non-reference leaves.
//! Buffered bounded display sequence, output only at finish, signed 25fps PTS and decode DTS.
//! Main 4x4 transform, High adaptive 8x8 transform; fixed base QP18 (backend content-adaptive I/B offsets), no rate control.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use rusty_h264::{Encoder,EncoderConfig,Profile,YuvFrame};
use std::collections::VecDeque;
pub const MAX_FRAMES:usize=21;
const MAX_PACKET:usize=512*1024;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
enum Flavor { Main, High }
impl Flavor {
    fn provider(self)->&'static str { match self {Self::Main=>"rusty_h264.h264.main-cabac-bpyramid-gop7.encode",Self::High=>"rusty_h264.h264.high-cabac-bpyramid-gop7.encode"} }
    fn profile(self)->&'static str { match self {Self::Main=>"main-cabac-bpyramid-gop7",Self::High=>"high-cabac-bpyramid-gop7"} }
    fn profile_id(self)->u8 {match self{Self::Main=>77,Self::High=>100}}
    fn from_high(high:bool)->Self{if high{Self::High}else{Self::Main}}
}
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&(16..=128).contains(&s.width)&&(16..=128).contains(&s.height)&&s.width%16==0&&s.height%16==0}
fn local_rank(i:usize)->usize{if i==0{0}else{((i-1)/3)*3+[3,1,2][(i-1)%3]}}
fn rank(i:usize)->usize{i/7*7+local_rank(i%7)}
fn shape_for(c:&OpenConfig,flavor:Flavor)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="h264"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding!=(CodingHints{profile:Some(ProfileId::Named(flavor.profile().into())),..Default::default()}){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};profile(shape).then_some(shape)
}

fn config(s:VideoShape,flavor:Flavor)->EncoderConfig{
 let mut c=EncoderConfig::baseline(s.width as usize,s.height as usize);c.profile=if flavor==Flavor::High{Profile::High}else{Profile::Main};c.cabac=true;c.transform_8x8=flavor==Flavor::High;c.qp=18;c.i_qp_offset=0;c.bframe_qp_offset=0;c.bitrate=0;c.framerate=25.0;c.gop_size=7;c.min_keyint=7;c.scenecut=0;c.aq_strength=0.;c.bframes=2;c.bframes_adaptive=false;c.b_pyramid=true;c.num_ref_frames=3;c
}
struct Bits<'a>{bytes:&'a [u8],offset:usize,bits:u8,byte:u8,zeros:u8}
impl<'a> Bits<'a>{
    fn new(bytes:&'a[u8])->Self{Self{bytes,offset:0,bits:0,byte:0,zeros:0}}
    fn bit(&mut self)->Result<u32>{
        if self.bits==0{
            // EBSP → RBSP: an emulation-prevention byte after two zero
            // bytes is consumed only if followed by a legal escaped byte.
            let mut v=*self.bytes.get(self.offset).ok_or_else(||bad("truncated H.264 NAL syntax"))?;
            self.offset+=1;
            if self.zeros==2&&v==3{
                v=*self.bytes.get(self.offset).ok_or_else(||bad("truncated H.264 emulation prevention"))?;
                if v>3{return Err(bad("invalid H.264 emulation prevention"))}
                self.offset+=1;self.zeros=0;
            }
            self.zeros=if v==0{self.zeros.saturating_add(1).min(2)}else{0};
            self.byte=v;self.bits=8;
        }
        self.bits-=1;Ok(u32::from((self.byte>>self.bits)&1))
    }
    fn read(&mut self,n:u8)->Result<u32>{
        let mut v=0;for _ in 0..n{v=(v<<1)|self.bit()?;}Ok(v)
    }
    fn ue(&mut self)->Result<u32>{
        let mut z=0;while self.bit()?==0{z+=1;if z>16{return Err(bad("H.264 slice prefix exceeds bound"))}}
        Ok((1u32<<z)-1+self.read(z)?)
    }
}

fn validate(au:&[u8],i:usize,flavor:Flavor)->Result<()> {
 if au.len()>MAX_PACKET||au.is_empty(){return Err(cap("AVC B AU extent"))}
 let i=i%7;let key=i==0;let bframe=i!=0&&(i-1)%3!=0;let reference_b=bframe&&(i-1)%3==1;let mut pos=0;let(mut sps,mut pps,mut vcl)=(false,false,false);
 while pos<au.len(){
  let h=pos+if au[pos..].starts_with(&[0,0,0,1]){4}else if au[pos..].starts_with(&[0,0,1]){3}else{return Err(bad("AVC B AU alignment"))};
  let tag=*au.get(h).ok_or_else(||bad("AVC B NAL header"))?;let mut end=au[h+1..].windows(3).position(|w|w==[0,0,1]).map_or(au.len(),|j|h+1+j);
  if end!=au.len(){while end>h+1&&au[end-1]==0{end-=1}}
  let body=&au[h+1..end];if body.is_empty()||tag&128!=0||vcl{return Err(bad("AVC B NAL order"))}
  let mut b=Bits::new(body);
  match tag&31{
   7 if key&&!sps&&!pps&&body[0]==flavor.profile_id()=>sps=true,
   8 if key&&sps&&!pps=>{if b.ue()?!=0||b.ue()?!=0||b.read(1)?!=1{return Err(bad("AVC B CABAC PPS"))}pps=true;},
   t@(1|5) if (t==5)==key&&(tag&96!=0)==(!bframe||reference_b)=>{if b.ue()?!=0||b.ue()?%5!=if key{2}else if bframe{1}else{0}||b.ue()?!=0{return Err(bad("AVC B slice schedule"))}
    if b.read(4)?!=(if key{0}else{1+2*((i-1)/3)+(i-1)%3})as u32||key&&b.ue()?!=0||b.read(8)?!=2*local_rank(i) as u32{return Err(bad("AVC B frame_num/POC schedule"))}vcl=true;},
   _=>return Err(bad("AVC B unexpected NAL type"))
  }pos=end;
 }
 if !vcl||sps!=key||pps!=key{return Err(bad("AVC B incomplete AU"))}Ok(())
}
struct Session{shape:VideoShape,flavor:Flavor,budget:MemoryBudget,frames:Vec<SharedBytes>,pending:VecDeque<Packet>,origin:Option<(StreamId,Epoch,i64)>,ended:bool,failed:bool}
impl Session{fn new(shape:VideoShape,budget:MemoryBudget,flavor:Flavor)->Result<Self>{if !profile(shape){return Err(no("AVC B geometry"))}Ok(Self{shape,flavor,budget,frames:vec![],pending:Default::default(),origin:None,ended:false,failed:false})}}
impl CodecBackend<Frame,Packet> for Session{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.failed||self.ended{return Err(state("AVC B sealed/failed"))}if self.frames.len()==MAX_FRAMES{return Err(cap("AVC B frame cap"))}
  let Frame::Video(v)=f else{return Err(no("AVC B CPU video"))};if v.presentation().is_some()||v.desc().color!=crate::h264_encode09::color()||!f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){return Err(no("AVC B metadata"))}
  let t=f.pts().ok_or_else(||no("AVC B PTS"))?;if t.base()!=clock()||f.duration()!=Some(Timestamp::new(1,clock())){return Err(no("AVC B exact 25fps"))}
  let id=self.origin.unwrap_or((f.stream(),f.epoch(),t.ticks()));if (id.0,id.1)!=(f.stream(),f.epoch())||id.2.checked_add(self.frames.len() as i64)!=Some(t.ticks())||id.2.checked_sub(1).is_none()||t.ticks().checked_add(1).is_none(){return Err(no("AVC B timeline"))}
  if 2*self.shape.bytes()? > self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("AVC B input quota"))}
  let raw=copy_tight(v,self.shape)?;self.frames.push(SharedBytes::copy_from_slice(&self.budget,&raw)?);self.origin=Some(id);Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{if self.failed{return Err(state("AVC B failed"))}Ok(match self.pending.pop_front(){Some(p)=>PullOutcome::Item(p),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{
  if self.failed||self.ended{return Err(state("AVC B sealed/failed"))}let n=self.frames.len();if n<14||n%7!=0{return Err(no("AVC B two or three complete B-pyramid closed GOPs required"))}
  let config=config(self.shape,self.flavor);let need=config.memory_estimate().total.checked_mul(3).and_then(|v|v.checked_add(n*(self.shape.bytes().ok()?+MAX_PACKET))).ok_or_else(||cap("AVC B memory estimate"))?;
  if need>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("AVC B finish quota"))}
  let(w,h)=(self.shape.width as usize,self.shape.height as usize);let z=w*h;
  let frames:Vec<_>=self.frames.iter().map(|b|{let v=b.as_slice();YuvFrame{width:w,height:h,y:v[..z].to_vec(),u:v[z..z+z/4].to_vec(),v:v[z+z/4..].to_vec()}}).collect();
  self.failed=true;let aus=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||Encoder::new(config).and_then(|e|e.encode_all(&frames)))).map_err(|_|bad("AVC B backend panic"))?.map_err(|_|bad("AVC B backend encode"))?;
  if aus.len()!=n{return Err(bad("AVC B output count"))}let id=self.origin.ok_or_else(||bad("AVC B missing origin"))?;
  let mut pending=VecDeque::new();for(i,au)in aus.into_iter().enumerate(){validate(&au,i,self.flavor)?;let t=id.2.checked_add(rank(i)as i64).ok_or_else(||cap("AVC B PTS"))?;let d=id.2.checked_sub(1).and_then(|v|v.checked_add(i as i64)).ok_or_else(||cap("AVC B DTS"))?;
   pending.push_back(Packet::new(id.0,id.1,SharedBytes::copy_from_slice(&self.budget,&au)?,PacketHeader{pts:Some(Timestamp::new(t,clock())),dts:Some(Timestamp::new(d,clock())),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key:i%7==0,..Default::default()},..Default::default()},Default::default())?);
  }self.frames.clear();self.pending=pending;self.ended=true;self.failed=false;Ok(())
 }
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Session::new(self.shape,self.budget.clone(),self.flavor)?;Ok(())}
}
struct Native(MemoryBudget,Flavor);
impl EncodeFactory for Native{fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c,self.1).is_some(){Support::Supported}else{Support::Unsupported})}fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(Session::new(shape_for(c,self.1).ok_or_else(||no("AVC B configuration"))?,self.0.clone(),self.1)?))}}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for flavor in [Flavor::Main,Flavor::High]{b.register(Capability::new(flavor.provider().into(),"h264".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.17.4".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone(),flavor))))?;}Ok(())}
fn cfg(s:VideoShape,flavor:Flavor)->Result<OpenConfig>{use fm_core::params::{CodecParams,CodedSize,VideoParams};use fm_core::provider::BackendPolicy;use fm_core::stream::StreamOptions;OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"h264",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(flavor.profile().into())),..Default::default()}}),..Default::default()})?,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)}
/// Output records: i64 PTS, i64 DTS, key byte, u32 length, AU (BE).
pub fn fixture(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture_flavor(w,h,count,input,false)}
pub fn fixture_flavor(w:u32,h:u32,count:usize,input:&[u8],high:bool)->Result<Vec<u8>>{
 let flavor=Flavor::from_high(high);
 use fm_core::codec::{Encoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};if !profile(s)||!(14..=MAX_FRAMES).contains(&count)||count%7!=0||s.bytes()?.checked_mul(count)!=Some(input.len()){return Err(no("AVC B fixture profile/extent"))}
 let budget=MemoryBudget::new(16*1024*1024);let cat=crate::catalog(&budget)?;let c=cfg(s,flavor)?;let sel=cat.select(&c)?;if sel.capability().id()!=flavor.provider(){return Err(state("wrong AVC B provider"))}let Instance::Encode(mut e)=sel.open()?.instance else{return Err(state("missing AVC B provider"))};let mut out=Vec::new();let mut emitted=0;
 let mut append=|p:Packet|->Result<()>{let t=rank(emitted) as i64-7;let d=emitted as i64-8;if p.pts()!=Some(Timestamp::new(t,clock()))||p.dts()!=Some(Timestamp::new(d,clock()))||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().key!=(emitted%7==0)||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0){return Err(state("AVC B output timeline"))}out.extend_from_slice(&t.to_be_bytes());out.extend_from_slice(&d.to_be_bytes());out.push(u8::from(p.flags().key));out.extend_from_slice(&(p.payload().len() as u32).to_be_bytes());out.extend_from_slice(p.payload().as_slice());emitted+=1;Ok(())};
 for (i,pixels) in input.chunks_exact(s.bytes()?).enumerate(){let f=canonical_frame(s,"h264",StreamId(0),Epoch(0),Some(Timestamp::new(i as i64-7,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&budget,pixels)?)?;if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("AVC B blocked"))}loop{match e.pull()?{PullOutcome::Item(p)=>append(p)?,PullOutcome::NeedInput=>break,PullOutcome::Eof=>return Err(state("AVC B premature EOF"))}}}
 e.finish()?;loop{match e.pull()?{PullOutcome::Item(p)=>append(p)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("AVC B unexpected input after finish"))}}if emitted!=count{return Err(state("AVC B final count"))}Ok(out)
}

/// Qualification-only native backend reconstruction of this encoder's own packet records.
/// Not an independently advertised general decode provider.
pub fn fixture_reconstruct(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture_reconstruct_flavor(w,h,count,input,false)}
pub fn fixture_reconstruct_flavor(w:u32,h:u32,count:usize,mut input:&[u8],high:bool)->Result<Vec<u8>>{
 let flavor=Flavor::from_high(high);
 let shape=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};if !profile(shape)||!(14..=MAX_FRAMES).contains(&count)||count%7!=0{return Err(no("AVC B reconstruction fixture scope"))}
 let mut d=rusty_h264::Decoder::new();let extent=shape.bytes()?;let mut output=vec![0;extent*count];
 for i in 0..count{let hdr=input.get(..21).ok_or_else(||bad("AVC B record header"))?;let t=i64::from_be_bytes(hdr[..8].try_into().unwrap());let dt=i64::from_be_bytes(hdr[8..16].try_into().unwrap());let n=u32::from_be_bytes(hdr[17..21].try_into().unwrap())as usize;
  if (t,dt,hdr[16])!=(rank(i) as i64-7,i as i64-8,u8::from(i%7==0))||n>MAX_PACKET{return Err(bad("AVC B fixture record timeline/extent"))}
  let au=input.get(21..21+n).ok_or_else(||bad("AVC B record AU extent"))?;input=&input[21+n..];validate(au,i,flavor)?;
  let frame=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||d.decode(au))).map_err(|_|bad("AVC B reconstruction panic"))?.map_err(|_|bad("AVC B reconstruction failed"))?.ok_or_else(||bad("AVC B incomplete reconstruction"))?;
  let z=w as usize*h as usize;if (frame.width,frame.height,frame.y.len(),frame.u.len(),frame.v.len(),d.last_poc())!=(w as usize,h as usize,z,z/4,z/4,2*local_rank(i%7)as i32){return Err(bad("AVC B reconstruction POC/extent"))}
  let off=rank(i)*extent;output[off..off+z].copy_from_slice(&frame.y);output[off+z..off+z+z/4].copy_from_slice(&frame.u);output[off+z+z/4..off+extent].copy_from_slice(&frame.v);d.recycle_frame(frame);
 }
 if !input.is_empty(){return Err(bad("AVC B trailing reconstruction record"))}Ok(output)
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn high_flavor_registry_and_reset(){
  let s=VideoShape{width:16,height:16,format:PixelId::Yuv420p8};
  let b=MemoryBudget::new(16*1024*1024);let c=cfg(s,Flavor::High).unwrap();
  assert!(shape_for(&c,Flavor::Main).is_none());
  assert!(shape_for(&c,Flavor::High).is_some());
  assert_eq!(crate::catalog(&b).unwrap().select(&c).unwrap().capability().id(),Flavor::High.provider());
  let mut e=Session::new(s,b,Flavor::High).unwrap();
  e.discard(Epoch(1)).unwrap();assert_eq!(e.flavor,Flavor::High);
  assert!(config(s,e.flavor).transform_8x8);
 }
 #[test]fn pressure_reset_and_partial_finish(){let s=VideoShape{width:16,height:16,format:PixelId::Yuv420p8};let b=MemoryBudget::new(16*1024*1024);let mut e=Session::new(s,b.clone(),Flavor::Main).unwrap();let f=|i,ep|canonical_frame(s,"h264",StreamId(1),Epoch(ep),Some(Timestamp::new(i,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&[128;384]).unwrap()).unwrap();assert!(matches!(e.submit(&f(-3,4)).unwrap(),SubmitStatus::Accepted));assert!(e.finish().is_err());assert!(matches!(e.receive().unwrap(),PullOutcome::NeedInput));assert!(e.submit(&f(-1,4)).is_err());for i in -2..=10{e.submit(&f(i,4)).unwrap();}e.finish().unwrap();for i in [-3,0,-2,-1,3,1,2,4,7,5,6,10,8,9]{let PullOutcome::Item(p)=e.receive().unwrap()else{panic!("AU")};assert_eq!(p.pts().unwrap().ticks(),i);}assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));e.discard(Epoch(5)).unwrap();assert!(matches!(e.submit(&f(0,5)).unwrap(),SubmitStatus::Accepted));}
}
