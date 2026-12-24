//! Big-endian v210x packet, six luma samples per 16 bytes with zero low
//! two bits in each word. Bounded tightly packed rows only; no stride
//! inference, non-multiple-of-six widths, or color/range conversion.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid v210x packet")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"v210x buffer allocation")}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Yuv422p10Le&&s.width%6==0&&s.bytes().is_ok()}
pub fn decode(input:&[u8],s:VideoShape)->Result<Vec<u8>>{
    if !supported(s){return Err(MediaError::new(ErrorKind::Unsupported,"v210x requires 6-aligned YUV422P10LE"));}
    let n=s.bytes()?;let samples=s.width as usize*s.height as usize;
    if input.len()!=samples/6*16||input.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(bad());}
    if input.chunks_exact(4).any(|w|w[3]&3!=0){return Err(bad());}
    let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|limit())?;out.resize(n,0);
    let mut put=|idx:usize,v:u16|out[2*idx..2*idx+2].copy_from_slice(&v.to_le_bytes());
    for (i,g) in input.chunks_exact(16).enumerate(){
        let mut v=[0u16;12];
        for (j,w) in g.chunks_exact(4).enumerate(){let x=u32::from_be_bytes(w.try_into().unwrap());for (k,shift) in [22,12,2].into_iter().enumerate(){v[3*j+k]=((x>>shift)&1023) as u16;}}
        for (j,x) in [1,3,5,7,9,11].into_iter().enumerate(){put(i*6+j,v[x]);}
        for (j,x) in [0,4,8].into_iter().enumerate(){put(samples+i*3+j,v[x]);}
        for (j,x) in [2,6,10].into_iter().enumerate(){put(samples+samples/2+i*3+j,v[x]);}
    }
    Ok(out)
}
#[cfg(test)]
mod tests{
use super::*;
#[test]fn word_order_and_planes(){let s=VideoShape{width:6,height:1,format:PixelId::Yuv422p10Le};let raw:Vec<u8>=(0..4).flat_map(|i|{let v=3*i+1;((v<<22)|((v+1)<<12)|((v+2)<<2) as u32).to_be_bytes()}).collect();let out=decode(&raw,s).unwrap();let samples:Vec<_>=out.chunks_exact(2).map(|p|u16::from_le_bytes([p[0],p[1]])).collect();assert_eq!(samples,[2,4,6,8,10,12,1,5,9,3,7,11]);let mut b=raw;b[3]|=1;assert!(decode(&b,s).is_err());assert!(decode(&b[..15],s).is_err());assert!(!supported(VideoShape{width:8,..s}));}
}
