//! X Window Dump v7, big-endian header, ZPixmap unpaletted Gray8 and
//! TrueColor RGB24/BGR24 with explicit byte order and 32-bit RGB row padding.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
fn bad()->MediaError {MediaError::new(ErrorKind::InvalidData,"invalid or unsupported XWD header/raster")}
fn limit()->MediaError {MediaError::new(ErrorKind::ResourceLimit,"XWD resource limit")}
fn profile(s:VideoShape)->Result<(usize,usize,usize,u32,u32)>{
    let (b,order,class)=match s.format {PixelId::Gray8=>(1,0,0),PixelId::Rgb24=>(3,1,4),PixelId::Bgr24=>(3,0,4),
      _=>return Err(MediaError::new(ErrorKind::Unsupported,"XWD pixel format"))};
    if s.bytes()?/b>1<<20{return Err(limit())}
    let row=s.width as usize*b;let pitch=if b==1{row}else{(row+3)&!3};
    Ok((b,row,pitch,order,class))
}
pub fn supported(s:VideoShape)->bool {profile(s).is_ok()}
fn buffer(n:usize)->Result<Vec<u8>>{let mut b=Vec::new();b.try_reserve_exact(n).map_err(|_|limit())?;Ok(b)}
pub fn encode(s:VideoShape,pixels:&[u8])->Result<Vec<u8>>{
    let (d,row,pitch,order,class)=profile(s)?;
    if pixels.len()!=row*s.height as usize{return Err(bad())}
    let (r,g,b)=if d==3 {(0xff0000,0xff00,0xff)}else{(0,0,0)};
    let title=b"Ferrum Media\0"; let header=100+title.len();
    let mut out=buffer(header+pitch*s.height as usize)?;
    let fields=[header as u32,7,2,d as u32*8,s.width,s.height,0,order,32,0,
        if d==3{32}else{8},d as u32*8,pitch as u32,class,r,g,b,8,0,0,s.width,s.height,0,0,0];
    for x in fields{out.extend_from_slice(&x.to_be_bytes())}
    out.extend_from_slice(title);
    for scan in pixels.chunks_exact(row){out.extend_from_slice(scan);out.resize(out.len()+pitch-row,0)}
    Ok(out)
}
pub fn decode(bytes:&[u8],s:VideoShape)->Result<Vec<u8>>{
    let (d,row,pitch,order,class)=profile(s)?;
    let mut f=[0u32;25];
    for (x,b) in f.iter_mut().zip(bytes.get(..100).ok_or_else(bad)?.chunks_exact(4)){
      *x=u32::from_be_bytes([b[0],b[1],b[2],b[3]]);
    }
    let h=f[0] as usize;
    let (r,g,b)=if d==3 {(0xff0000,0xff00,0xff)}else{(0,0,0)};
    if !(101..=4096).contains(&h)||f[1]!=7||f[2]!=2||f[3]!=d as u32*8||
      f[4]!=s.width||f[5]!=s.height||f[6]!=0||f[7]!=order||f[8]!=32||f[9]!=0||
      f[10]!=(if d==3{32}else{8})||f[11]!=d as u32*8||f[12]!=pitch as u32||f[13]!=class||
      (f[14],f[15],f[16])!=(r,g,b)||f[17]!=8||f[18]!=0||f[19]!=0 {
        return Err(bad());
    }
    let name=bytes.get(100..h).ok_or_else(bad)?;
    if name.last()!=Some(&0)||name[..name.len()-1].contains(&0){return Err(bad())}
    let raw=bytes.get(h..).ok_or_else(bad)?;
    if raw.len()!=pitch*s.height as usize{return Err(bad())}
    let mut out=buffer(row*s.height as usize)?;
    for scan in raw.chunks_exact(pitch){out.extend_from_slice(&scan[..row])}
    Ok(out)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test] fn padding_and_byte_order(){
   for format in [PixelId::Rgb24,PixelId::Bgr24,PixelId::Gray8] {
    let s=VideoShape{width:3,height:2,format};let raw=(0..s.bytes().unwrap()).map(|x|x as u8).collect::<Vec<_>>();
    let encoded=encode(s,&raw).unwrap();assert_eq!(decode(&encoded,s).unwrap(),raw);
    let mut mutated=encoded.clone();mutated[31]^=1;assert!(decode(&mutated,s).is_err());
    assert!(decode(&encoded[..encoded.len()-1],s).is_err());
   }
 }
 #[test] fn invalid_header_or_palette(){
   let s=VideoShape{width:1,height:1,format:PixelId::Gray8};let b=encode(s,&[10]).unwrap();
   for i in [3,7,11,15,19,23,27,33,39,43,47,51,55,59,63,67,71,75,79,112]{
     let mut m=b.clone();m[i]^=1;assert!(decode(&m,s).is_err(),"index {i}");
   }
 }
}
