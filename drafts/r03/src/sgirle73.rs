//! Silicon Graphics 8-bit RLE video, QuickTime rle1.
//! Wire pixel is R3:B2:G3. A byte 1..191 gives a repetition count,
//! 193..255 introduces 1..63 literal pixels. Runs span rows in raster
//! order. Only complete, independent pictures, no unknown opcodes or
//! trailing bytes. Output RGB24 uses FFmpeg9.1 BGR8-to-RGB24 expansion
//! (three-bit channels *36, two-bit channel *85).
//! Format data and tag checked against the public FFmpeg codec documentation:
//! https://ffmpeg.org/doxygen/trunk/sgirledec_8c.html
//! https://ffmpeg.org/doxygen/9.0/isom__tags_8c_source.html
//! Decoder is standalone flattened raster expansion, not row-wise C translation.
use crate::video::VideoShape;
use fm_core::{ErrorKind,MediaError,Result,layout::PixelId};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"SGI-RLE frame extent or opcode")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"SGI-RLE allocation or packet bound")}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Rgb24&&s.bytes().is_ok()}
fn pixel(v:u8)->[u8;3]{[(v/32)*36,(v%8)*36,((v/8)%4)*85]}
pub fn decode(s:VideoShape,mut packet:&[u8])->Result<Vec<u8>>{
 if !supported(s){return Err(bad())}
 if packet.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}
 let n=s.bytes()?;let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|cap())?;
 while !packet.is_empty(){
  let (op,rest)=packet.split_first().ok_or_else(bad)?;packet=rest;
  match *op{
   1..=191=>{
    let (v,rest)=packet.split_first().ok_or_else(bad)?;packet=rest;
    let count=usize::from(*op);
    if count>(n-out.len())/3{return Err(bad())}
    let rgb=pixel(*v);for _ in 0..count{out.extend_from_slice(&rgb)}
   }
   193..=255=>{
    let count=usize::from(*op)-192;
    if count>(n-out.len())/3{return Err(bad())}
    let values=packet.get(..count).ok_or_else(bad)?;packet=&packet[count..];
    for &v in values{out.extend_from_slice(&pixel(v))}
   }
   _=>return Err(bad())
  }
 }
 if out.len()!=n{return Err(bad())}Ok(out)
}
#[test]fn literal_repeat_cross_row_and_strict_end(){
 let s=VideoShape{width:3,height:2,format:PixelId::Rgb24};
 let p=[4,255,194,32,8];let out=decode(s,&p).unwrap();
 assert_eq!(out,[252,252,255].repeat(4).into_iter().chain([36,0,0,0,0,85]).collect::<Vec<_>>());
 for b in [&[0,255][..],&[192,255],&[7,0],&[5,0],&[193],&[6,0,1,1]]{assert!(decode(s,b).is_err())}
}
