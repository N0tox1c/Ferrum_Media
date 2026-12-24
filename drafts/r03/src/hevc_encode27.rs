//! Independent, self-contained 8-bit 4:2:0 HEVC IDR access units only.
//! No inter-picture prediction, container, bitrate control, or imported timing.
use crate::video::VideoShape;
use fm_core::{layout::PixelId,ErrorKind,MediaError,Result};
pub fn supported(s:VideoShape)->bool{
    s.format==PixelId::Yuv420p8&&(16..=256).contains(&s.width)&&(16..=256).contains(&s.height)&&s.width%16==0&&s.height%16==0
}
pub fn encode(s:VideoShape,input:&[u8])->Result<Vec<u8>>{
    if !supported(s){return Err(MediaError::new(ErrorKind::Unsupported,"HEVC intra encoder shape"))}
    if input.len()!=s.bytes()?{return Err(MediaError::new(ErrorKind::InvalidData,"HEVC intra input extent"))}
    let (w,h)=(s.width as usize,s.height as usize);
    let (y,c)=input.split_at(w*h);let (u,v)=c.split_at(w*h/4);
    let out=std::panic::catch_unwind(||oxideav_h265::encoder::intra::encode_idr_intra_au(y,u,v,w,h,12))
       .map_err(|_|MediaError::new(ErrorKind::Internal,"HEVC intra encoder panic"))?
       .map_err(|_|MediaError::new(ErrorKind::Internal,"HEVC intra encoder rejected validated picture"))?;
    if out.au.is_empty()||out.au.len()>1024*1024{return Err(MediaError::new(ErrorKind::ResourceLimit,"HEVC intra output extent"))}
    Ok(out.au)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn shape_and_extent(){
        let good=VideoShape{width:32,height:32,format:PixelId::Yuv420p8};
        assert!(supported(good));assert!(encode(good,&[0;2]).is_err());
        assert!(!supported(VideoShape{width:31,..good}));
        assert!(!encode(good,&vec![128;1536]).unwrap().is_empty());
    }
}
