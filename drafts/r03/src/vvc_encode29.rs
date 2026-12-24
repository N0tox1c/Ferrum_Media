//! Bounded independent VVC transform-intra IDR access unit encoder.
//! One 64x64 10-bit 4:2:0 picture, fixed QP12, no inter/bitrate control.
//! Upstream profile signalling is unspecified; no normative Main10 claim.
use crate::video::VideoShape;
use fm_core::{layout::PixelId,ErrorKind,MediaError,Result};
use oxideav_h266::{reconstruct::PictureBuffer,encoder_pipeline::encode_idr_with_residuals};
fn err(kind:ErrorKind,msg:&'static str)->MediaError{MediaError::new(kind,msg)}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Yuv420p10Le&&s.width==64&&s.height==64}
pub fn encode(s:VideoShape,input:&[u8])->Result<Vec<u8>>{
    if !supported(s){return Err(err(ErrorKind::Unsupported,"VVC intra canonical geometry"))}
    if input.len()!=s.bytes()?{return Err(err(ErrorKind::InvalidData,"VVC intra input extent"))}
    let mut samples=Vec::with_capacity(input.len()/2);
    for p in input.chunks_exact(2){
        let v=u16::from_le_bytes([p[0],p[1]]);
        if v>1023{return Err(err(ErrorKind::InvalidData,"VVC intra noncanonical sample"))}
        samples.push(v);
    }
    let(w,h)=(64usize,64usize);let n=w*h;
    let bytes=std::panic::catch_unwind(||->Result<Vec<u8>>{
        let mut f=PictureBuffer::yuv420_filled_bd(w,h,512,10);
        for y in 0..h{for x in 0..w{f.luma.set(x,y,samples[y*w+x]).map_err(|_|err(ErrorKind::Internal,"VVC luma geometry"))?;}}
        for y in 0..h/2{for x in 0..w/2{let i=y*w/2+x;
           f.cb.set(x,y,samples[n+i]).map_err(|_|err(ErrorKind::Internal,"VVC Cb geometry"))?;
           f.cr.set(x,y,samples[n+n/4+i]).map_err(|_|err(ErrorKind::Internal,"VVC Cr geometry"))?;
        }}
        let (au,_)=encode_idr_with_residuals(&f,12).map_err(|_|err(ErrorKind::Internal,"VVC intra encode"))?;
        Ok(au)
    }).map_err(|_|err(ErrorKind::Internal,"VVC backend panic"))??;
    if bytes.is_empty()||bytes.len()>512*1024{return Err(err(ErrorKind::ResourceLimit,"VVC intra output cap"))}
    Ok(bytes)
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn canonical_extent_range(){
       let s=VideoShape{width:64,height:64,format:PixelId::Yuv420p10Le};
       let raw=[0,2].repeat(s.bytes().unwrap()/2);
       assert!(!encode(s,&raw).unwrap().is_empty());assert!(encode(s,&raw[..raw.len()-1]).is_err());
       assert!(encode(s,&[255,255].repeat(raw.len()/2)).is_err());
       assert!(!supported(VideoShape{width:128,..s}));
    }
}
