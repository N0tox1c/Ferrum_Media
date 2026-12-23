//! PGMYUV P5, planar 4:2:0 8-bit, encoded as luma rows followed by
//! interleaved chroma rows (U-row, V-row). Header height is 3/2 actual height.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind,MediaError,Result};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid PGMYUV header/raster")}
fn layout(s:VideoShape)->Result<(usize,usize,usize)>{
    if s.format!=PixelId::Yuv420p8||s.width%2!=0||s.height%2!=0{
        return Err(MediaError::new(ErrorKind::Unsupported,"PGMYUV requires even 8-bit YUV420"));
    }
    let bytes=s.bytes()?;let l=s.width as usize*s.height as usize;Ok((bytes,l,l/4))
}
pub fn supported(s:VideoShape)->bool{layout(s).is_ok()}
fn buffer(n:usize)->Result<Vec<u8>>{let mut b=Vec::new();b.try_reserve_exact(n).map_err(|_|MediaError::new(ErrorKind::ResourceLimit,"PGMYUV allocation"))?;Ok(b)}
pub fn encode(s:VideoShape,pixels:&[u8])->Result<Vec<u8>>{
    let (n,l,c)=layout(s)?;
    if pixels.len()!=n{return Err(bad())}
    let hdr=format!("P5\n{} {}\n255\n",s.width,s.height*3/2);
    let mut out=buffer(hdr.len()+n)?;out.extend_from_slice(hdr.as_bytes());
    out.extend_from_slice(&pixels[..l]);let cw=s.width as usize/2;
    for (u,v) in pixels[l..l+c].chunks_exact(cw).zip(pixels[l+c..].chunks_exact(cw)){
        out.extend_from_slice(u);out.extend_from_slice(v);
    }
    Ok(out)
}
// Bound token scanning and comment skipping to 4096 bytes; consume exactly
// one separating whitespace after maxval, preserving leading raster whitespace.
fn token<'a>(b:&'a[u8],i:&mut usize)->Result<&'a[u8]>{
    loop{
        let v=*b.get(*i).ok_or_else(bad)?;
        if v.is_ascii_whitespace(){*i+=1;}
        else if v==b'#'{while *b.get(*i).ok_or_else(bad)?!=b'\n'{*i+=1;}}
        else{break}
    }
    let start=*i;
    while let Some(&v)=b.get(*i){if v.is_ascii_whitespace()||v==b'#'{break}*i+=1;}
    if *i==start||*i-start>12{return Err(bad())}
    Ok(&b[start..*i])
}
fn numeric(t:&[u8])->Result<u32>{
    if t.is_empty()||!t.iter().all(u8::is_ascii_digit){return Err(bad())}
    std::str::from_utf8(t).map_err(|_|bad())?.parse().map_err(|_|bad())
}
pub fn decode(bytes:&[u8],s:VideoShape)->Result<Vec<u8>>{
    let (n,l,c)=layout(s)?;
    let hdr=&bytes[..bytes.len().min(4096)];
    let mut i=0;
    if !hdr.starts_with(b"P5")||token(hdr,&mut i)?!=b"P5"||
        numeric(token(hdr,&mut i)?)?!=s.width||numeric(token(hdr,&mut i)?)?!=s.height*3/2||
        numeric(token(hdr,&mut i)?)?!=255{return Err(bad())}
    if !hdr.get(i).ok_or_else(bad)?.is_ascii_whitespace(){return Err(bad())}
    let raster=&bytes[i+1..];if raster.len()!=n{return Err(bad())}
    let mut out=buffer(n)?;out.extend_from_slice(&raster[..l]);out.resize(n,0);
    let cw=s.width as usize/2;
    for (y,r) in raster[l..].chunks_exact(cw*2).enumerate(){
        out[l+y*cw..l+(y+1)*cw].copy_from_slice(&r[..cw]);
        out[l+c+y*cw..l+c+(y+1)*cw].copy_from_slice(&r[cw..]);
    }
    Ok(out)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn chroma_rows(){
   let s=VideoShape{width:4,height:4,format:PixelId::Yuv420p8};let b:Vec<u8>=(0..24).collect();
   let encoded=encode(s,&b).unwrap();
   assert_eq!(&encoded[encoded.len()-8..],&[16,17,20,21,18,19,22,23]);
   assert_eq!(decode(&encoded,s).unwrap(),b);
 }
 #[test]fn strict_header_and_raster(){
   let s=VideoShape{width:2,height:2,format:PixelId::Yuv420p8}; let raw=b"\n #\0\xff\x01";
   let mut b=b"P5\n# test\n2 3\n255\n".to_vec();b.extend_from_slice(raw);assert_eq!(decode(&b,s).unwrap(),raw);
   assert!(decode(&b[..b.len()-1],s).is_err());b.push(0);assert!(decode(&b,s).is_err());
   assert!(!supported(VideoShape{width:3,..s}));
 }
}
