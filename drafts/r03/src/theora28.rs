//! Bounded Theora 3.2.1, complete data packets and three BE-length-prefixed headers.
//! Encoder emits intra-only packets with VP3 default setup, q=63; decoder allows
//! I/P packets. No Ogg transport or arbitrary format negotiation.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
use oxideav_theora::{TheoraIdentHeader,PixelFormat,ColorSpace,SetupHeaderTables,FrameEncoder,FrameDecoder,SourceFrame};
use std::panic::{catch_unwind,AssertUnwindSafe};
const MAX_PACKET:usize=512*1024;
const MAX_HEADER:usize=32*1024;
pub const MAX_FRAMES:usize=32;
const ENC:&str="oxideav-theora.theora.encode";
const DEC:&str="oxideav-theora.theora.decode";
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&(16..=128).contains(&s.width)&&(16..=128).contains(&s.height)&&s.width%16==0&&s.height%16==0}
fn ident(s:VideoShape)->TheoraIdentHeader{TheoraIdentHeader{vmaj:3,vmin:2,vrev:1,fmbw:(s.width/16)as u16,fmbh:(s.height/16)as u16,picw:s.width,pich:s.height,picx:0,picy:0,frn:25,frd:1,parn:1,pard:1,cs:ColorSpace::Undefined,nombr:0,qual:63,kfgshift:6,pf:PixelFormat::Yuv420}}
fn guarded<T>(f:impl FnOnce()->std::result::Result<T,oxideav_theora::Error>)->Result<T>{catch_unwind(AssertUnwindSafe(f)).map_err(|_|bad("Theora codec panic"))?.map_err(|_|bad("Theora codec rejected input"))}
pub fn encoder_extradata(s:VideoShape)->Result<Vec<u8>>{
 if !profile(s){return Err(no("Theora shape"))}
 let a=guarded(||oxideav_theora::encode_identification_header(&ident(s)))?;
 let b=guarded(||oxideav_theora::encode_comment_header("Ferrum Media",&[]))?;
 let c=guarded(||oxideav_theora::encode_setup_header(&SetupHeaderTables::vp3_defaults()))?;
 let mut out=vec![];for p in [&a,&b,&c]{let n=u16::try_from(p.len()).map_err(|_|cap("Theora header size"))?;out.extend(n.to_be_bytes());out.extend(p);}
 if out.len()>MAX_HEADER{return Err(cap("Theora header total"))}Ok(out)
}
fn heads(mut s:&[u8])->Result<([&[u8];3],&[u8])>{
 let mut out=[&[][..];3];for (i,p) in out.iter_mut().enumerate(){let n=u16::from_be_bytes(s.get(..2).ok_or_else(||bad("Theora header length"))?.try_into().unwrap())as usize;s=&s[2..];*p=s.get(..n).ok_or_else(||bad("Theora header extent"))?;s=&s[n..];if p.len()<7||p[0]!=0x80+i as u8||&p[1..7]!=b"theora"{return Err(bad("Theora header order"))}}
 if out.iter().map(|p|p.len()+2).sum::<usize>()>MAX_HEADER{return Err(cap("Theora header total"))}Ok((out,s))
}
fn decoder(s:VideoShape,extra:&[u8])->Result<FrameDecoder>{
 if !profile(s)||extra.len()>MAX_HEADER{return Err(no("Theora profile or header extent"))}
 let ([a,b,c],tail)=heads(extra)?;if !tail.is_empty()||a.len()!=42||b.len()>4096{return Err(bad("Theora header extent"))}
 let id=guarded(||oxideav_theora::decode_identification_header(a))?;
 if id.version()!=0x030201||id.coded_width()!=s.width||id.coded_height()!=s.height||id.picw!=s.width||id.pich!=s.height||id.picx!=0||id.picy!=0||id.frn!=25||id.frd!=1||id.pf!=PixelFormat::Yuv420||id.cs!=ColorSpace::Undefined||!matches!((id.parn,id.pard),(0,0)|(1,1)){return Err(no("Theora header profile"))}
 // Reject comments with implausible count before upstream allocation.
 let r=&b[7..];let v=u32::from_le_bytes(r.get(..4).ok_or_else(||bad("Theora comment vendor length"))?.try_into().unwrap())as usize;
 let pos=4usize.checked_add(v).ok_or_else(||bad("Theora comment extent"))?;let n=u32::from_le_bytes(r.get(pos..pos.checked_add(4).ok_or_else(||bad("Theora comment count"))?).ok_or_else(||bad("Theora comment count"))?.try_into().unwrap());if n>128{return Err(cap("Theora comment count"))}
 guarded(||oxideav_theora::parse_comment_header(b))?;
 let setup=guarded(||oxideav_theora::decode_setup_header(c))?;
 guarded(||FrameDecoder::new(id,setup))
}
fn shape_for(c:&OpenConfig,d:Direction)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="theora"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding!=Default::default(){return None}let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};let ex=s.extradata()?.as_slice();
 if !profile(shape)||ex.len()>MAX_HEADER{return None}
 if d==Direction::Encode&&encoder_extradata(shape).ok()?.as_slice()!=ex{return None}
 if d==Direction::Decode&&decoder(shape,ex).is_err(){return None}Some(shape)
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
struct E{shape:VideoShape,budget:MemoryBudget,enc:FrameEncoder,life:Life<Packet>}
impl CodecBackend<Frame,Packet> for E{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{if !self.life.ready()?{return Ok(SubmitStatus::NeedOutput)}let Frame::Video(v)=f else{return Err(no("Theora CPU video"))};
 if v.presentation().is_some()||v.desc().color!=crate::video::color_for("theora")||!f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){return Err(no("Theora frame annotations"))}
 let id=self.life.time(f.stream(),f.epoch(),f.pts(),f.duration())?;
 if MAX_PACKET+self.shape.bytes()?>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("Theora encoder quota"))}
 let b=copy_tight(v,self.shape)?;let w=self.shape.width as usize;let n=w*self.shape.height as usize;
 let source=SourceFrame{samples_y:flip(&b[..n],w),samples_cb:flip(&b[n..n+n/4],w/2),samples_cr:flip(&b[n+n/4..],w/2)};
 self.life.failed=true;let bytes=guarded(||self.enc.encode_intra_frame(&source))?;
 if bytes.is_empty()||bytes.len()>MAX_PACKET||bytes[0]&0xc0!=0{return Err(bad("Theora encoder packet extent/type"))}
 let p=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&bytes)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 self.life.commit(p,id);Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<Packet>>{self.life.pull()}fn finish(&mut self)->Result<()>{self.life.finish()}fn discard(&mut self,_:Epoch)->Result<()>{self.life=Life::new();Ok(())}
}
struct D{shape:VideoShape,budget:MemoryBudget,extra:Vec<u8>,dec:FrameDecoder,life:Life<Frame>}
impl CodecBackend<Packet,Frame> for D{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{if !self.life.ready()?{return Ok(SubmitStatus::NeedOutput)}
 let b=p.payload().as_slice();if b.len()>MAX_PACKET{return Err(cap("Theora packet cap"))}if b.is_empty()||b[0]&0x80!=0{return Err(no("Theora requires nonempty data packet"))}
 if p.flags().corrupt||p.flags().discard||p.flags().key!=(b[0]&0x40==0)||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("Theora packet flags/timing"))}
 if self.life.sent==0&&!p.flags().key{return Err(no("Theora first frame must be intra"))}
 let id=self.life.time(p.stream(),p.epoch(),p.pts(),p.duration())?;
 if self.shape.bytes()?>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("Theora decode quota"))}
 self.life.failed=true;let decoded=guarded(||self.dec.decode_frame(b))?;let c=guarded(||self.dec.crop_for_display(&decoded))?;
 let w=self.shape.width as usize;let mut data=flip(&c.samples_y,w);data.extend(flip(&c.samples_cb,w/2));data.extend(flip(&c.samples_cr,w/2));let f=canonical_frame(self.shape,"theora",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&data)?)?;
 self.life.commit(f,id);Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<Frame>>{self.life.pull()}fn finish(&mut self)->Result<()>{self.life.finish()}fn discard(&mut self,_:Epoch)->Result<()>{self.dec=decoder(self.shape,&self.extra)?;self.life=Life::new();Ok(())}
}
struct Native(MemoryBudget);
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let s=shape_for(c,Direction::Encode).ok_or_else(||no("Theora encoder config"))?;Ok(Box::new(E{shape:s,budget:self.0.clone(),enc:guarded(||FrameEncoder::new(ident(s),SetupHeaderTables::vp3_defaults(),63))?,life:Life::new()}))}
}
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=shape_for(c,Direction::Decode).ok_or_else(||no("Theora decoder config"))?;let extra=c.stream().extradata().unwrap().as_slice().to_vec();Ok(Box::new(D{shape:s,budget:self.0.clone(),dec:decoder(s,&extra)?,extra,life:Life::new()}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for (id,op,f) in [(ENC,Operation::Encode,Factory::Encode(Box::new(Native(budget.clone())))),(DEC,Operation::Decode,Factory::Decode(Box::new(Native(budget.clone()))))]{b.register(Capability::new(id.into(),"theora".into(),vec![],MediaKind::Video,op,Provider::NativeRust,"0.0.12".into(),0,Availability::DeclaredAvailable)?,f)?}Ok(())}
fn cfg(s:VideoShape,d:Direction,extra:&[u8],budget:&MemoryBudget)->Result<OpenConfig>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams};use fm_core::provider::BackendPolicy;use fm_core::stream::StreamOptions;
 OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"theora",StreamOptions{time_base:Some(clock()),extradata:Some(SharedBytes::copy_from_slice(budget,extra)?),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:Default::default()}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)
}
pub fn fixture_encode(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
 use fm_core::codec::{Encoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};if !profile(s)||!(1..=MAX_FRAMES).contains(&count)||s.bytes()?.checked_mul(count)!=Some(input.len()){return Err(no("Theora encode fixture extent"))}
 let budget=MemoryBudget::new(16*1024*1024);let mut out=encoder_extradata(s)?;let cat=crate::catalog(&budget)?;let c=cfg(s,Direction::Encode,&out,&budget)?;let chosen=cat.select(&c)?;if chosen.capability().id()!=ENC{return Err(bad("Theora incorrect provider"))}let Instance::Encode(mut e)=chosen.open()?.instance else{return Err(bad("Theora encoder missing"))};
 for(i,b)in input.chunks_exact(s.bytes()?).enumerate(){let pts=Timestamp::new(i as i64,clock());let f=canonical_frame(s,"theora",StreamId(0),Epoch(0),Some(pts),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&budget,b)?)?;if !matches!(e.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state("Theora encoder blocked"))}let PullOutcome::Item(p)=e.pull()? else{return Err(state("Theora no packet"))};if p.pts()!=Some(pts)||p.dts()!=Some(pts)||p.duration()!=Some(Timestamp::new(1,clock()))||!p.flags().key{return Err(state("Theora encoded timing"))}out.extend((p.payload().len()as u32).to_be_bytes());out.extend(p.payload().as_slice());}
 e.finish()?;if !matches!(e.pull()?,PullOutcome::Eof){return Err(state("Theora EOF"))}Ok(out)
}
pub fn fixture_decode(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
 use fm_core::codec::{Decoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};if !profile(s)||!(1..=MAX_FRAMES).contains(&count){return Err(no("Theora decode fixture extent"))}
 let (_,mut tail)=heads(input)?;let extra=&input[..input.len()-tail.len()];let budget=MemoryBudget::new(16*1024*1024);let cat=crate::catalog(&budget)?;let c=cfg(s,Direction::Decode,extra,&budget)?;let chosen=cat.select(&c)?;if chosen.capability().id()!=DEC{return Err(bad("Theora incorrect provider"))}let Instance::Decode(mut d)=chosen.open()?.instance else{return Err(bad("Theora decoder missing"))};let mut out=vec![];
 for i in 0..count{let n=u32::from_be_bytes(tail.get(..4).ok_or_else(||bad("Theora packet length"))?.try_into().unwrap())as usize;tail=&tail[4..];if n==0||n>MAX_PACKET{return Err(cap("Theora packet length"))}let b=tail.get(..n).ok_or_else(||bad("Theora packet truncation"))?;tail=&tail[n..];let pts=Timestamp::new(i as i64,clock());let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key:b[0]&0x40==0,..Default::default()},..Default::default()},Default::default())?;if !matches!(d.push(p).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state("Theora decoder blocked"))}let PullOutcome::Item(Frame::Video(f))=d.pull()? else{return Err(state("Theora no frame"))};out.extend(copy_tight(&f,s)?);}
 if !tail.is_empty(){return Err(bad("Theora trailing packet bytes"))}d.finish()?;if !matches!(d.pull()?,PullOutcome::Eof){return Err(state("Theora EOF"))}Ok(out)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn headers_geometry_and_invalid_extent(){
  let s=VideoShape{width:32,height:32,format:PixelId::Yuv420p8};
  let x=encoder_extradata(s).unwrap();assert!(decoder(s,&x).is_ok());
  assert!(decoder(VideoShape{width:48,..s},&x).is_err());
  assert!(decoder(s,&x[..x.len()-1]).is_err());
  assert!(encoder_extradata(VideoShape{width:31,..s}).is_err());
  let mut x=x;x.push(0);assert!(decoder(s,&x).is_err());
 }
 #[test]fn lifecycle_transaction_and_reset(){
  let s=VideoShape{width:32,height:32,format:PixelId::Yuv420p8};let b=MemoryBudget::new(4*1024*1024);
  let frame=|i,e|canonical_frame(s,"theora",StreamId(0),Epoch(e),Some(Timestamp::new(i,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&vec![128;s.bytes().unwrap()]).unwrap()).unwrap();
  let extra=encoder_extradata(s).unwrap();let mut e=E{shape:s,budget:b.clone(),enc:FrameEncoder::new(ident(s),SetupHeaderTables::vp3_defaults(),63).unwrap(),life:Life::new()};
  assert!(matches!(e.submit(&frame(7,0)).unwrap(),SubmitStatus::Accepted));assert!(matches!(e.submit(&frame(8,0)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(p)=e.receive().unwrap() else{panic!()};assert!(e.submit(&frame(9,0)).is_err());assert!(matches!(e.submit(&frame(8,0)).unwrap(),SubmitStatus::Accepted));e.finish().unwrap();assert!(matches!(e.receive().unwrap(),PullOutcome::Item(_)));assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));e.discard(Epoch(1)).unwrap();assert!(matches!(e.submit(&frame(0,1)).unwrap(),SubmitStatus::Accepted));
  let mut d=D{shape:s,budget:b.clone(),extra:extra.clone(),dec:decoder(s,&extra).unwrap(),life:Life::new()};assert!(matches!(d.submit(&p).unwrap(),SubmitStatus::Accepted));assert!(matches!(d.submit(&p).unwrap(),SubmitStatus::NeedOutput));let PullOutcome::Item(f)=d.receive().unwrap()else{panic!()};assert_eq!(f.pts(),p.pts());d.finish().unwrap();assert!(matches!(d.receive().unwrap(),PullOutcome::Eof));d.discard(Epoch(1)).unwrap();assert!(matches!(d.receive().unwrap(),PullOutcome::NeedInput));
 }
}
