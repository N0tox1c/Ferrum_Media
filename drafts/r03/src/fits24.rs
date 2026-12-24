//! Single primary FITS HDU, canonical integer image cards, no extensions,
//! metadata, arbitrary scaling or alternate axes. Unsigned 16-bit samples
//! stored as big-endian signed FITS with BZERO=32768, and bottom-up planes.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
const BLOCK:usize=2880;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid canonical FITS packet")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"FITS buffer limit")}
fn layout(s:VideoShape)->Result<(usize,usize,usize,usize)>{
    let(c,b)=match s.format{PixelId::Gray8=>(1,1),PixelId::Gray16Be=>(1,2),PixelId::Rgb24=>(3,1),PixelId::Rgb48Be=>(3,2),PixelId::Rgba8=>(4,1),PixelId::Rgba64Be=>(4,2),_=>return Err(MediaError::new(ErrorKind::Unsupported,"FITS integer image layout unavailable"))};
    let n=s.bytes()?;let size=BLOCK+n.div_ceil(BLOCK)*BLOCK;
    if size>crate::MAX_CODED_VIDEO_BYTES{return Err(limit());}
    Ok((c,b,n,size))
}
pub fn supported(s:VideoShape)->bool{layout(s).is_ok()}
fn header(s:VideoShape,c:usize,b:usize)->[u8;BLOCK]{
    let mut out=[b' ';BLOCK];let mut i=0;
    let mut card=|v:&str|{out[i..i+v.len()].copy_from_slice(v.as_bytes());i+=80;};
    card("SIMPLE  =                    T");card(&format!("BITPIX  = {}",8*b));
    card(&format!("NAXIS   = {}",if c==1{2}else{3}));card(&format!("NAXIS1  = {}",s.width));card(&format!("NAXIS2  = {}",s.height));
    if c!=1{card(&format!("NAXIS3  = {c}"));}
    card("DATAMIN = 0");card(if b==1{"DATAMAX = 255"}else{"DATAMAX = 65535"});
    if b==2{card("BZERO   = 32768");}
    if c!=1{card("CTYPE3  = 'RGB     '");}
    card("END");out
}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
    let(c,b,n,size)=layout(s)?;if raw.len()!=n{return Err(bad());}
    let mut out=Vec::new();out.try_reserve_exact(size).map_err(|_|limit())?;out.extend(header(s,c,b));
    let stride=s.width as usize*c*b;
    for channel in 0..c{for row in raw.chunks_exact(stride).rev(){for p in row.chunks_exact(c*b){let i=channel*b;out.push(if b==2{p[i]^0x80}else{p[i]});if b==2{out.push(p[i+1]);}}}}
    out.resize(size,0);Ok(out)
}
pub fn decode(input:&[u8],s:VideoShape)->Result<Vec<u8>>{
    let(c,b,n,size)=layout(s)?;
    if input.len()!=size||input[..BLOCK]!=header(s,c,b)||input[BLOCK+n..].iter().any(|&v|v!=0){return Err(bad());}
    let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|limit())?;out.resize(n,0);
    let pw=s.width as usize;let ph=s.height as usize;let plane=pw*ph*b;let stride=pw*c*b;
    for k in 0..c{for (y,row) in input[BLOCK+k*plane..BLOCK+(k+1)*plane].chunks_exact(pw*b).rev().enumerate(){for (x,p) in row.chunks_exact(b).enumerate(){let i=y*stride+x*c*b+k*b;out[i]=if b==2{p[0]^0x80}else{p[0]};if b==2{out[i+1]=p[1];}}}}
    Ok(out)
}
#[cfg(test)]
mod tests{
use super::*;
#[test]fn unsigned16_planes(){let s=VideoShape{width:1,height:2,format:PixelId::Rgb48Be};let raw=[0,0,0x80,0,0xff,0xff,0x12,0x34,0x56,0x78,0x9a,0xbc];let b=encode(s,&raw).unwrap();assert_eq!(&b[BLOCK..BLOCK+12],&[0x92,0x34,0x80,0,0xd6,0x78,0,0,0x1a,0xbc,0x7f,0xff]);assert_eq!(decode(&b,s).unwrap(),raw);}
#[test]fn strict_hdu_and_block_bounds(){let s=VideoShape{width:1,height:1,format:PixelId::Gray8};let b=encode(s,&[42]).unwrap();assert_eq!(b.len(),5760);for i in [0,80,160,240,320,400,480,560,640,5759]{let mut v=b.clone();v[i]^=1;assert!(decode(&v,s).is_err());}assert!(decode(&b[..5759],s).is_err());}
}
