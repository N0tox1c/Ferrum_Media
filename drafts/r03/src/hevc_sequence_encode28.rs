//! Closed-GOP low-delay 8-bit HEVC encoder; scoped to the same fixed clock.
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
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&(16..=128).contains(&s.width)&&(16..=128).contains(&s.height)&&s.width%16==0&&s.height%16==0}

use fm_core::provider::EncodeFactory;
use fm_core::session::EncodeBackend;
use oxideav_h265::encoder::inter::{LowDelayPEncoder,YuvFrame};
const ENC_ID:&str="oxideav-h265.hevc.sequence.encode";
const GOP:usize=8;
fn internal(m:&'static str)->MediaError{MediaError::new(ErrorKind::Internal,m)}
fn shape_for(c:&OpenConfig)->Option<VideoShape>{
    let s=c.stream();
    if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||
       s.codec_name()!="hevc"||s.time_base()!=Some(clock())||s.extradata().is_some()||s.codec_tag().is_some()||
       !s.metadata().is_empty()||!s.side_data().is_empty(){return None}
    let p=s.params()?;if p.coding!=Default::default(){return None}
    let MediaParams::Video(v)=&p.media else{return None};
    if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
    let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
    (shape.format==PixelId::Yuv420p8&&profile(shape)).then_some(shape)
}

fn context(s:VideoShape,_:&MemoryBudget)->Result<LowDelayPEncoder>{
 LowDelayPEncoder::new(s.width as usize,s.height as usize,12,GOP).map(|e|e.with_refs(1).with_frame_rate(25,1)).map_err(|_|internal("HEVC GOP initialization"))
}
fn preflight(s:VideoShape,b:&MemoryBudget)->Result<()>{if s.bytes()?+MAX_PACKET>b.limit().saturating_sub(b.used()){return Err(limit("HEVC encoder input/output quota"))}Ok(())}
struct Native(MemoryBudget);
struct Session{
    shape:VideoShape,budget:MemoryBudget,enc:LowDelayPEncoder,pending:Option<Packet>,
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
        Ok(Box::new(Session::new(shape_for(c).ok_or_else(||unsupported("unsupported HEVC sequence configuration"))?,self.0.clone())?))
    }
}
impl CodecBackend<Frame,Packet> for Session{
    fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
        if self.failed||self.ended{return Err(state("HEVC sequence sealed or failed"))}
        if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
        if self.sent>=MAX_FRAMES{return Err(limit("HEVC sequence frame cap"))}
        let Frame::Video(v)=f else{return Err(unsupported("HEVC sequence requires CPU video"))};
        if v.presentation().is_some()||v.desc().color!=crate::video::color_for("hevc")||
           !f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){
            return Err(unsupported("HEVC sequence cannot signal frame attributes"))
        }
        let pts=f.pts().ok_or_else(||unsupported("HEVC sequence requires known PTS"))?;
        if pts.base()!=clock()||f.duration()!=Some(Timestamp::new(1,clock())){
            return Err(unsupported("HEVC sequence requires exact 25fps packet clock"))
        }
        let identity=self.origin.unwrap_or((f.stream(),f.epoch(),pts.ticks()));
        let wanted=identity.2.checked_add(self.sent as i64).ok_or_else(||limit("HEVC sequence PTS overflow"))?;
        if identity.0!=f.stream()||identity.1!=f.epoch()||pts.ticks()!=wanted{
            return Err(unsupported("HEVC sequence timestamp/identity discontinuity requires reset"))
        }
        wanted.checked_add(1).ok_or_else(||limit("HEVC sequence duration endpoint overflow"))?;
        preflight(self.shape,&self.budget)?;
        let raw=copy_tight(v,self.shape)?;
        let (w,h)=(self.shape.width as usize,self.shape.height as usize);
        let (y,uv)=raw.split_at(w*h);let(u,v)=uv.split_at(w*h/4);

        self.failed=true;
        let got=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||->Result<_>{
        self.enc.encode_frame(&YuvFrame{y,cb:u,cr:v}).map_err(|_|internal("HEVC encoding failed"))
        })).map_err(|_|internal("HEVC encode panic"))??;
        let bytes=got.au;
        if bytes.len()<6||bytes.len()>MAX_PACKET||!bytes.starts_with(&[0,0,0,1])&&!bytes.starts_with(&[0,0,1]){return Err(internal("HEVC invalid packet extent/tag"))}
        let key=got.keyframe;
        if key!=(self.sent%GOP==0){return Err(internal("HEVC GOP mismatch"))}
        let packet=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&bytes)?,
            PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(Timestamp::new(1,clock())),
              flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
        self.pending=Some(packet);self.origin=Some(identity);self.sent+=1;self.failed=false;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{
        if self.failed{return Err(state("HEVC sequence failed; reset required"))}
        Ok(match self.pending.take(){Some(p)=>PullOutcome::Item(p),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})
    }
    fn finish(&mut self)->Result<()>{
        if self.ended||self.failed{return Err(state("HEVC sequence sealed or failed"))}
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
    b.register(Capability::new(ENC_ID.into(),"hevc".into(),vec![],MediaKind::Video,Operation::Encode,
        Provider::NativeRust,"0.0.15".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;
    Ok(())
}
fn fixture_config(s:VideoShape,rate:Option<FrameRate>)->Result<OpenConfig>{
    use fm_core::params::{CodecParams,CodedSize,VideoParams};
    use fm_core::provider::BackendPolicy;
    use fm_core::stream::StreamOptions;
    OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"hevc",StreamOptions{
        time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{
            coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:rate}),coding:Default::default()}),..Default::default()})?,
            Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)
}
pub fn fixture_encode(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
    use fm_core::codec::{Encoder,PushOutcome};
    use fm_core::provider::Instance;
    let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};
    if !profile(s)||!(1..=MAX_FRAMES).contains(&count){return Err(unsupported("HEVC sequence fixture shape/count"))}
    let extent=s.bytes()?;
    if extent.checked_mul(count)!=Some(input.len()){return Err(unsupported("HEVC sequence fixture raw extent"))}
    let budget=MemoryBudget::new(16*1024*1024);
    let cat=crate::catalog(&budget)?;let c=fixture_config(s,FrameRate::new(25,1).ok())?;
    let selected=cat.select(&c)?;if selected.capability().id()!=ENC_ID{return Err(internal("wrong HEVC encoder"))} let Instance::Encode(mut enc)=selected.open()?.instance else{return Err(internal("HEVC sequence encoder missing"))};
    let mut out=Vec::new();
    for (i,pixels) in input.chunks_exact(extent).enumerate(){
        let pts=Timestamp::new(i as i64,clock());
        let f=crate::video::canonical_frame(s,"hevc",StreamId(0),Epoch(0),Some(pts),Some(Timestamp::new(1,clock())),
            SharedBytes::copy_from_slice(&budget,pixels)?)?;
        if !matches!(enc.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(internal("HEVC sequence input unexpectedly blocked"))}
        let PullOutcome::Item(p)=enc.pull()? else{return Err(internal("HEVC sequence missing immediate AU"))};
        if p.pts()!=Some(pts)||p.dts()!=Some(pts)||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().key!=(i%GOP==0){
            return Err(internal("HEVC sequence packet timing/flags mismatch"))
        }
        if out.len().checked_add(p.payload().len()).map_or(true,|n|n>MAX_FRAMES*MAX_PACKET){return Err(limit("HEVC sequence output extent cap"))}
        out.try_reserve(4+p.payload().len()).map_err(|_|limit("HEVC sequence fixture output allocation"))?;
        out.extend_from_slice(&(p.payload().len() as u32).to_be_bytes());out.extend_from_slice(p.payload().as_slice());
        if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(internal("HEVC sequence unexpected output count"))}
    }
    enc.finish()?;
    if !matches!(enc.pull()?,PullOutcome::Eof){return Err(internal("HEVC sequence unexpected flush data"))}
    Ok(out)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn s()->VideoShape{VideoShape{width:16,height:16,format:PixelId::Yuv420p8}}
 #[test]fn encoder_backpressure_and_reset(){
 let b=MemoryBudget::new(4*1024*1024);let mut e=Session::new(s(),b.clone()).unwrap();
 let make=|i:i64,ep:u64|canonical_frame(s(),"hevc",StreamId(2),Epoch(ep),Some(Timestamp::new(i,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&[128u8;384]).unwrap()).unwrap();
 e.submit(&make(-2,3)).unwrap();assert!(matches!(e.submit(&make(-1,3)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(p.flags().key);
 assert!(e.submit(&make(0,3)).is_err());e.submit(&make(-1,3)).unwrap();e.finish().unwrap();
 let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(!p.flags().key);assert_eq!(p.pts().unwrap().ticks(),-1);
 assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));e.discard(Epoch(4)).unwrap();
 e.submit(&make(0,4)).unwrap();let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(p.flags().key);
 }
 #[test]fn actual_catalog_roundtrip_closed_gop(){
 let n=9;let pixels:Vec<_>=(0..384*n).map(|i|(16+(i%16+i/384)%60)as u8).collect();
 let stream=fixture_encode(16,16,n,&pixels).unwrap();let mut tail=&stream[..];
 for _ in 0..n{let len=u32::from_be_bytes(tail[..4].try_into().unwrap())as usize;let data=&tail[4..4+len];
 assert!(data.starts_with(&[0,0,0,1])||data.starts_with(&[0,0,1]));tail=&tail[4+len..];}
 assert!(tail.is_empty());
 }
}
