//! Theora low-delay closed GOP8 encoder with reconstructed previous reference and motion search.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use oxideav_theora::{TheoraIdentHeader,PixelFormat,ColorSpace,SetupHeaderTables,FrameEncoder,FrameDecoder,SourceFrame};
use std::panic::{catch_unwind,AssertUnwindSafe};
const MAX_PACKET:usize=512*1024;
const MAX_HEADER:usize=32*1024;
pub const MAX_FRAMES:usize=32;
const ENC:&str="oxideav-theora.theora.sequence.encode";
const GOP:usize=8;
const PROFILE:&str="closed-gop8";
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&(16..=128).contains(&s.width)&&(16..=128).contains(&s.height)&&s.width%16==0&&s.height%16==0}
fn ident(s:VideoShape)->TheoraIdentHeader{TheoraIdentHeader{vmaj:3,vmin:2,vrev:1,fmbw:(s.width/16)as u16,fmbh:(s.height/16)as u16,picw:s.width,pich:s.height,picx:0,picy:0,frn:25,frd:1,parn:1,pard:1,cs:ColorSpace::Undefined,nombr:0,qual:63,kfgshift:6,pf:PixelFormat::Yuv420}}
fn guarded<T>(f:impl FnOnce()->std::result::Result<T,oxideav_theora::Error>)->Result<T>{catch_unwind(AssertUnwindSafe(f)).map_err(|_|bad("Theora codec panic"))?.map_err(|_|bad("Theora codec rejected input"))}
fn shape_for(c:&OpenConfig)->Option<VideoShape>{
 let d=Direction::Encode;
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="theora"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};let ex=s.extradata()?.as_slice();
 if !profile(shape)||ex.len()>MAX_HEADER{return None}
 if d==Direction::Encode&&crate::theora28::encoder_extradata(shape).ok()?.as_slice()!=ex{return None}
 Some(shape)
}
fn flip(p:&[u8],w:usize)->Vec<u8>{p.chunks_exact(w).rev().flatten().copied().collect()}
struct Life<T>{pending:Option<T>,origin:Option<(StreamId,Epoch,i64)>,sent:usize,end:bool,failed:bool}
impl<T> Life<T>{
 fn new()->Self{Self{pending:None,origin:None,sent:0,end:false,failed:false}}
 fn ready(&self)->Result<bool>{if self.end||self.failed{return Err(state("Theora sealed or failed"))}if self.pending.is_some(){return Ok(false)}if self.sent>=MAX_FRAMES{return Err(cap("Theora frame cap"))}Ok(true)}
 fn time(&self,s:StreamId,e:Epoch,p:Option<Timestamp>,d:Option<Timestamp>)->Result<(StreamId,Epoch,i64)>{let p=p.ok_or_else(||no("Theora requires PTS"))?;if p.base()!=clock()||d!=Some(Timestamp::new(1,clock())){return Err(no("Theora clock"))}let id=self.origin.unwrap_or((s,e,p.ticks()));if id.0!=s||id.1!=e||id.2.checked_add(self.sent as i64)!=Some(p.ticks())||p.ticks().checked_add(1).is_none(){return Err(no("Theora discontinuity"))}Ok(id)}
 fn commit(&mut self,out:T,id:(StreamId,Epoch,i64)){self.pending=Some(out);self.origin=Some(id);self.sent+=1;self.failed=false}
 fn pull(&mut self)->Result<PullOutcome<T>>{if self.failed{return Err(state("Theora failed; reset required"))}Ok(match self.pending.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{if self.end||self.failed{return Err(state("Theora sealed or failed"))}self.end=true;Ok(())}
}
struct E{shape:VideoShape,budget:MemoryBudget,enc:FrameEncoder,mirror:FrameDecoder,life:Life<Packet>}
fn context(s:VideoShape)->Result<(FrameEncoder,FrameDecoder)>{let setup=SetupHeaderTables::vp3_defaults();let i=ident(s);Ok((guarded(||FrameEncoder::new(i.clone(),setup.clone(),63))?,guarded(||FrameDecoder::new(i,setup))?))}
impl CodecBackend<Frame,Packet> for E{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{if !self.life.ready()?{return Ok(SubmitStatus::NeedOutput)}let Frame::Video(v)=f else{return Err(no("Theora CPU video"))};
 if v.presentation().is_some()||v.desc().color!=crate::video::color_for("theora")||!f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){return Err(no("Theora frame annotations"))}
 let id=self.life.time(f.stream(),f.epoch(),f.pts(),f.duration())?;
 if MAX_PACKET+8*self.shape.bytes()?>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("Theora encoder quota"))}
 let b=copy_tight(v,self.shape)?;let w=self.shape.width as usize;let n=w*self.shape.height as usize;
 let source=SourceFrame{samples_y:flip(&b[..n],w),samples_cb:flip(&b[n..n+n/4],w/2),samples_cr:flip(&b[n+n/4..],w/2)};
 self.life.failed=true;
 let key=self.life.sent%GOP==0;
 let bytes=if key{guarded(||self.enc.encode_intra_frame(&source))?}else{
   let refs=guarded(||self.mirror.reference_store().as_reference_plane_set())?;
   guarded(||self.enc.encode_inter_frame_motion(&source,&refs))?
 };
 if bytes.is_empty()||bytes.len()>MAX_PACKET||bytes[0]&0x80!=0||(bytes[0]&0x40==0)!=key{return Err(bad("Theora sequence encoder packet extent/type"))}
 // Promote only reconstructed, loop-filtered pictures (not source pixels); keyframes refresh both references.
 let _=guarded(||self.mirror.decode_frame(&bytes))?;
 let p=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&bytes)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
 self.life.commit(p,id);Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<Packet>>{self.life.pull()}fn finish(&mut self)->Result<()>{self.life.finish()}fn discard(&mut self,_:Epoch)->Result<()>{let (e,m)=context(self.shape)?;self.enc=e;self.mirror=m;self.life=Life::new();Ok(())}
}

struct Native(MemoryBudget);
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let s=shape_for(c).ok_or_else(||no("Theora sequence encoder config"))?;let (enc,mirror)=context(s)?;Ok(Box::new(E{shape:s,budget:self.0.clone(),enc,mirror,life:Life::new()}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ENC.into(),"theora".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.0.12".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())}
fn cfg(s:VideoShape,d:Direction,extra:&[u8],budget:&MemoryBudget)->Result<OpenConfig>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams};use fm_core::provider::BackendPolicy;use fm_core::stream::StreamOptions;
 OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"theora",StreamOptions{time_base:Some(clock()),extradata:Some(SharedBytes::copy_from_slice(budget,extra)?),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:fm_core::params::CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)
}
pub fn fixture_encode(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
 use fm_core::codec::{Encoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};if !profile(s)||!(1..=MAX_FRAMES).contains(&count)||s.bytes()?.checked_mul(count)!=Some(input.len()){return Err(no("Theora encode fixture extent"))}
 let budget=MemoryBudget::new(16*1024*1024);let mut out=crate::theora28::encoder_extradata(s)?;let cat=crate::catalog(&budget)?;let c=cfg(s,Direction::Encode,&out,&budget)?;let chosen=cat.select(&c)?;if chosen.capability().id()!=ENC{return Err(bad("Theora incorrect provider"))}let Instance::Encode(mut e)=chosen.open()?.instance else{return Err(bad("Theora encoder missing"))};
 for(i,b)in input.chunks_exact(s.bytes()?).enumerate(){let pts=Timestamp::new(i as i64,clock());let f=canonical_frame(s,"theora",StreamId(0),Epoch(0),Some(pts),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&budget,b)?)?;if !matches!(e.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state("Theora encoder blocked"))}let PullOutcome::Item(p)=e.pull()? else{return Err(state("Theora no packet"))};if p.pts()!=Some(pts)||p.dts()!=Some(pts)||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().key!=(i%GOP==0){return Err(state("Theora encoded timing"))}out.extend((p.payload().len()as u32).to_be_bytes());out.extend(p.payload().as_slice());}
 e.finish()?;if !matches!(e.pull()?,PullOutcome::Eof){return Err(state("Theora EOF"))}Ok(out)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn explicit_profile_and_quota(){
  let s=VideoShape{width:32,height:32,format:PixelId::Yuv420p8};let b=MemoryBudget::new(4*1024*1024);let extra=crate::theora28::encoder_extradata(s).unwrap();
  let c=cfg(s,Direction::Encode,&extra,&b).unwrap();assert_eq!(shape_for(&c),Some(s));let mut wrong=extra.clone();wrong[5]^=1;let c=cfg(s,Direction::Encode,&wrong,&b).unwrap();assert!(shape_for(&c).is_none());
  let (enc,mirror)=context(s).unwrap();let mut e=E{shape:s,budget:MemoryBudget::new(1024),enc,mirror,life:Life::new()};
  let f=canonical_frame(s,"theora",StreamId(0),Epoch(0),Some(Timestamp::new(0,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&vec![128;s.bytes().unwrap()]).unwrap()).unwrap();
  assert!(e.submit(&f).is_err());assert!(matches!(e.receive().unwrap(),PullOutcome::NeedInput));assert_eq!(e.life.sent,0);
 }
 #[test]fn gop_transaction_backpressure_and_reset(){
  let s=VideoShape{width:32,height:32,format:PixelId::Yuv420p8};let b=MemoryBudget::new(4*1024*1024);
  let frame=|i,e|canonical_frame(s,"theora",StreamId(0),Epoch(e),Some(Timestamp::new(i,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&vec![128;s.bytes().unwrap()]).unwrap()).unwrap();
  let (enc,mirror)=context(s).unwrap();let mut e=E{shape:s,budget:b.clone(),enc,mirror,life:Life::new()};
  for i in 0..=GOP{
   let f=frame(i as i64+7,0);assert!(matches!(e.submit(&f).unwrap(),SubmitStatus::Accepted));assert!(matches!(e.submit(&frame(i as i64+8,0)).unwrap(),SubmitStatus::NeedOutput));
   let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert_eq!(p.flags().key,i%GOP==0);assert_eq!(p.pts(),f.pts());assert_eq!(p.payload().as_slice()[0]&0x40==0,p.flags().key);assert!(e.submit(&frame(i as i64+9,0)).is_err());
  }
  e.finish().unwrap();assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));e.discard(Epoch(1)).unwrap();assert!(matches!(e.submit(&frame(0,1)).unwrap(),SubmitStatus::Accepted));let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(p.flags().key);
 }
 #[test]fn moving_picture_emits_nonzero_previous_reference_vectors(){
  use oxideav_theora::{decode_data_packet_header_and_blocks,ChromaBlockLayout,DcPredictionGeometry,MotionVector};
  let s=VideoShape{width:64,height:48,format:PixelId::Yuv420p8};let b=MemoryBudget::new(4*1024*1024);
  let frame=|i:usize|{
   let mut raw=Vec::new();
   for y in 0..48usize{for x in 0..64usize{let sx=(x+64-i*2)%64;let sy=(y+48-i*2)%48;raw.push((32+((sx*37+sy*53+sx*sy*7)%180)+i*4)as u8);}}
   raw.extend(vec![128;1536]);canonical_frame(s,"theora",StreamId(0),Epoch(0),Some(Timestamp::new(i as i64,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&raw).unwrap()).unwrap()
  };
  let (enc,mirror)=context(s).unwrap();let mut e=E{shape:s,budget:b.clone(),enc,mirror,life:Life::new()};
  e.submit(&frame(0)).unwrap();assert!(matches!(e.receive().unwrap(),PullOutcome::Item(_)));
  e.submit(&frame(1)).unwrap();let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(!p.flags().key);
  let g=e.mirror.geometry();let cb:Vec<&[u32]>=g.chroma_cb.iter().map(|x|x.as_slice()).collect();let cr:Vec<&[u32]>=g.chroma_cr.iter().map(|x|x.as_slice()).collect();
  let orders:[&[u32];3]=[&g.plane_raster_order[0],&g.plane_raster_order[1],&g.plane_raster_order[2]];
  let got=decode_data_packet_header_and_blocks(p.payload().as_slice(),false,g.pf,g.nsbs,g.nbs,g.nmbs,&g.block_to_super_block,&g.macro_block_to_luma_blocks,ChromaBlockLayout{cb:&cb,cr:&cr},&e.mirror.setup_tables().huffman_tables[..],DcPredictionGeometry{block_to_macro_block:&g.mbi_of_block,neighbors:&g.neighbors,plane_raster_order:&orders}).unwrap();
  assert!(got.mvects.iter().any(|&v|v!=MotionVector::ZERO));
 }

}
