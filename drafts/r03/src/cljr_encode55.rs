//! CLJR independent 4:1:1 encoder. Select each transmitted scalar code by
//! minimum absolute error in the actual 8-bit reconstruction domain.
//! Ties choose the lower code. No random dither (FFmpeg's encoder dithers),
//! no color conversion, and no claim of byte-identical encoder output.
use crate::video::VideoShape;use fm_core::{ErrorKind,MediaError,Result};use fm_core::layout::PixelId;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"CLJR allocation/extent")}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Yuv411p8&&s.width%4==0&&s.bytes().is_ok()}
const fn y_value(q:u8)->u8{(q<<3)|(q>>2)}
// For replicated 5-bit luma, floor(x/8) is either the closest code or
// immediately above it. Its adjacent upper candidate can instead win
// near the first three boundaries, so compare both neighbors.
fn y_code(x:u8)->u8{
 let mut best=0;let mut error=255;
 let guess=x>>3;
 for q in guess.saturating_sub(1)..=guess.saturating_add(1).min(31){
  let e=x.abs_diff(y_value(q));if e<error{best=q;error=e}
 }best
}
fn c_code(x:u8)->u8{((u16::from(x)+1)/4).min(63) as u8}
pub fn encode(s:VideoShape,input:&[u8])->Result<Vec<u8>>{
 if !supported(s){return Err(MediaError::new(ErrorKind::Unsupported,"CLJR requires four-aligned YUV411P8"))}
 if input.len()!=s.bytes()?{return Err(bad("CLJR raw extent"))}
 let n=s.width as usize*s.height as usize;let ch=n/4;
 if n>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}
 let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|cap())?;
 for i in 0..ch{
  let mut word=u32::from(c_code(input[n+i]))<<6|u32::from(c_code(input[n+ch+i]));
  for k in 0..4{word|=u32::from(y_code(input[4*i+k]))<<(12+5*k)}
  out.extend_from_slice(&word.to_be_bytes());
 }Ok(out)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn exhaustive_minimum_reconstruction(){for x in 0..=255u8{
  assert_eq!(y_code(x),(0..=31).min_by_key(|&q|(x.abs_diff(y_value(q)),q)).unwrap());
  assert_eq!(c_code(x),(0..=63).min_by_key(|&q|(x.abs_diff(q<<2),q)).unwrap());
 }}
 #[test]fn known_words_and_lossless_codes(){let s=VideoShape{width:4,height:1,format:PixelId::Yuv411p8};
 let p=encode(s,&[0,8,16,255,4,252]).unwrap();assert_eq!(p,[0xf8,0x82,0,0x7f]);
 let raw=crate::y411_54::decode("cljr",s,&p).unwrap();assert_eq!(raw,[0,8,16,255,4,252]);assert!(encode(s,&[0;7]).is_err());}
}
