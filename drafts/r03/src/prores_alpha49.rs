//! Native RDD36 progressive 4:4:4 16-bit surfaces with 16-bit coded alpha LE video sample codec.
//! Pinned oxideav-prores 0.1.1; independent frames, fixed QI2 encoder,
//! no claim of bitrate/profile certification, RAW, interlace, MOV,
//! or arbitrary in-band color/aspect metadata mapping.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
use oxideav_core::{VideoFrame,VideoPlane};
use oxideav_prores::{alpha::AlphaChannelType,encoder::encode_frame_with_alpha,decoder::{decode_packet_with_options,BitDepth,OutputRange},frame::{self,Profile,ChromaFormat}};
use std::panic::{catch_unwind,AssertUnwindSafe};
pub const MAX_PACKET:usize=8*1024*1024;
pub const MAX_RAW:usize=1920*1080*8;
const MAX_FRAMES:usize=32;
const ENC:&str="oxideav-prores.prores.progressive444-alpha16.encode";
const DEC:&str="oxideav-prores.prores.progressive444-alpha16.decode";
const PROFILE:&str="progressive-444-alpha16";
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuva444p16Le&&(16..=1920).contains(&s.width)&&(16..=1080).contains(&s.height)&&s.width%16==0&&s.height%16==0}
fn guarded<T>(f:impl FnOnce()->oxideav_core::Result<T>)->Result<T>{catch_unwind(AssertUnwindSafe(f)).map_err(|_|bad("ProRes backend panic"))?.map_err(|_|bad("ProRes backend rejected frame"))}
fn shape_for(c:&OpenConfig,d:Direction)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="prores"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};profile(shape).then_some(shape)
}
// The pinned decoder accepts extra bytes after the last alpha run. Bound
// and account for the exact alpha entropy region independently before decoding.
fn alpha_extent(data:&[u8],mut remaining:usize)->Result<()> {
 use oxideav_prores::bitstream::BitReader;
 let mut br=BitReader::new(data);
 while remaining!=0 {
  let escape=guarded(||br.read_bit())?;
  guarded(||br.read_bits(if escape==1{16}else{7}))?;
  let run=if guarded(||br.read_bit())?==1{1}else{
   let v=guarded(||br.read_bits(4))?;
   if v!=0{v+1}else{let long=guarded(||br.read_bits(11))?+1;if long<17{return Err(bad("ProRes alpha noncanonical long run"))}long}
  } as usize;
  remaining=remaining.checked_sub(run).ok_or_else(||bad("ProRes alpha run overflows slice"))?;
 }
 let pad=(8-br.bit_pos()%8)%8;
 for _ in 0..pad {if guarded(||br.read_bit())?!=0{return Err(bad("ProRes alpha nonzero alignment"))}}
 if br.byte_pos()!=data.len(){return Err(bad("ProRes trailing alpha syntax"))}Ok(())
}
fn preflight(s:VideoShape,b:&[u8])->Result<()> {
 if !profile(s){return Err(no("ProRes profile geometry"))}
 if b.len()>MAX_PACKET{return Err(cap("ProRes packet cap"))}
 let (h,picture)=guarded(||frame::parse_frame(b))?;
 if u32::from_be_bytes(b[..4].try_into().unwrap())as usize!=b.len(){return Err(bad("ProRes complete single packet required"))}
 if u32::from(h.width)!=s.width||u32::from(h.height)!=s.height||h.chroma_format!=ChromaFormat::Y444||h.interlace_mode!=0||h.alpha_channel_type!=2||h.bitstream_version!=1||
 h.aspect_ratio_information!=0||!matches!(h.frame_rate_code,0|3)||h.color_primaries!=2||h.transfer_characteristic!=2||h.matrix_coefficients!=2{return Err(no("ProRes progressive 4444 alpha16 version1, matching shape and unspecified color/aspect required"))}
 if h.frame_header_size as usize!=20+64*usize::from(h.load_luma_quantization_matrix)+64*usize::from(h.load_chroma_quantization_matrix)||h.luma_qmat.contains(&0)||h.chroma_qmat.contains(&0){return Err(bad("ProRes frame header extent or quant weights"))}
 let(ph,rest)=guarded(||frame::parse_picture_header(picture))?;
 if ph.picture_header_size!=8||ph.picture_size as usize!=picture.len(){return Err(bad("ProRes single base picture extent"))}
 let count=frame::slice_count((s.width as usize).div_ceil(16),ph.log2_desired_slice_size_in_mb,(s.height as usize).div_ceil(16));
 if count==0||count>120*68||rest.len()<count*2{return Err(bad("ProRes slice table extent"))}
 let(table,mut payload)=rest.split_at(count*2);
 let template=frame::compute_slice_sizes((s.width as usize)/16,ph.log2_desired_slice_size_in_mb);
 for (i,size) in table.chunks_exact(2).enumerate(){
  let n=u16::from_be_bytes(size.try_into().unwrap())as usize;
  let slice=payload.get(..n).ok_or_else(||bad("ProRes slice extent"))?;payload=&payload[n..];
  let(sh,body)=guarded(||frame::parse_slice_header(slice,true))?;
  if sh.slice_header_size!=8||sh.coded_size_of_y_data==0||sh.coded_size_of_cb_data==0||sh.coded_size_of_cr_data.unwrap_or(0)==0||(sh.coded_size_of_y_data as usize+sh.coded_size_of_cb_data as usize+sh.coded_size_of_cr_data.unwrap_or(0) as usize)>=body.len(){return Err(bad("ProRes 444 slice plane extent"))}
  let color=sh.coded_size_of_y_data as usize+sh.coded_size_of_cb_data as usize+sh.coded_size_of_cr_data.unwrap_or(0) as usize;
  alpha_extent(&body[color..],template[i%template.len()]*256)?;
 }
 if !payload.is_empty(){return Err(bad("ProRes trailing picture data"))}Ok(())
}
// The pinned decoder and encoder use luma's row-major chroma-block order
// for 4:4:4. Independent RDD36 packet cross-read instead requires column-major
// chroma order. Swap TR/BL chroma blocks at the boundary, an involution.
// Complete 16×16 geometry is mandatory to avoid losing cropped edge samples.
fn normalize_chroma(s:VideoShape,b:&mut [u8]) {
 let w=s.width as usize;let h=s.height as usize;let n=w*h*2;
 for c in 1..=2 {for y in (0..h).step_by(16) {for x in (0..w).step_by(16) {
  for i in 0..8 {for j in 0..16 {b.swap(c*n+2*((y+i)*w+x+8)+j,c*n+2*((y+8+i)*w+x)+j);}}
 }}}
}
fn encode(s:VideoShape,b:&[u8])->Result<Vec<u8>>{
 if !profile(s)||b.len()!=s.bytes()?{return Err(bad("ProRes source extent"))}
 let mut packed=b.to_vec();normalize_chroma(s,&mut packed);let b=packed.as_slice();
 let w=s.width as usize;let n=w*s.height as usize*2;
 let f=VideoFrame{pts:None,planes:vec![VideoPlane{stride:w*2,data:b[..n].to_vec()},VideoPlane{stride:w*2,data:b[n..2*n].to_vec()},VideoPlane{stride:w*2,data:b[2*n..3*n].to_vec()},VideoPlane{stride:w*2,data:b[3*n..].to_vec()}]};
 let mut encoded=guarded(||encode_frame_with_alpha(&f,s.width,s.height,ChromaFormat::Y444,BitDepth::Sixteen,Profile::Prores4444,2,Some(AlphaChannelType::Sixteen)))?;
 // The vendor free encoder defaults its metadata bytes to zero. H.273
 // matrix code 0 denotes GBR, not an unspecified YCbCr matrix. Normalize
 // the three frame-header code fields to 2 (unspecified), preserving all
 // slice/entropy bytes and lengths. Packet prologue = 8, codes = 14..17.
 if encoded.len()<28||&encoded[4..8]!=b"icpf"{return Err(bad("ProRes emitted header extent"))}
 encoded[22..25].fill(2);
 preflight(s,&encoded)?;Ok(encoded)
}
fn decode(s:VideoShape,b:&[u8])->Result<Vec<u8>>{
 preflight(s,b)?;
 let f=guarded(||decode_packet_with_options(b,None,Some((BitDepth::Sixteen,ChromaFormat::Y444)),OutputRange::Video))?;
 let planes=f.image_planes();
 if planes.len()!=4{return Err(bad("ProRes reconstructed plane count"))}
 let mut output=Vec::new();output.try_reserve_exact(s.bytes()?).map_err(|_|cap("ProRes output allocation"))?;
 for p in planes.iter(){
  let width=s.width as usize*2;
  if p.stride<width||p.data.len()<p.stride.checked_mul(s.height as usize).ok_or_else(||bad("ProRes stride overflow"))?{return Err(bad("ProRes reconstructed plane extent"))}
  for row in 0..s.height as usize{output.extend_from_slice(&p.data[row*p.stride..row*p.stride+width]);}
 }
 if output.len()!=s.bytes()?{return Err(bad("ProRes reconstructed sample extent"))}
 normalize_chroma(s,&mut output);
 Ok(output)
}
struct Life<T>{pending:Option<T>,origin:Option<(StreamId,Epoch,i64)>,sent:usize,end:bool}
impl<T> Life<T>{
 fn new()->Self{Self{pending:None,origin:None,sent:0,end:false}}
 fn ready(&self)->Result<bool>{if self.end{return Err(state("ProRes sealed"))}if self.pending.is_some(){return Ok(false)}if self.sent>=MAX_FRAMES{return Err(cap("ProRes frame cap"))}Ok(true)}
 fn time(&self,s:StreamId,e:Epoch,p:Option<Timestamp>,d:Option<Timestamp>)->Result<(StreamId,Epoch,i64)>{
  let p=p.ok_or_else(||no("ProRes requires PTS"))?;if p.base()!=clock()||d!=Some(Timestamp::new(1,clock())){return Err(no("ProRes exact 25fps clock"))}
  let id=self.origin.unwrap_or((s,e,p.ticks()));if id.0!=s||id.1!=e||id.2.checked_add(self.sent as i64)!=Some(p.ticks())||p.ticks().checked_add(1).is_none(){return Err(no("ProRes discontinuity requires reset"))}Ok(id)
 }
 fn commit(&mut self,out:T,id:(StreamId,Epoch,i64)){self.pending=Some(out);self.origin=Some(id);self.sent+=1}
 fn pull(&mut self)->Result<PullOutcome<T>>{Ok(match self.pending.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{if self.end{return Err(state("ProRes sealed"))}self.end=true;Ok(())}
}
struct E{shape:VideoShape,budget:MemoryBudget,life:Life<Packet>}
impl CodecBackend<Frame,Packet> for E{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if !self.life.ready()?{return Ok(SubmitStatus::NeedOutput)}let Frame::Video(v)=f else{return Err(no("ProRes CPU video"))};
  if v.presentation().is_some()||v.desc().color!=crate::video::color_for("prores")||!f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){return Err(no("ProRes frame annotations unsupported"))}
  let id=self.life.time(f.stream(),f.epoch(),f.pts(),f.duration())?;
  if MAX_PACKET>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("ProRes encoder packet quota"))}
  let raw=copy_tight(v,self.shape)?;let bytes=encode(self.shape,&raw)?;
  let p=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&bytes)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
  self.life.commit(p,id);Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{self.life.pull()}fn finish(&mut self)->Result<()>{self.life.finish()}fn discard(&mut self,_:Epoch)->Result<()>{self.life=Life::new();Ok(())}
}
struct D{shape:VideoShape,budget:MemoryBudget,life:Life<Frame>}
impl CodecBackend<Packet,Frame> for D{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if !self.life.ready()?{return Ok(SubmitStatus::NeedOutput)}
  if p.flags().corrupt||p.flags().discard||!p.flags().key||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("ProRes packet flags/annotations"))}
  let id=self.life.time(p.stream(),p.epoch(),p.pts(),p.duration())?;
  if self.shape.bytes()?>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("ProRes decode quota"))}
  let data=decode(self.shape,p.payload().as_slice())?;
  let f=canonical_frame(self.shape,"prores",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&data)?)?;
  self.life.commit(f,id);Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{self.life.pull()}fn finish(&mut self)->Result<()>{self.life.finish()}fn discard(&mut self,_:Epoch)->Result<()>{self.life=Life::new();Ok(())}
}
struct Native(MemoryBudget);
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let s=shape_for(c,Direction::Encode).ok_or_else(||no("ProRes encoder configuration"))?;Ok(Box::new(E{shape:s,budget:self.0.clone(),life:Life::new()}))}
}
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=shape_for(c,Direction::Decode).ok_or_else(||no("ProRes decoder configuration"))?;Ok(Box::new(D{shape:s,budget:self.0.clone(),life:Life::new()}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for (id,op,f) in [(ENC,Operation::Encode,Factory::Encode(Box::new(Native(budget.clone())))),(DEC,Operation::Decode,Factory::Decode(Box::new(Native(budget.clone()))))]{b.register(Capability::new(id.into(),"prores".into(),vec![],MediaKind::Video,op,Provider::NativeRust,"0.1.1".into(),0,Availability::DeclaredAvailable)?,f)?}Ok(())}
fn cfg(s:VideoShape,d:Direction)->Result<OpenConfig>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams,CodingHints};use fm_core::provider::BackendPolicy;use fm_core::stream::StreamOptions;
 OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"prores",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)
}
pub fn fixture(encode:bool,w:u32,h:u32,input:&[u8])->Result<Vec<u8>>{
 use fm_core::codec::{Encoder,Decoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format:PixelId::Yuva444p16Le};if !profile(s){return Err(no("ProRes 444 fixture shape"))}
 let budget=MemoryBudget::new(32*1024*1024);let cat=crate::catalog(&budget)?;let c=cfg(s,if encode{Direction::Encode}else{Direction::Decode})?;
 let chosen=cat.select(&c)?;if chosen.capability().id()!=if encode{ENC}else{DEC}{return Err(state("wrong ProRes provider"))}
 let t=Some(Timestamp::new(-5,clock()));let dur=Some(Timestamp::new(1,clock()));
 match chosen.open()?.instance{
  Instance::Encode(mut e) if encode=>{
   let f=canonical_frame(s,"prores",StreamId(0),Epoch(0),t,dur,SharedBytes::copy_from_slice(&budget,input)?)?;
   if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("ProRes encoder blocked"))}
   let PullOutcome::Item(p)=e.pull()? else{return Err(state("ProRes no packet"))};if p.pts()!=t||p.dts()!=t||p.duration()!=dur||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0)||!p.flags().key{return Err(state("ProRes encoded packet identity"))}
   if !matches!(e.pull()?,PullOutcome::NeedInput){return Err(state("ProRes unexpected packet count"))}e.finish()?;if !matches!(e.pull()?,PullOutcome::Eof){return Err(state("ProRes EOS"))}Ok(p.payload().as_slice().to_vec())
  },
  Instance::Decode(mut d) if !encode=>{
   if input.len()>MAX_PACKET{return Err(cap("ProRes fixture packet cap"))}
   let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,input)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
   if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("ProRes decode blocked"))}
   let PullOutcome::Item(f)=d.pull()? else{return Err(state("ProRes no frame"))};if f.pts()!=t||f.duration()!=dur||f.stream()!=StreamId(0)||f.epoch()!=Epoch(0){return Err(state("ProRes decoded identity"))}
   let Frame::Video(v)=f else{return Err(state("ProRes wrong frame type"))};let raw=copy_tight(&v,s)?;
   if !matches!(d.pull()?,PullOutcome::NeedInput){return Err(state("ProRes unexpected frame count"))}d.finish()?;if !matches!(d.pull()?,PullOutcome::Eof){return Err(state("ProRes EOS"))}Ok(raw)
  },_=>Err(state("ProRes incorrect factory instance"))
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_clock_and_reset(){
 let s=VideoShape{width:32,height:32,format:PixelId::Yuva444p16Le};let b=MemoryBudget::new(16*1024*1024);
 let mut e=E{shape:s,budget:b.clone(),life:Life::new()};let mut d=D{shape:s,budget:b.clone(),life:Life::new()};
 let raw=[0,128].repeat(s.bytes().unwrap()/2);
 let f=|i,ep|canonical_frame(s,"prores",StreamId(2),Epoch(ep),Some(Timestamp::new(i,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&raw).unwrap()).unwrap();
 assert!(matches!(e.submit(&f(-2,3)).unwrap(),SubmitStatus::Accepted));assert!(matches!(e.submit(&f(-1,3)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(p)=e.receive().unwrap()else{panic!("missing packet")};assert!(p.flags().key);
 assert!(e.submit(&f(0,3)).is_err());assert!(matches!(e.submit(&f(-1,3)).unwrap(),SubmitStatus::Accepted));
 assert!(matches!(d.submit(&p).unwrap(),SubmitStatus::Accepted));assert!(matches!(d.submit(&p).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Video(v))=d.receive().unwrap()else{panic!("missing frame")};assert_eq!(copy_tight(&v,s).unwrap(),raw);
 assert!(d.submit(&p).is_err());e.finish().unwrap();let PullOutcome::Item(p2)=e.receive().unwrap()else{panic!("missing packet")};
 assert!(matches!(d.submit(&p2).unwrap(),SubmitStatus::Accepted));d.finish().unwrap();assert!(matches!(d.receive().unwrap(),PullOutcome::Item(_)));assert!(matches!(d.receive().unwrap(),PullOutcome::Eof));
 assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));e.discard(Epoch(4)).unwrap();d.discard(Epoch(4)).unwrap();assert!(matches!(e.submit(&f(0,4)).unwrap(),SubmitStatus::Accepted));assert!(matches!(d.receive().unwrap(),PullOutcome::NeedInput));
 }
 #[test]fn malformed_extent_and_high_bits(){
 let s=VideoShape{width:32,height:32,format:PixelId::Yuva444p16Le};let raw=[0,128].repeat(s.bytes().unwrap()/2);
 let good=encode(s,&raw).unwrap();assert!(decode(s,&good[..good.len()-1]).is_err());let mut trailing=good.clone();trailing.push(0);assert!(decode(s,&trailing).is_err());assert!(encode(s,&raw[..raw.len()-1]).is_err());assert!(decode(VideoShape{width:64,..s},&good).is_err());
 }
}
