//! HEVC Main10 transform-intra encoder, one independently decodable IDR.
//! Only tightly packed little-endian 10-bit 4:2:0; no sequence/rate control.
use crate::video::VideoShape;
use fm_core::{layout::PixelId,ErrorKind,MediaError,Result};
use oxideav_core::{CodecParameters,Frame,PixelFormat,VideoFrame,VideoPlane};
pub fn supported(s:VideoShape)->bool{
    s.format==PixelId::Yuv420p10Le&&(16..=128).contains(&s.width)&&(16..=128).contains(&s.height)&&s.width%16==0&&s.height%16==0
}
fn err(kind:ErrorKind,msg:&'static str)->MediaError{MediaError::new(kind,msg)}
pub fn encode(s:VideoShape,input:&[u8])->Result<Vec<u8>>{
    if !supported(s){return Err(err(ErrorKind::Unsupported,"HEVC Main10 intra shape"))}
    if input.len()!=s.bytes()?{return Err(err(ErrorKind::InvalidData,"HEVC Main10 extent"))}
    if input.chunks_exact(2).any(|p|u16::from_le_bytes([p[0],p[1]])>1023){
        return Err(err(ErrorKind::InvalidData,"HEVC Main10 noncanonical sample"))
    }
    let(w,h)=(s.width as usize,s.height as usize);let n=w*h*2;
    let mut cp=CodecParameters::video("h265".into());
    cp.width=Some(s.width);cp.height=Some(s.height);cp.pixel_format=Some(PixelFormat::Yuv420P10Le);
    cp.options.insert("mode","intra".to_string());cp.options.insert("qp","12".to_string());cp.options.insert("ctb","16".to_string());
    let result=std::panic::catch_unwind(||->Result<Vec<u8>>{
        let mut enc=oxideav_h265::make_encoder(&cp).map_err(|_|err(ErrorKind::Internal,"HEVC Main10 initialize"))?;
        let f=Frame::Video(VideoFrame{pts:Some(0),planes:vec![
          VideoPlane{stride:w*2,data:input[..n].to_vec()},
          VideoPlane{stride:w,data:input[n..n+n/4].to_vec()},
          VideoPlane{stride:w,data:input[n+n/4..].to_vec()},
        ]});
        enc.send_frame(&f).map_err(|_|err(ErrorKind::Internal,"HEVC Main10 encode"))?;
        let pkt=enc.receive_packet().map_err(|_|err(ErrorKind::Internal,"HEVC Main10 output"))?;
        Ok(pkt.data)
    }).map_err(|_|err(ErrorKind::Internal,"HEVC Main10 backend panic"))??;
    if result.is_empty()||result.len()>1024*1024{return Err(err(ErrorKind::ResourceLimit,"HEVC Main10 output cap"))}
    Ok(result)
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn main10_shape_sample_bounds(){
        let s=VideoShape{width:16,height:16,format:PixelId::Yuv420p10Le};
        let pixels=[0,2].repeat(s.bytes().unwrap()/2);
        assert!(supported(s));assert!(!encode(s,&pixels).unwrap().is_empty());
        assert!(encode(s,&[0;2]).is_err());assert!(encode(s,&[0xff,0xff].repeat(pixels.len()/2)).is_err());
    }
    #[test]fn factory_independent_key_packets_preserve_timing_and_backpressure(){
        use fm_core::{Epoch,StreamId,MemoryBudget,SharedBytes,TimeBase,Timestamp,StreamDesc,
            registry::{MediaKind,Provider},params::{CodecParams,CodedSize,VideoParams,MediaParams},
            provider::{OpenConfig,Direction,BackendPolicy,Instance},stream::StreamOptions,
            codec::{Encoder,PushOutcome,PullOutcome}};
        let shape=VideoShape{width:16,height:16,format:PixelId::Yuv420p10Le};
        let b=MemoryBudget::new(1024*1024);let tb=TimeBase::new(1,25).unwrap();
        let stream=StreamDesc::new(StreamId(3),Epoch(1),MediaKind::Video,"hevc",StreamOptions{
            time_base:Some(tb),params:Some(CodecParams{media:MediaParams::Video(VideoParams{
                coded:Some(CodedSize{width:shape.width,height:shape.height}),pixel_id:Some(shape.format),nominal_fps:None
            }),coding:Default::default()}),..Default::default()}).unwrap();
        let cfg=OpenConfig::new(stream,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
        let cat=crate::catalog(&b).unwrap();
        let selected=cat.select(&cfg).unwrap();
        assert_eq!(selected.capability().id(),"oxideav-h265.hevc.intra.encode");
        let Instance::Encode(mut enc)=selected.open().unwrap().instance else{panic!("missing HEVC encoder")};
        let mk=|t|crate::video::canonical_frame(shape,"hevc",StreamId(3),Epoch(1),Some(Timestamp::new(t,tb)),
            Some(Timestamp::new(1,tb)),SharedBytes::copy_from_slice(&b,&((512i64+t) as u16).to_le_bytes().repeat(shape.bytes().unwrap()/2)).unwrap()).unwrap();
        assert!(matches!(enc.push(mk(-3)).unwrap(),PushOutcome::Accepted));
        let PushOutcome::NeedOutput(frame)=enc.push(mk(4)).unwrap()else{panic!("expected backpressure")};
        let PullOutcome::Item(p)=enc.pull().unwrap()else{panic!("missing HEVC packet")};
        assert!(p.flags().key);assert_eq!(p.pts(),Some(Timestamp::new(-3,tb)));assert_eq!(p.duration(),Some(Timestamp::new(1,tb)));
        assert!(matches!(enc.push(frame).unwrap(),PushOutcome::Accepted));
        enc.finish().unwrap();let PullOutcome::Item(p)=enc.pull().unwrap()else{panic!("missing queued HEVC packet")};
        assert!(p.flags().key);assert_eq!(p.pts(),Some(Timestamp::new(4,tb)));
        assert!(matches!(enc.pull().unwrap(),PullOutcome::Eof));
    }

}
