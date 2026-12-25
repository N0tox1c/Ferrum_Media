//! Matrox M101 Uncompressed SD, independent progressive frames.
//! Descriptor: 24 bytes, LE words; bit depth at 8, progressive flag at
//! 12, row stride at 20. Require canonical zero unused words and no
//! interlaced field reordering. 8-bit YUYV pairs or 10-bit groups of 16
//! pixels (32 high-byte lanes followed by eight low-bit packed bytes).
//! Output tight planar YUV422. Optional stride padding is not image data.
//! Format fields checked against public FFmpeg codec documentation:
//! https://ffmpeg.org/doxygen/trunk/m101_8c.html
//! Lane order independently cross-read using deterministic FFmpeg9.1 fixtures.
use crate::video::VideoShape;
use fm_core::{ErrorKind,MediaError,Result,layout::PixelId};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"M101 descriptor, shape or frame extent")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"M101 allocation or packet bound")}
fn word(a:&[u8])->u32{u32::from_le_bytes(a[..4].try_into().unwrap())}
#[derive(Clone,Copy)]
pub struct Layout{shape:VideoShape,stride:usize,bits:u32}
pub fn layout(s:VideoShape,extra:&[u8])->Option<Layout>{
 if extra.len()!=24||s.width%2!=0||s.bytes().is_err()||word(&extra[12..])!=3||extra[..8].iter().chain(&extra[16..20]).any(|&v|v!=0){return None}
 let bits=word(&extra[8..]);
 let min=match (bits,s.format){(8,PixelId::Yuv422p8)=>s.width as usize*2,(10,PixelId::Yuv422p10Le)=>(s.width as usize).div_ceil(16)*40,_=>return None};
 let stride=word(&extra[20..])as usize;
 if stride<min||stride.checked_mul(s.height as usize)? > crate::MAX_CODED_VIDEO_BYTES{return None}
 Some(Layout{shape:s,stride,bits})
}
pub fn decode(s:VideoShape,l:Layout,wire:&[u8])->Result<Vec<u8>>{
 if s.width!=l.shape.width||s.height!=l.shape.height||s.format!=l.shape.format||wire.len()!=l.stride*s.height as usize{return Err(bad())}
 let n=s.bytes()?;let(w,h)=(s.width as usize,s.height as usize);let pixels=w*h;
 let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|cap())?;out.resize(n,0);
 for(y,line)in wire.chunks_exact(l.stride).enumerate(){
  if l.bits==8{
   for(i,pair)in line[..2*w].chunks_exact(4).enumerate(){
    let p=y*w+2*i;
    out[p]=pair[0];out[p+1]=pair[2];out[pixels+p/2]=pair[1];out[pixels+pixels/2+p/2]=pair[3];
   }
  }else{
   let mut put=|idx:usize,v:u16|out[2*idx..2*idx+2].copy_from_slice(&v.to_le_bytes());
   for (i,pair) in (0..w/2).enumerate(){
    let group=pair/8;let lane=pair%8;let block=&line[group*40..group*40+40];
    let highs=&block[4*lane..4*lane+4];let lows=block[32+lane];
    let mut values=[0;4];for j in 0..4{values[j]=(u16::from(highs[j])<<2)|u16::from((lows>>(2*j))&3);}
    let p=y*w+2*i;
    put(p,values[0]);put(p+1,values[2]);put(pixels+p/2,values[1]);put(pixels+pixels/2+p/2,values[3]);
   }
  }
 }
 Ok(out)
}
#[test]fn separated_bits_and_stride(){
 let s=VideoShape{width:2,height:1,format:PixelId::Yuv422p10Le};let mut extra=[0;24];extra[8]=10;extra[12]=3;extra[20]=40;
 let l=layout(s,&extra).unwrap();let mut b=[0;40];b[..4].copy_from_slice(&[1,2,3,4]);b[32]=0xe4;
 let decoded=decode(s,l,&b).unwrap();
 let values:Vec<_>=decoded.chunks_exact(2).map(|p|u16::from_le_bytes(p.try_into().unwrap())).collect();
 assert_eq!(values,[4,14,9,19]);
 assert!(decode(VideoShape{width:4,..s},l,&b).is_err());extra[12]=1;assert!(layout(s,&extra).is_none());
}
