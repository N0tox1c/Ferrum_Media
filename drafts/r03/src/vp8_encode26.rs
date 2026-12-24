//! Native independent VP8 shown keyframe encoder, no inter-frame state/rate
//! control or container output. oxideav-vp8 0.2.7 stable scalar direct API;
//! default features off, no external codec or framework dependencies.
//! Negotiated tightly-packed 8-bit I420 limited-range BT.601 only.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind,MediaError,Result};
use oxideav_vp8::{encode_keyframe,I420Frame,KeyframeParams};
const MAX_PACKET:usize=512*1024;
const QINDEX:u8=8;
fn invalid(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn internal(s:&'static str)->MediaError{MediaError::new(ErrorKind::Internal,s)}
pub fn supported(shape:VideoShape)->bool{
    shape.format==PixelId::Yuv420p8&&(16..=320).contains(&shape.width)&&(16..=240).contains(&shape.height)&&shape.bytes().is_ok()
}
pub fn encode(shape:VideoShape,input:&[u8])->Result<Vec<u8>>{
    if !supported(shape){return Err(unsupported("VP8 keyframe encoder negotiated shape"))}
    if input.len()!=shape.bytes()?{return Err(invalid("VP8 keyframe encoder input extent"))}
    let (w,h)=(shape.width as usize,shape.height as usize);
    let cw=w.div_ceil(2);let ch=h.div_ceil(2);
    let (y,uv)=input.split_at(w*h);
    let (u,v)=uv.split_at(cw*ch);
    let frame=I420Frame::packed(shape.width,shape.height,y,u,v);
    // Fixed quantization, one token partition, no reference dependencies.
    let params=KeyframeParams{y_ac_qi:QINDEX,..Default::default()};
    let output=std::panic::catch_unwind(||encode_keyframe(&frame,&params))
        .map_err(|_|internal("VP8 encoder backend panic"))?
        .map_err(|_|internal("VP8 encoder backend rejected fixed configuration"))?;
    if output.len()>MAX_PACKET{return Err(MediaError::new(ErrorKind::ResourceLimit,"VP8 encoded packet cap"))}
    let header=output.get(..10).ok_or_else(||internal("VP8 emitted truncated keyframe"))?;
    let tag=u32::from_le_bytes([header[0],header[1],header[2],0]);
    let first=(tag>>5)as usize;
    if tag&31!=16||header[3..6]!=[0x9d,1,0x2a]||
        usize::from(u16::from_le_bytes([header[6],header[7]]))!=w||
        usize::from(u16::from_le_bytes([header[8],header[9]]))!=h||
        first==0||first>=output.len()-10{return Err(internal("VP8 emitted invalid bounded keyframe header"))}
    Ok(output)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn exact_extent_and_odd_geometry(){
        let s=VideoShape{width:17,height:19,format:PixelId::Yuv420p8};
        let raw:Vec<u8>=(0..s.bytes().unwrap()).map(|i|(16+(i*7%220))as u8).collect();
        assert_eq!(raw.len(),17*19+2*9*10);
        let pkt=encode(s,&raw).unwrap();
        assert_eq!(pkt[0]&31,16);assert_eq!(&pkt[3..6],&[0x9d,1,0x2a]);
        assert_eq!(encode(s,&raw[..raw.len()-1]).unwrap_err().kind,ErrorKind::InvalidData);
        for bad in [VideoShape{width:15,..s},VideoShape{height:241,..s},VideoShape{width:321,..s},VideoShape{format:PixelId::Rgb24,..s}]{
            assert_eq!(encode(bad,&[]).unwrap_err().kind,ErrorKind::Unsupported);
        }
    }
    #[test]fn factory_independent_key_packets_preserve_timing_and_backpressure(){
        use fm_core::{Epoch,StreamId,MemoryBudget,SharedBytes,TimeBase,Timestamp,StreamDesc,
            registry::{MediaKind,Provider},params::{CodecParams,CodedSize,VideoParams,MediaParams},
            provider::{OpenConfig,Direction,BackendPolicy,Instance},stream::StreamOptions,
            codec::{Encoder,PushOutcome,PullOutcome}};
        let shape=VideoShape{width:17,height:19,format:PixelId::Yuv420p8};
        let b=MemoryBudget::new(1024*1024);let tb=TimeBase::new(1,25).unwrap();
        let stream=StreamDesc::new(StreamId(3),Epoch(1),MediaKind::Video,"vp8",StreamOptions{
            time_base:Some(tb),params:Some(CodecParams{media:MediaParams::Video(VideoParams{
                coded:Some(CodedSize{width:shape.width,height:shape.height}),pixel_id:Some(shape.format),nominal_fps:None
            }),coding:Default::default()}),..Default::default()}).unwrap();
        let cfg=OpenConfig::new(stream,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
        let cat=crate::catalog(&b).unwrap();
        let selected=cat.select(&cfg).unwrap();
        assert_eq!(selected.capability().id(),"oxideav-vp8.vp8.intra.encode");
        let Instance::Encode(mut enc)=selected.open().unwrap().instance else{panic!("missing VP8 encoder")};
        let mk=|t|crate::video::canonical_frame(shape,"vp8",StreamId(3),Epoch(1),Some(Timestamp::new(t,tb)),
            Some(Timestamp::new(1,tb)),SharedBytes::copy_from_slice(&b,&vec![(64i64+t) as u8;shape.bytes().unwrap()]).unwrap()).unwrap();
        assert!(matches!(enc.push(mk(-3)).unwrap(),PushOutcome::Accepted));
        let PushOutcome::NeedOutput(frame)=enc.push(mk(4)).unwrap()else{panic!("expected backpressure")};
        let PullOutcome::Item(p)=enc.pull().unwrap()else{panic!("missing VP8 packet")};
        assert!(p.flags().key);assert_eq!(p.pts(),Some(Timestamp::new(-3,tb)));assert_eq!(p.duration(),Some(Timestamp::new(1,tb)));
        assert!(matches!(enc.push(frame).unwrap(),PushOutcome::Accepted));
        enc.finish().unwrap();let PullOutcome::Item(p)=enc.pull().unwrap()else{panic!("missing queued VP8 packet")};
        assert!(p.flags().key);assert_eq!(p.pts(),Some(Timestamp::new(4,tb)));
        assert!(matches!(enc.pull().unwrap(),PullOutcome::Eof));
    }

}
