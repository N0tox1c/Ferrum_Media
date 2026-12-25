//! Fraps v0 8x2 tiled YUVJ420 (BT709 matrix, full range), v1 bottom-up BGR24;
//! both exact raw packet variants, no compressed version or repeat frames.
//! Creative CYUV: row-reset 4:1:1, three frame-supplied 16-byte delta
//! tables. Unsigned modular addition preserves coded 8-bit sample values.
use crate::video::VideoShape;use fm_core::{ErrorKind,MediaError,Result};use fm_core::layout::PixelId;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"legacy video allocation/extent")}
pub fn supported(codec:&str,s:VideoShape)->bool{
 if s.bytes().is_err(){return false}
 match(codec,s.format){("fraps",PixelId::Bgr24)=>true,("fraps",PixelId::Yuv420p8)=>s.width%8==0&&s.height%2==0,("cyuv",PixelId::Yuv411p8)=>s.width%4==0,_=>false}
}
fn buffer(n:usize)->Result<Vec<u8>>{let mut b=Vec::new();b.try_reserve_exact(n).map_err(|_|cap())?;b.resize(n,0);Ok(b)}
pub fn decode(codec:&str,s:VideoShape,input:&[u8])->Result<Vec<u8>>{
 if !supported(codec,s){return Err(MediaError::new(ErrorKind::Unsupported,"legacy codec shape"))}
 let (w,h)=(s.width as usize,s.height as usize);let n=w*h;let raw=s.bytes()?;
 let coded=match codec{"fraps"=>4+raw,"cyuv"=>48+n*3/4,_=>unreachable!()};
 if input.len()!=coded||coded>crate::MAX_CODED_VIDEO_BYTES{return Err(bad("legacy packet extent"))}
 let mut out=buffer(raw)?;
 if codec=="fraps"{
  let version=if s.format==PixelId::Bgr24{1}else{0};
  if input[..4]!=[version,0,0,0]{return Err(bad("Fraps raw version or reserved header"))}
  let source=&input[4..];
  if version==1{
   let row=w*3;
   for (y,r) in source.chunks_exact(row).enumerate(){out[(h-1-y)*row..(h-y)*row].copy_from_slice(r)}
  }else{
   let ch=n/4;
   for(y,band)in source.chunks_exact(w*3).enumerate(){
    for(x,tile)in band.chunks_exact(24).enumerate(){
     let p=y*w*2+x*8;let c=y*(w/2)+x*4;
     out[p..p+8].copy_from_slice(&tile[..8]);out[p+w..p+w+8].copy_from_slice(&tile[8..16]);
     out[n+c..n+c+4].copy_from_slice(&tile[16..20]);out[n+ch+c..n+ch+c+4].copy_from_slice(&tile[20..24]);
    }
   }
  }
 }else{
  let ytable=&input[..16];let utable=&input[16..32];let vtable=&input[32..48];let ch=n/4;
  for(y,line)in input[48..].chunks_exact(w*3/4).enumerate(){
   let(mut yy,mut u,mut v)=(0u8,0u8,0u8);
   for(x,g)in line.chunks_exact(3).enumerate(){
    let p=y*w+x*4;let c=y*w/4+x;
    if x==0{u=g[0]&240;v=g[1]&240;yy=(g[0]&15)<<4}
    else{
     u=u.wrapping_add(utable[(g[0]>>4)as usize]);v=v.wrapping_add(vtable[(g[1]>>4)as usize]);yy=yy.wrapping_add(ytable[(g[0]&15)as usize]);
    }
    out[p]=yy;out[n+c]=u;out[n+ch+c]=v;
    for(k,code)in [(g[1]&15),(g[2]&15),(g[2]>>4)].into_iter().enumerate(){yy=yy.wrapping_add(ytable[code as usize]);out[p+k+1]=yy;}
   }
  }
 }Ok(out)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn fraps_v0_tile(){let s=VideoShape{width:8,height:2,format:PixelId::Yuv420p8};let b:Vec<_>=[0,0,0,0].into_iter().chain(0..24).collect();assert_eq!(decode("fraps",s,&b).unwrap(),(0..24).collect::<Vec<_>>())}
 #[test]fn cyuv_row(){let s=VideoShape{width:8,height:1,format:PixelId::Yuv411p8};let b:Vec<_>=(0..54).collect();assert_eq!(decode("cyuv",s,&b).unwrap(),[0,1,3,6,9,13,18,21,48,67,48,83]);}
}
