//! Y41P: bottom-up packed 8-bit 4:1:1, eight pixels per 12 bytes.
//! CLJR: one BE word per four pixels, five-bit luma & six-bit chroma.
//! CLJR decode only (lossy expansion), no claim of encoder dithering.
use crate::video::VideoShape;use fm_core::{ErrorKind,MediaError,Result};use fm_core::layout::PixelId;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"YUV411 allocation/extent")}
fn layout(codec:&str,s:VideoShape)->Result<(usize,usize)>{
 let n=s.bytes()?;
 let row=match(codec,s.format){("y41p",PixelId::Yuv411p8) if s.width%8==0=>s.width as usize*3/2,("cljr",PixelId::Yuv411p8) if s.width%4==0=>s.width as usize,_=>return Err(MediaError::new(ErrorKind::Unsupported,"packed 411 format/geometry"))};
 if row*s.height as usize>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}Ok((n,row))
}
pub fn supported(codec:&str,s:VideoShape)->bool{layout(codec,s).is_ok()}
fn buffer(n:usize)->Result<Vec<u8>>{let mut b=Vec::new();b.try_reserve_exact(n).map_err(|_|cap())?;b.resize(n,0);Ok(b)}
pub fn encode(s:VideoShape,input:&[u8])->Result<Vec<u8>>{
 let(n,row)=layout("y41p",s)?;if input.len()!=n{return Err(bad("Y41P source extent"))}
 let (w,h)=(s.width as usize,s.height as usize);let luma=w*h;let chroma=luma/4;
 let mut out=buffer(n)?;
 for y in 0..h{
  for x in 0..w/8{
   let p=y*w+x*8;let c=y*(w/4)+x*2;let d=(h-1-y)*row+x*12;
   out[d..d+12].copy_from_slice(&[input[luma+c],input[p],input[luma+chroma+c],input[p+1],input[luma+c+1],input[p+2],input[luma+chroma+c+1],input[p+3],input[p+4],input[p+5],input[p+6],input[p+7]]);
  }
 }Ok(out)
}
pub fn decode(codec:&str,s:VideoShape,input:&[u8])->Result<Vec<u8>>{
 let(n,row)=layout(codec,s)?;let(w,h)=(s.width as usize,s.height as usize);let luma=w*h;let chroma=luma/4;
 if input.len()!=row*h{return Err(bad("packed 411 packet extent"))}
 let mut out=buffer(n)?;
 for(y,line)in input.chunks_exact(row).enumerate(){
  if codec=="y41p"{
   let dst=h-1-y;
   for(x,g)in line.chunks_exact(12).enumerate(){
    let p=dst*w+x*8;let c=dst*w/4+x*2;
    for(i,k)in [1,3,5,7,8,9,10,11].into_iter().enumerate(){out[p+i]=g[k]}
    out[luma+c]=g[0];out[luma+c+1]=g[4];out[luma+chroma+c]=g[2];out[luma+chroma+c+1]=g[6];
   }
  }else{
   for(x,g)in line.chunks_exact(4).enumerate(){
    let word=u32::from_be_bytes(g.try_into().unwrap());let p=y*w+x*4;let c=y*w/4+x;
    for i in 0..4{let q=((word>>(12+5*i))&31)as u8;out[p+i]=(q<<3)|(q>>2);}
    out[luma+c]=(((word>>6)&63)as u8)<<2;out[luma+chroma+c]=((word&63)as u8)<<2;
   }
  }
 }Ok(out)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn known_y41p_flips(){let s=VideoShape{width:8,height:2,format:PixelId::Yuv411p8};let b:Vec<_>=(0..24).collect();let p=encode(s,&b).unwrap();assert_eq!(&p[..12],&[18,8,22,9,19,10,23,11,12,13,14,15]);assert_eq!(decode("y41p",s,&p).unwrap(),b);}
 #[test]fn known_cljr(){let s=VideoShape{width:4,height:1,format:PixelId::Yuv411p8};assert_eq!(decode("cljr",s,&[255;4]).unwrap(),[255,255,255,255,252,252]);assert!(decode("cljr",s,&[0;5]).is_err());}
}
