//! Closed-GOP low-delay MPEG-4 Part 2 I/P encoder; scoped to the same fixed clock.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend};
pub const MAX_FRAMES:usize=32;
const MAX_PACKET:usize=512*1024;
fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&(32..=256).contains(&s.width)&&(32..=256).contains(&s.height)&&s.width%16==0&&s.height%16==0}

use fm_core::provider::EncodeFactory;
use fm_core::session::EncodeBackend;
use oxideav_mpeg4video::{decoder::Mpeg4VideoDecoder, compat::DecodeOptions, framestore::DecodedFrame, VopCodingType};
use oxideav_mpeg4video::ivop_encode::{EncoderConfig,FrameView,write_configuration_headers,encode_i_vop};
use oxideav_mpeg4video::pvop_encode::encode_p_vop;
use crate::mpeg4_parser25::IpHeader;
const ENC_ID:&str="oxideav-mpeg4video.mpeg4.ip.encode";
const GOP:usize=8;
const QP:u32=3;
const PROFILE:&str="closed-gop8";
fn internal(m:&'static str)->MediaError{MediaError::new(ErrorKind::Internal,m)}
fn shape_for(c:&OpenConfig)->Option<VideoShape>{
    let s=c.stream();
    if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||
       s.codec_name()!="mpeg4"||s.time_base()!=Some(clock())||s.extradata().is_some()||s.codec_tag().is_some()||
       !s.metadata().is_empty()||!s.side_data().is_empty(){return None}
    let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(fm_core::params::ProfileId::Named(x)) if x==PROFILE){return None}
    let MediaParams::Video(v)=&p.media else{return None};
    if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
    let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
    (shape.format==PixelId::Yuv420p8&&profile(shape)).then_some(shape)
}

// Closed-loop reference comes from reconstructing the exact emitted VOP
// with ecosystem-compatible syntax. No original-source frame is used for
// inter prediction. The decoder owns at most two anchors; the adapter owns
// one additional reconstructed reference; all are fixed geometry.
struct EncoderState {
 cfg:EncoderConfig,headers:Vec<u8>,dec:Mpeg4VideoDecoder,reference:Option<DecodedFrame>,parsed:IpHeader
}
impl EncoderState{
 fn new(s:VideoShape)->Result<Self>{
  let cfg=EncoderConfig{width:s.width as u16,height:s.height as u16,time_increment_resolution:25,ac_prediction:false,..Default::default()};
  let headers=write_configuration_headers(&cfg);
  let mut dec=Mpeg4VideoDecoder::with_options(DecodeOptions::ecosystem());
  if !dec.decode(&headers).map_err(|_|internal("MPEG4 config"))?.is_empty()||dec.vol().is_none(){return Err(internal("MPEG4 configuration output"))}
  Ok(Self{cfg,headers,dec,reference:None,parsed:IpHeader::default()})
 }
 fn encode(&mut self,view:&FrameView<'_>,index:usize)->Result<Vec<u8>>{
  let key=index%GOP==0;let modulo=u32::from(index>0&&index%25==0);let increment=(index%25)as u16;
  let vol=self.dec.vol().ok_or_else(||internal("MPEG4 VOL missing"))?;
  let unit=if key{encode_i_vop(vol,&self.cfg,view,modulo,increment,QP).0}else{
   encode_p_vop(vol,&self.cfg,view,self.reference.as_ref().ok_or_else(||internal("MPEG4 missing reference"))?,modulo,increment,QP).0
  };
  let mut bytes=if key{self.headers.clone()}else{Vec::new()};bytes.extend_from_slice(&unit);
  if bytes.len()>MAX_PACKET{return Err(limit("MPEG4 coded extent"))}
  let (w,h,parsed_key)=self.parsed.picture(&bytes)?;
  if usize::from(w)!=view.width||usize::from(h)!=view.height||parsed_key!=key{return Err(internal("MPEG4 VOP type/geometry"))}
  let mut recon=self.dec.decode_with_pts(&unit,Some(index as i64)).map_err(|_|internal("MPEG4 self-reconstruction"))?;
  recon.extend(self.dec.flush());
  if recon.len()!=1{return Err(internal("MPEG4 reconstructed output count"))}
  let f=recon.pop().unwrap();
  if (f.width(),f.height())!=(view.width,view.height)||f.coding_type()!=if key{VopCodingType::I}else{VopCodingType::P}||f.pts()!=Some(index as i64)||f.pts_ticks()!=Some(index as i64){return Err(internal("MPEG4 self-reconstruction clock/geometry"))}
  self.reference=Some(f);Ok(bytes)
 }
}
fn context(s:VideoShape,_:&MemoryBudget)->Result<EncoderState>{EncoderState::new(s)}
fn preflight(s:VideoShape,b:&MemoryBudget)->Result<()>{if s.bytes()?+MAX_PACKET>b.limit().saturating_sub(b.used()){return Err(limit("MPEG4 encoder input/output quota"))}Ok(())}
struct Native(MemoryBudget);
struct Session{
    shape:VideoShape,budget:MemoryBudget,enc:EncoderState,pending:Option<Packet>,
    origin:Option<(StreamId,Epoch,i64)>,sent:usize,ended:bool,failed:bool,
}
impl Session{
    fn new(shape:VideoShape,budget:MemoryBudget)->Result<Self>{
        Ok(Self{shape,enc:context(shape,&budget)?,budget,pending:None,origin:None,sent:0,ended:false,failed:false})
    }
}
impl EncodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{
        Ok(Box::new(Session::new(shape_for(c).ok_or_else(||unsupported("unsupported MPEG4 sequence configuration"))?,self.0.clone())?))
    }
}
impl CodecBackend<Frame,Packet> for Session{
    fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
        if self.failed||self.ended{return Err(state("MPEG4 sequence sealed or failed"))}
        if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
        if self.sent>=MAX_FRAMES{return Err(limit("MPEG4 sequence frame cap"))}
        let Frame::Video(v)=f else{return Err(unsupported("MPEG4 sequence requires CPU video"))};
        if v.presentation().is_some()||v.desc().color!=crate::video::color_for("mpeg4")||
           !f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){
            return Err(unsupported("MPEG4 sequence cannot signal frame attributes"))
        }
        let pts=f.pts().ok_or_else(||unsupported("MPEG4 sequence requires known PTS"))?;
        if pts.base()!=clock()||f.duration()!=Some(Timestamp::new(1,clock())){
            return Err(unsupported("MPEG4 sequence requires exact 25fps packet clock"))
        }
        let identity=self.origin.unwrap_or((f.stream(),f.epoch(),pts.ticks()));
        let wanted=identity.2.checked_add(self.sent as i64).ok_or_else(||limit("MPEG4 sequence PTS overflow"))?;
        if identity.0!=f.stream()||identity.1!=f.epoch()||pts.ticks()!=wanted{
            return Err(unsupported("MPEG4 sequence timestamp/identity discontinuity requires reset"))
        }
        wanted.checked_add(1).ok_or_else(||limit("MPEG4 sequence duration endpoint overflow"))?;
        preflight(self.shape,&self.budget)?;
        let raw=copy_tight(v,self.shape)?;
        let (w,h)=(self.shape.width as usize,self.shape.height as usize);
        let (y,uv)=raw.split_at(w*h);let(u,v)=uv.split_at(w*h/4);

        self.failed=true;
        let bytes=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.enc.encode(&FrameView{y,cb:u,cr:v,width:w,height:h},self.sent)))
           .map_err(|_|internal("MPEG4 encode panic"))??;
        if bytes.is_empty()||bytes.len()>MAX_PACKET{return Err(internal("MPEG4 packet extent"))}
        let key=self.sent%GOP==0;
        let packet=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&bytes)?,
            PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(Timestamp::new(1,clock())),
              flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
        self.pending=Some(packet);self.origin=Some(identity);self.sent+=1;self.failed=false;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{
        if self.failed{return Err(state("MPEG4 sequence failed; reset required"))}
        Ok(match self.pending.take(){Some(p)=>PullOutcome::Item(p),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})
    }
    fn finish(&mut self)->Result<()>{
        if self.ended||self.failed{return Err(state("MPEG4 sequence sealed or failed"))}
        self.failed=true;

        // Direct API emits one packet per submitted frame.
        self.ended=true;self.failed=false;Ok(())
    }
    fn discard(&mut self,_:Epoch)->Result<()>{
        self.pending=None;
        self.enc=context(self.shape,&self.budget)?;
        self.origin=None;self.sent=0;self.ended=false;self.failed=false;Ok(())
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new(ENC_ID.into(),"mpeg4".into(),vec![],MediaKind::Video,Operation::Encode,
        Provider::NativeRust,"0.1.8".into(),1,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;
    Ok(())
}
fn fixture_config(s:VideoShape,rate:Option<FrameRate>)->Result<OpenConfig>{
    use fm_core::params::{CodecParams,CodedSize,VideoParams};
    use fm_core::provider::BackendPolicy;
    use fm_core::stream::StreamOptions;
    OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"mpeg4",StreamOptions{
        time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{
            coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:rate}),coding:fm_core::params::CodingHints{profile:Some(fm_core::params::ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,
            Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)
}
pub fn fixture_encode(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
    use fm_core::codec::{Encoder,PushOutcome};
    use fm_core::provider::Instance;
    let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};
    if !profile(s)||!(1..=MAX_FRAMES).contains(&count){return Err(unsupported("MPEG4 sequence fixture shape/count"))}
    let extent=s.bytes()?;
    if extent.checked_mul(count)!=Some(input.len()){return Err(unsupported("MPEG4 sequence fixture raw extent"))}
    let budget=MemoryBudget::new(16*1024*1024);
    let cat=crate::catalog(&budget)?;let c=fixture_config(s,FrameRate::new(25,1).ok())?;
    let selected=cat.select(&c)?;if selected.capability().id()!=ENC_ID{return Err(internal("wrong MPEG4 encoder"))} let Instance::Encode(mut enc)=selected.open()?.instance else{return Err(internal("MPEG4 sequence encoder missing"))};
    let mut out=Vec::new();
    for (i,pixels) in input.chunks_exact(extent).enumerate(){
        let pts=Timestamp::new(i as i64-5,clock());
        let f=crate::video::canonical_frame(s,"mpeg4",StreamId(0),Epoch(0),Some(pts),Some(Timestamp::new(1,clock())),
            SharedBytes::copy_from_slice(&budget,pixels)?)?;
        if !matches!(enc.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(internal("MPEG4 sequence input unexpectedly blocked"))}
        let PullOutcome::Item(p)=enc.pull()? else{return Err(internal("MPEG4 sequence missing immediate AU"))};
        if p.pts()!=Some(pts)||p.dts()!=Some(pts)||p.duration()!=Some(Timestamp::new(1,clock()))||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0)||p.flags().key!=(i%GOP==0){
            return Err(internal("MPEG4 sequence packet timing/flags mismatch"))
        }
        if out.len().checked_add(p.payload().len()).map_or(true,|n|n>MAX_FRAMES*MAX_PACKET){return Err(limit("MPEG4 sequence output extent cap"))}
        out.try_reserve(4+p.payload().len()).map_err(|_|limit("MPEG4 sequence fixture output allocation"))?;
        out.extend_from_slice(&(p.payload().len() as u32).to_be_bytes());out.extend_from_slice(p.payload().as_slice());
        if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(internal("MPEG4 sequence unexpected output count"))}
    }
    enc.finish()?;
    if !matches!(enc.pull()?,PullOutcome::Eof){return Err(internal("MPEG4 sequence unexpected flush data"))}
    Ok(out)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn s()->VideoShape{VideoShape{width:32,height:32,format:PixelId::Yuv420p8}}
 #[test]fn encoder_backpressure_and_reset(){
 let b=MemoryBudget::new(4*1024*1024);let mut e=Session::new(s(),b.clone()).unwrap();
 let make=|i:i64,ep:u64|canonical_frame(s(),"mpeg4",StreamId(2),Epoch(ep),Some(Timestamp::new(i,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&[128u8;1536]).unwrap()).unwrap();
 e.submit(&make(-2,3)).unwrap();assert!(matches!(e.submit(&make(-1,3)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(p.flags().key);
 assert!(e.submit(&make(0,3)).is_err());e.submit(&make(-1,3)).unwrap();e.finish().unwrap();
 let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(!p.flags().key);assert_eq!(p.pts().unwrap().ticks(),-1);
 assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));e.discard(Epoch(4)).unwrap();
 e.submit(&make(0,4)).unwrap();let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(p.flags().key);
 }
 #[test]fn actual_predicted_macroblock_uses_reconstruction(){
 let shape=VideoShape{width:32,height:32,format:PixelId::Yuv420p8};
 let mut state=EncoderState::new(shape).unwrap();
 let y:Vec<u8>=(0..1024).map(|i|32+(i%32*3+i/32*2)as u8).collect();let uv=vec![128;256];
 let view=FrameView{y:&y,cb:&uv,cr:&uv,width:32,height:32};
 state.encode(&view,0).unwrap();
 let reference=state.reference.as_ref().unwrap();
 let (p,stats)=encode_p_vop(state.dec.vol().unwrap(),&state.cfg,&view,reference,0,1,QP);
 assert!(stats.skipped+stats.inter>0,"at least one macroblock predicts from a reconstructed anchor");
 let q=state.encode(&view,1).unwrap();
 assert_eq!(p,q,"session follows persistent reconstructed-reference path");
 }
 #[test]fn actual_catalog_roundtrip_closed_gop(){
 let n=29;let pixels:Vec<_>=(0..1536*n).map(|i|(16+(i%32+i/1536)%60)as u8).collect();
 let stream=fixture_encode(32,32,n,&pixels).unwrap();let mut tail=&stream[..];let mut records=Vec::new();let mut parse=IpHeader::default();
 for i in 0..n{let len=u32::from_be_bytes(tail[..4].try_into().unwrap())as usize;let data=&tail[4..4+len];
 assert_eq!(parse.picture(data).unwrap().2,i%GOP==0);records.extend_from_slice(&(i as i64-5).to_le_bytes());records.extend_from_slice(&(len as u32).to_le_bytes());records.extend_from_slice(data);tail=&tail[4+len..];}
 assert!(tail.is_empty());let seen=crate::mpeg4_ip28::fixture(32,32,&records).unwrap();
 assert_eq!(seen.len(),pixels.len());assert!(seen.iter().zip(pixels).all(|(a,b)|a.abs_diff(b)<=20));
 }
}
