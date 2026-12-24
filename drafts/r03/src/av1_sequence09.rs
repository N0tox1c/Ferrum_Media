//! Bounded fixed-rate, low-delay AV1 sequence encoder using pinned rav1e.
//! A separate profile from the R03 still-picture provider. No B-frame/VFR,
//! rate-control, arbitrary duration or unbounded streaming claim.
use std::collections::VecDeque;
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags, PacketHeader};
use fm_core::params::{FrameRate,MediaParams};
use fm_core::provider::{CatalogBuilder, Direction, EncodeFactory, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, EncodeBackend};
use rav1e::prelude::{Config, Context, EncoderConfig, EncoderStatus, FrameType, PixelRange, Rational};
use crate::video::{copy_tight,VideoShape};

pub const MAX_FRAMES:usize=32;
const MAX_PACKET:usize=2*1024*1024;
fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn internal(m:&'static str)->MediaError{MediaError::new(ErrorKind::Internal,m)}
fn clock()->TimeBase{TimeBase::new(1,25).expect("constant positive rate")}
// Odd-height chroma inter-frame output from rav1e has independently observed
// excessive edge distortion. Retain the previous even chroma sequence
// constraint; monochrome and independent still encoders are separate profiles.
fn profile(s:VideoShape)->bool{matches!(s.format,PixelId::Yuv420p8|PixelId::Yuv420p10Le|PixelId::Yuv444p8|PixelId::Gray8|PixelId::Gray10Le|PixelId::Gray12Le|PixelId::Yuv422p10Le|PixelId::Yuv420p12Le|PixelId::Yuv444p12Le)&&(16..=320).contains(&s.width)&&(16..=240).contains(&s.height)&&(crate::av1_encode::monochrome(s)||(s.width%2==0&&s.height%2==0))}
fn shape_for(cfg:&OpenConfig)->Option<VideoShape>{
    let s=cfg.stream();
    if cfg.direction()!=Direction::Encode||cfg.threads()!=1||cfg.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="av1"||s.time_base()!=Some(clock())||
        s.extradata().is_some()||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None;}
    let p=s.params()?;if p.coding!=Default::default(){return None;}
    let MediaParams::Video(v)=&p.media else{return None;};
    if v.nominal_fps!=FrameRate::new(25,1).ok(){return None;}
    let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
    profile(shape).then_some(shape)
}
fn context<T:rav1e::Pixel>(shape:VideoShape)->Result<Context<T>>{
    if !profile(shape){return Err(unsupported("AV1 sequence shape outside profile"));}
    let mut enc=EncoderConfig::with_speed_preset(10);
    enc.width=shape.width as usize;enc.height=shape.height as usize;
    enc.bit_depth=crate::av1_encode::bit_depth(shape);enc.chroma_sampling=crate::av1_encode::sampling(shape);enc.pixel_range=PixelRange::Limited;
    enc.still_picture=false;enc.enable_timing_info=true;enc.time_base=Rational::new(1,25);
    enc.low_latency=true;enc.min_key_frame_interval=8;enc.max_key_frame_interval=8;
    enc.quantizer=48;enc.bitrate=0;
    Config::new().with_encoder_config(enc).with_threads(1).new_context().map_err(|_|internal("rav1e rejected AV1 sequence config"))
}
#[derive(Clone,Copy)]
struct Meta{stream:StreamId,epoch:Epoch,pts:Timestamp,duration:Timestamp}
struct SequenceFactory(MemoryBudget);
struct SequenceEncoder<T:rav1e::Pixel>{shape:VideoShape,budget:MemoryBudget,ctx:Context<T>,queued:VecDeque<Meta>,sent:usize,returned:usize,next_pts:Option<i64>,draining:bool,ended:bool}
impl<T:rav1e::Pixel> SequenceEncoder<T>{
    fn new(shape:VideoShape,budget:MemoryBudget)->Result<Self>{Ok(Self{shape,budget,ctx:context(shape)?,queued:VecDeque::new(),sent:0,returned:0,next_pts:None,draining:false,ended:false})}
}
impl EncodeFactory for SequenceFactory{
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{Ok(if shape_for(cfg).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,cfg:&OpenConfig)->Result<Box<EncodeBackend>>{
        let shape=shape_for(cfg).ok_or_else(||unsupported("unsupported AV1 sequence configuration"))?;
        if crate::av1_encode::bit_depth(shape)>8{
            Ok(Box::new(SequenceEncoder::<u16>::new(shape,self.0.clone())?))
        }else{Ok(Box::new(SequenceEncoder::<u8>::new(shape,self.0.clone())?))}
    }
}
impl<T:rav1e::Pixel> CodecBackend<Frame,Packet> for SequenceEncoder<T>{
    fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
        if self.draining||self.ended{return Err(MediaError::new(ErrorKind::InvalidState,"AV1 sequence already sealed"));}
        // This profile deliberately limits total frames/epoch, not just queue size.
        if self.sent>=MAX_FRAMES{return Err(limit("AV1 sequence frame-count limit"));}
        let Frame::Video(video)=frame else{return Err(unsupported("AV1 sequence requires CPU video"));};
        if video.presentation().is_some()||video.desc().color!=crate::av1_encode::color()||
            !frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(unsupported("AV1 sequence cannot signal frame attributes"));}
        let pts=frame.pts().ok_or_else(||unsupported("AV1 sequence requires known PTS"))?;
        let duration=frame.duration().ok_or_else(||unsupported("AV1 sequence requires known duration"))?;
        if pts.base()!=clock()||duration!=Timestamp::new(1,clock())||self.next_pts.is_some_and(|x|x!=pts.ticks()){
            return Err(unsupported("AV1 sequence requires contiguous 25 fps timestamps"));
        }
        let next=pts.ticks().checked_add(1).ok_or(limit("AV1 sequence time overflow"))?;
        self.queued.try_reserve(1).map_err(|_|limit("AV1 sequence metadata allocation"))?;
        let raw=copy_tight(video,self.shape)?;
        let lane=crate::av1_encode::component_bytes(self.shape,&raw)?;
        let w=self.shape.width as usize;let h=self.shape.height as usize;
        let mut f=self.ctx.new_frame();
        if crate::av1_encode::monochrome(self.shape){f.planes[0].copy_from_raw_u8(&raw,w*lane,lane);}else{
        let (cw,ch)=crate::av1_encode::chroma_extent(self.shape);
        let (y,uv)=raw.split_at(w*h*lane);let(u,v)=uv.split_at(cw*ch*lane);
        for (plane,(src,stride)) in f.planes.iter_mut().zip([(y,w),(u,cw),(v,cw)]){
            plane.copy_from_raw_u8(src,stride*lane,lane);
        }
        }
        self.ctx.send_frame(f).map_err(|_|internal("rav1e rejected AV1 sequence input"))?;
        self.queued.push_back(Meta{stream:frame.stream(),epoch:frame.epoch(),pts,duration});
        self.next_pts=Some(next);self.sent+=1;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{
        if self.ended{return Ok(PullOutcome::Eof);}
        for _ in 0..64{
            match self.ctx.receive_packet(){
                Ok(p)=>{
                    let m=*self.queued.front().ok_or_else(||internal("AV1 sequence output without input"))?;
                    if p.input_frameno!=self.returned as u64||p.data.is_empty()||
                        !matches!(p.frame_type,FrameType::KEY|FrameType::INTER)||
                        (self.returned==0&&p.frame_type!=FrameType::KEY){return Err(internal("AV1 sequence unexpected order or frame type"));}
                    if p.data.len()>MAX_PACKET{return Err(limit("AV1 sequence packet cap"));}
                    let pkt=Packet::new(m.stream,m.epoch,SharedBytes::copy_from_slice(&self.budget,&p.data)?,
                      PacketHeader{pts:Some(m.pts),dts:Some(m.pts),duration:Some(m.duration),flags:PacketFlags{key:p.frame_type==FrameType::KEY,..Default::default()},..Default::default()},Default::default())?;
                    self.queued.pop_front();self.returned+=1;
                    return Ok(PullOutcome::Item(pkt));
                }
                Err(EncoderStatus::Encoded)=>(),
                Err(EncoderStatus::NeedMoreData) if !self.draining=>return Ok(PullOutcome::NeedInput),
                Err(EncoderStatus::LimitReached) if self.draining&&self.queued.is_empty()&&self.returned==self.sent=>{self.ended=true;return Ok(PullOutcome::Eof);}
                _=>return Err(internal("AV1 sequence unexpected receive state")),
            }
        }
        Err(internal("AV1 sequence receive progress bound"))
    }
    fn finish(&mut self)->Result<()>{
        if self.draining{return Err(MediaError::new(ErrorKind::InvalidState,"AV1 sequence already sealed"));}
        self.ctx.send_frame(None).map_err(|_|internal("rav1e rejected sequence drain"))?;self.draining=true;Ok(())
    }
    fn discard(&mut self,_next:Epoch)->Result<()>{
        self.ctx=context(self.shape)?;self.queued.clear();self.sent=0;self.returned=0;self.next_pts=None;self.draining=false;self.ended=false;Ok(())
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new("rav1e.av1.sequence.encode".into(),"av1".into(),vec![],MediaKind::Video,Operation::Encode,
        Provider::NativeRust,"0.8.1".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(SequenceFactory(budget.clone()))))?;
    Ok(())
}
#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::{codec::{Encoder,PushOutcome},params::{CodecParams,CodedSize,VideoParams},provider::{BackendPolicy,Instance},stream::StreamOptions};
    fn shape()->VideoShape{VideoShape{width:32,height:32,format:PixelId::Yuv420p8}}
    fn cfg(rate:Option<FrameRate>)->OpenConfig{
        OpenConfig::new(fm_core::StreamDesc::new(StreamId(1),Epoch(2),MediaKind::Video,"av1",StreamOptions{
            time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:32,height:32}),pixel_id:Some(PixelId::Yuv420p8),nominal_fps:rate}),coding:Default::default()}),..Default::default()}).unwrap(),Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap()
    }
    fn frame(b:&MemoryBudget,epoch:Epoch,t:i64)->Frame{
        let s=shape();let data:Vec<u8>=(0..s.bytes().unwrap()).map(|i|(16+(i+t.rem_euclid(5) as usize)%200)as u8).collect();
        crate::video::canonical_frame(s,"av1",StreamId(1),epoch,Some(Timestamp::new(t,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(b,&data).unwrap()).unwrap()
    }
    #[test]fn separate_negotiation_and_ordered_drain(){
        let b=MemoryBudget::new(1024*1024);
        let c=crate::catalog(&b).unwrap();
        let seq=cfg(FrameRate::new(25,1).ok());let still=cfg(None);
        assert!(shape_for(&seq).is_some()&&shape_for(&still).is_none());
        let Instance::Encode(mut e)=c.select(&seq).unwrap().open().unwrap().instance else{panic!()};
        let mut out=Vec::new();
        for t in -2..8{
            assert!(matches!(e.push(frame(&b,Epoch(2),t)).unwrap(),PushOutcome::Accepted));
            loop{match e.pull().unwrap(){PullOutcome::Item(p)=>out.push(p),PullOutcome::NeedInput=>break,_=>panic!()}}
        }
        e.finish().unwrap();
        loop{match e.pull().unwrap(){PullOutcome::Item(p)=>out.push(p),PullOutcome::Eof=>break,_=>panic!()}}
        assert_eq!(out.len(),10);assert!(out[0].flags().key);assert!(out.iter().any(|p|!p.flags().key));
        for(i,p)in out.iter().enumerate(){assert_eq!(p.pts().unwrap().ticks(),i as i64-2);assert_eq!(p.pts(),p.dts());}
        e.reset(Epoch(3)).unwrap();assert!(matches!(e.push(frame(&b,Epoch(3),123)).unwrap(),PushOutcome::Accepted));e.finish().unwrap();
        let PullOutcome::Item(p)=e.pull().unwrap()else{panic!()};assert!(p.flags().key&&p.epoch()==Epoch(3));assert!(matches!(e.pull().unwrap(),PullOutcome::Eof));
    }
    #[test]fn empty_epoch_drains_and_resets(){
        let b=MemoryBudget::new(1024*1024);let mut e=SequenceEncoder::<u8>::new(shape(),b.clone()).unwrap();
        assert!(matches!(e.receive().unwrap(),PullOutcome::NeedInput));e.finish().unwrap();
        assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));
        e.discard(Epoch(4)).unwrap();assert!(matches!(e.receive().unwrap(),PullOutcome::NeedInput));
    }
    #[test]fn rejects_discontinuous_timing_and_epoch_cap(){
        let b=MemoryBudget::new(1024*1024);let mut e=SequenceEncoder::<u8>::new(shape(),b.clone()).unwrap();
        e.submit(&frame(&b,Epoch(1),0)).unwrap();
        assert_eq!(e.submit(&frame(&b,Epoch(1),2)).unwrap_err().kind,ErrorKind::Unsupported);
        e.submit(&frame(&b,Epoch(1),1)).unwrap();
        for t in 2..MAX_FRAMES{e.submit(&frame(&b,Epoch(1),t as i64)).unwrap();}
        assert_eq!(e.submit(&frame(&b,Epoch(1),MAX_FRAMES as i64)).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
}
