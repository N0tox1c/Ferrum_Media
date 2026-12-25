//! Native persistent ZMBV v0.1 BGRX wire 16×16 motion blocks. Independent
//! key refresh resets zlib history and reference; inter packets continue a
//! bounded 32KiB DEFLATE window and apply signed vectors + XOR residuals.
//! Encoder chooses deterministic candidate vectors within +/-4 pixels,
//! emits valid sync-flushed continuations (no cross-packet dictionary use).
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
const PROFILE:&str="bgrx-temporal";
const ENC:&str="native.zmbv.bgrx-temporal.encode";
const DEC:&str="native.zmbv.bgrx-temporal.decode";
const GOP:usize=8;
const MAX_FRAMES:usize=32;
const MAX_PACKET:usize=280_000;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn supported(s:VideoShape)->bool{s.format==PixelId::Bgr24&&(16..=256).contains(&s.width)&&(16..=256).contains(&s.height)&&s.width%16==0&&s.height%16==0}
fn config(c:&OpenConfig,d:Direction)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="zmbv"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};supported(shape).then_some(shape)
}
fn wire_pixels(s:VideoShape)->usize{s.width as usize*s.height as usize*4}
fn pixel(b:&[u8],w:usize,h:usize,x:i32,y:i32)->[u8;4]{
 if x<0||y<0||x>=w as i32||y>=h as i32{return [0;4]}
 let p=(y as usize*w+x as usize)*4;b[p..p+4].try_into().unwrap()
}
fn update_history(old:&[u8],body:&[u8],window:usize)->Vec<u8>{
 if body.len()>=window{return body[body.len()-window..].to_vec()}
 let n=old.len().min(window-body.len());let mut out=Vec::with_capacity(n+body.len());out.extend_from_slice(&old[old.len()-n..]);out.extend_from_slice(body);out
}
#[derive(Default)]struct DState{prior:Vec<u8>,history:Vec<u8>,window:usize}
impl DState{
 fn picture(&self,s:VideoShape,b:&[u8])->Result<(Vec<u8>,Vec<u8>,usize)>{
  if b.is_empty()||b.len()>MAX_PACKET{return Err(bad("ZMBV temporal packet extent"))}
  let bytes=wire_pixels(s);let (w,h)=(s.width as usize,s.height as usize);
  if b[0]==1{
   if b.get(..7)!=Some(&[1,0,1,1,8,16,16])||b.len()<9{return Err(no("ZMBV key header unsupported"))}
   let cmf=b[7];let flg=b[8];if cmf&15!=8||cmf>>4>7||u16::from_be_bytes([cmf,flg])%31!=0||flg&0x20!=0{return Err(bad("ZMBV key zlib header"))}
   let window=1usize<<(8+(cmf>>4));let out=crate::zlib::inflate_sync(&b[7..],bytes)?;let history=update_history(&[],&out,window);return Ok((out,history,window))
  }
  if b[0]!=0||self.prior.len()!=bytes||self.window==0{return Err(no("ZMBV inter requires prior key reference; no other flags"))}
  let blocks=w*h/256;let vec_len=(blocks*2).div_ceil(4)*4;
  let z=crate::zlib::inflate_sync_segment(&b[1..],vec_len+bytes,self.window,&self.history)?;
  let vecs=z.get(..vec_len).ok_or_else(||bad("ZMBV vector table truncated"))?;
  if vecs[blocks*2..].iter().any(|&v|v!=0){return Err(bad("ZMBV vector table padding"))}
  let(mut p,mut out)=(vec_len,vec![0;bytes]);
  for k in 0..blocks{
   let a=vecs[k*2];let c=vecs[k*2+1];if c&1!=0{return Err(no("ZMBV reserved vertical vector bit"))}
   let dx=i32::from((a as i8)>>1);let dy=i32::from((c as i8)>>1);let delta=a&1!=0;
   let(x0,y0)=((k%(w/16)*16)as i32,(k/(w/16)*16)as i32);
   for y in 0..16{for x in 0..16{let mut v=pixel(&self.prior,w,h,x0+x+dx,y0+y+dy);
    if delta{let q=z.get(p..p+4).ok_or_else(||bad("ZMBV XOR residual extent"))?;for i in 0..4{v[i]^=q[i]}p+=4}
    let at=((y0+y)as usize*w+(x0+x)as usize)*4;out[at..at+4].copy_from_slice(&v);
   }}
  }
  if p!=z.len(){return Err(bad("ZMBV trailing XOR residual bytes"))}
  let hist=update_history(&self.history,&z,self.window);Ok((out,hist,self.window))
 }
}
fn encode(s:VideoShape,raw:&[u8],prior:&[u8],key:bool)->Result<(Vec<u8>,Vec<u8>)>{
 let (w,h)=(s.width as usize,s.height as usize);let bytes=wire_pixels(s);if raw.len()!=s.bytes()?{return Err(bad("ZMBV input extent"))}
 let mut pic=Vec::with_capacity(bytes);for b in raw.chunks_exact(3){pic.extend_from_slice(b);pic.push(255)}
 if key{let mut b=vec![1,0,1,1,8,16,16];b.extend_from_slice(&crate::zlib::encode_sync(&pic)?);return Ok((b,pic))}
 if prior.len()!=bytes{return Err(state("ZMBV encoder missing reference"))}
 let blocks=w*h/256;let vec_len=(blocks*2).div_ceil(4)*4;let mut z=vec![0;vec_len];
 for k in 0..blocks{
  let(x0,y0)=((k%(w/16)*16)as i32,(k/(w/16)*16)as i32);
  // Fixed small candidate set, score by number of differing BGR bytes.
  // Search zero first, then axial and diagonal displacements -4..4.
  let score=|dx:i32,dy:i32|->u32{let mut v=0;for y in 0..16{for x in 0..16{let a=pixel(&pic,w,h,x0+x,y0+y);let b=pixel(prior,w,h,x0+x+dx,y0+y+dy);v+=a.into_iter().zip(b).filter(|(x,y)|x!=y).count()as u32}}v};
  let(mut dx,mut dy,mut best)=(0,0,score(0,0));
  if best!=0{for x in -4i32..=4{for y in -4i32..=4{if x==0&&y==0{continue}let n=score(x,y);if n<best{best=n;dx=x;dy=y;}if best==0{break}}if best==0{break}}}
  z[k*2]=((dx*2)as i8 as u8)|u8::from(best!=0);z[k*2+1]=(dy*2)as i8 as u8;
  if best!=0{for y in 0..16{for x in 0..16{let a=pixel(&pic,w,h,x0+x,y0+y);let b=pixel(prior,w,h,x0+x+dx,y0+y+dy);z.extend(a.into_iter().zip(b).map(|(x,y)|x^y));}}}
 }
 let comp=crate::zlib::encode_sync(&z)?;let mut b=vec![0];b.extend_from_slice(&comp[2..]);
 if b.len()>MAX_PACKET{return Err(cap("ZMBV encoded packet cap"))}Ok((b,pic))
}
struct Life<O>{pending:Option<O>,end:bool,count:usize,next:Option<(StreamId,Epoch,i64)>}
impl<O> Life<O>{fn new()->Self{Self{pending:None,end:false,count:0,next:None}}
 fn ready(&self)->Result<bool>{if self.end{return Err(state("ZMBV ended"))}Ok(self.pending.is_none())}
 fn time(&self,s:StreamId,e:Epoch,t:Option<Timestamp>,d:Option<Timestamp>)->Result<(StreamId,Epoch,i64)>{
  if self.count>=MAX_FRAMES{return Err(cap("ZMBV sequence frame cap"))}let t=t.ok_or_else(||bad("ZMBV PTS required"))?;
  if t.base()!=clock()||d!=Some(Timestamp::new(1,clock()))||self.next.is_some_and(|x|x!=(s,e,t.ticks())){return Err(bad("ZMBV discontinuous sequence timing"))}
  Ok((s,e,t.ticks().checked_add(1).ok_or_else(||bad("ZMBV timestamp overflow"))?))
 }
 fn commit(&mut self,v:O,next:(StreamId,Epoch,i64)){self.pending=Some(v);self.next=Some(next);self.count+=1}
 fn pull(&mut self)->Result<PullOutcome<O>>{Ok(match self.pending.take(){Some(v)=>PullOutcome::Item(v),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
}
struct D{shape:VideoShape,budget:MemoryBudget,d:DState,life:Life<Frame>}
impl CodecBackend<Packet,Frame> for D{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if !self.life.ready()?{return Ok(SubmitStatus::NeedOutput)}let b=p.payload().as_slice();if p.flags().corrupt||p.flags().discard||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty()||p.flags().key!=(b.first()==Some(&1)){return Err(no("ZMBV flags/metadata unsupported"))}
  let id=self.life.time(p.stream(),p.epoch(),p.pts(),p.duration())?;
  if self.shape.bytes()?>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("ZMBV decode quota"))}
  let(pic,history,window)=self.d.picture(self.shape,b)?;let mut raw=Vec::with_capacity(self.shape.bytes()?);for px in pic.chunks_exact(4){raw.extend_from_slice(&px[..3])}
  let f=canonical_frame(self.shape,"zmbv",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&raw)?)?;
  self.d=DState{prior:pic,history,window};self.life.commit(f,id);Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{self.life.pull()}fn finish(&mut self)->Result<()>{self.life.finish()}fn discard(&mut self,_:Epoch)->Result<()>{self.life=Life::new();self.d=DState::default();Ok(())}
}
struct E{shape:VideoShape,budget:MemoryBudget,prior:Vec<u8>,life:Life<Packet>}
impl CodecBackend<Frame,Packet> for E{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if !self.life.ready()?{return Ok(SubmitStatus::NeedOutput)}let Frame::Video(v)=f else{return Err(no("ZMBV CPU video frame"))};
  if v.presentation().is_some()||v.desc().color!=crate::video::color_for("zmbv")||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("ZMBV frame annotations"))}
  let id=self.life.time(f.stream(),f.epoch(),f.pts(),f.duration())?;let key=self.life.count%GOP==0;
  let (b,pic)=encode(self.shape,&copy_tight(v,self.shape)?,&self.prior,key)?;
  let p=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&b)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
  self.prior=pic;self.life.commit(p,id);Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{self.life.pull()}fn finish(&mut self)->Result<()>{self.life.finish()}fn discard(&mut self,_:Epoch)->Result<()>{self.life=Life::new();self.prior.clear();Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=config(c,Direction::Decode).ok_or_else(||no("ZMBV temporal decoder configuration"))?;Ok(Box::new(D{shape:s,budget:self.0.clone(),d:DState::default(),life:Life::new()}))}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let s=config(c,Direction::Encode).ok_or_else(||no("ZMBV temporal encoder configuration"))?;Ok(Box::new(E{shape:s,budget:self.0.clone(),prior:Vec::new(),life:Life::new()}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for(id,op,f)in[(ENC,Operation::Encode,Factory::Encode(Box::new(Native(budget.clone())))),(DEC,Operation::Decode,Factory::Decode(Box::new(Native(budget.clone()))))]{b.register(Capability::new(id.into(),"zmbv".into(),vec![],MediaKind::Video,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,f)?}Ok(())}
pub fn fixture(enc:bool,w:u32,h:u32,n:usize,mut b:&[u8])->Result<Vec<u8>>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams,CodingHints};use fm_core::provider::{BackendPolicy,Instance};use fm_core::stream::StreamOptions;use fm_core::codec::{Encoder,Decoder,PushOutcome};
 let s=VideoShape{width:w,height:h,format:PixelId::Bgr24};if !supported(s)||!(1..=MAX_FRAMES).contains(&n){return Err(no("ZMBV fixture geometry/count"))}let budget=MemoryBudget::new(16*1024*1024);let d=if enc{Direction::Encode}else{Direction::Decode};
 let c=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"zmbv",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let sel=cat.select(&c)?;if sel.capability().id()!=if enc{ENC}else{DEC}{return Err(state("wrong ZMBV temporal provider"))}
 let dur=Some(Timestamp::new(1,clock()));let mut out=Vec::new();
 match sel.open()?.instance{
  Instance::Encode(mut e) if enc=>{let size=s.bytes()?;if b.len()!=size*n{return Err(bad("ZMBV fixture raw count"))}
   for(i,b)in b.chunks_exact(size).enumerate(){let t=Some(Timestamp::new(i as i64-3,clock()));let f=canonical_frame(s,"zmbv",StreamId(0),Epoch(0),t,dur,SharedBytes::copy_from_slice(&budget,b)?)?;
    if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("ZMBV fixture E blocked"))}let PullOutcome::Item(p)=e.pull()? else{return Err(state("ZMBV missing encoded packet"))};if p.pts()!=t||p.duration()!=dur||p.dts()!=t||p.flags().key!=(i%GOP==0){return Err(state("ZMBV packet contract"))}let b=p.payload().as_slice();out.extend_from_slice(&(b.len()as u32).to_le_bytes());out.extend_from_slice(b);
   }e.finish()?;if !matches!(e.pull()?,PullOutcome::Eof){return Err(state("ZMBV encode drain"))}},
  Instance::Decode(mut d) if !enc=>{for i in 0..n{let len=u32::from_le_bytes(b.get(..4).ok_or_else(||bad("ZMBV fixture packet size"))?.try_into().unwrap())as usize;if len==0||len>MAX_PACKET||len>b.len()-4{return Err(bad("ZMBV fixture packet extent"))}let data=&b[4..4+len];b=&b[4+len..];let t=Some(Timestamp::new(i as i64-3,clock()));let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key:data[0]==1,..Default::default()},..Default::default()},Default::default())?;
   if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("ZMBV fixture D blocked"))}let PullOutcome::Item(f)=d.pull()?else{return Err(state("ZMBV fixture no frame"))};if f.pts()!=t||f.duration()!=dur{return Err(state("ZMBV frame contract"))}let Frame::Video(v)=f else{return Err(state("ZMBV frame type"))};out.extend(copy_tight(&v,s)?);
  }if !b.is_empty(){return Err(bad("ZMBV fixture trailing input"))}d.finish()?;if !matches!(d.pull()?,PullOutcome::Eof){return Err(state("ZMBV decode drain"))}},_=>return Err(state("ZMBV fixture direction"))
 }Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn moving_reference(){let s=VideoShape{width:32,height:16,format:PixelId::Bgr24};let raw:Vec<_>=(0..s.bytes().unwrap()).map(|i|(i*73)as u8).collect();let(k,wire)=encode(s,&raw,&[],true).unwrap();let mut d=DState::default();let(p,h,w)=d.picture(s,&k).unwrap();assert_eq!(p,wire);d=DState{prior:p,history:h,window:w};let(next,_)=encode(s,&raw,&wire,false).unwrap();assert_eq!(d.picture(s,&next).unwrap().0,wire);assert!(d.picture(s,&next[..next.len()-1]).is_err());}}
