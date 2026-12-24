//! Single-element 8-bit DPX V1.0, left-to-right top-to-bottom, uncompressed.
//! Supports SDPX/XPDS endian headers and bounded 4-byte row alignment; pixel
//! values are transported unchanged, no transfer conversion or metadata API.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid canonical DPX raster")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"DPX buffer limit")}
const OFFSET:usize=1664;
fn layout(s:VideoShape)->Result<(usize,usize,u8)>{
    let (bpp,desc)=match s.format{PixelId::Gray8=>(1,6),PixelId::Rgb24=>(3,50),PixelId::Rgba8=>(4,51),_=>return Err(MediaError::new(ErrorKind::Unsupported,"DPX requires Gray8/RGB24/RGBA8"))};
    s.bytes()?;
    let stride=s.width as usize*bpp;
    Ok((stride,(stride+3)&!3,desc))
}
pub fn supported(s:VideoShape)->bool{layout(s).is_ok()}
fn put(out:&mut[u8],i:usize,n:u32){out[i..i+4].copy_from_slice(&n.to_le_bytes());}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
    let(stride,row,desc)=layout(s)?;
    if raw.len()!=stride*s.height as usize {return Err(bad());}
    let size=OFFSET+row*s.height as usize;
    if size>crate::MAX_CODED_VIDEO_BYTES{return Err(limit());}
    let mut out=Vec::new();out.try_reserve_exact(size).map_err(|_|limit())?;out.resize(OFFSET,0);
    out[..4].copy_from_slice(b"XPDS");put(&mut out,4,OFFSET as u32);
    out[8..12].copy_from_slice(b"V1.0");put(&mut out,16,size as u32);
    put(&mut out,20,1);put(&mut out,24,OFFSET as u32);out[160..166].copy_from_slice(b"Ferrum");
    put(&mut out,660,u32::MAX);out[770..772].copy_from_slice(&1u16.to_le_bytes());
    put(&mut out,772,s.width);put(&mut out,776,s.height);out[800..804].copy_from_slice(&[desc,2,2,8]);put(&mut out,808,OFFSET as u32);put(&mut out,1632,1);
    for r in raw.chunks_exact(stride){out.extend_from_slice(r);out.resize(out.len()+row-stride,0);}
    Ok(out)
}
pub fn decode(input:&[u8],s:VideoShape)->Result<Vec<u8>>{
    let(stride,row,desc)=layout(s)?;
    if input.len()<OFFSET||input.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(bad());}
    let le=match &input[..4]{b"XPDS"=>true,b"SDPX"=>false,_=>return Err(bad())};
    let read=|i:usize|{let v=input[i..i+4].try_into().unwrap();if le{u32::from_le_bytes(v)}else{u32::from_be_bytes(v)}};
    let word=|i:usize|{let v=input[i..i+2].try_into().unwrap();if le{u16::from_le_bytes(v)}else{u16::from_be_bytes(v)}};
    if &input[8..12]!=b"V1.0"||read(4)!=OFFSET as u32||read(16)!=input.len() as u32||read(24)!=OFFSET as u32
        ||word(768)!=0||word(770)!=1||read(772)!=s.width||read(776)!=s.height||read(780)!=0
        ||input[800]!=desc||input[803]!=8||word(804)!=0||word(806)!=0||read(808)!=OFFSET as u32
        ||!matches!(read(812),0|1|2|3|u32::MAX)||read(816)!=0||input.len()!=OFFSET+row*s.height as usize{return Err(bad());}
    let padding=read(812);if padding!=0&&padding!=u32::MAX&&padding as usize!=row-stride{return Err(bad());}
    let mut out=Vec::new();out.try_reserve_exact(stride*s.height as usize).map_err(|_|limit())?;
    for r in input[OFFSET..].chunks_exact(row){out.extend_from_slice(&r[..stride]);}
    Ok(out)
}
#[cfg(test)]
mod tests{
use super::*;
#[test]fn row_padding_and_channels(){let s=VideoShape{width:3,height:2,format:PixelId::Rgb24};let raw:Vec<u8>=(0..18).collect();let b=encode(s,&raw).unwrap();assert_eq!(b.len(),OFFSET+24);assert_eq!(&b[OFFSET+9..OFFSET+12],&[0;3]);assert_eq!(decode(&b,s).unwrap(),raw);}
#[test]fn malformed_geometry_and_packing(){let s=VideoShape{width:1,height:1,format:PixelId::Gray8};let b=encode(s,&[42]).unwrap();for i in [0,4,16,24,768,770,772,776,780,800,803,804,806,808,816]{let mut v=b.clone();v[i]^=1;assert!(decode(&v,s).is_err());}assert!(decode(&b[..b.len()-1],s).is_err());}
}
