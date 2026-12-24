//! Native ZMBV independent keyframe, version 0.1, zlib sync flush, format 8
//! (32-bit BGRX wire), BGR24 reconstructed pixels. X byte discarded on read,
//! 255 on write. No palette, delta/motion vector/reference or AVI container.
use crate::video::VideoShape;
use fm_core::{layout::PixelId,ErrorKind,MediaError,Result};
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Bgr24&&(1..=512).contains(&s.width)&&(1..=512).contains(&s.height)}
pub fn decode(b:&[u8],s:VideoShape)->Result<Vec<u8>>{
 if !supported(s){return Err(no("ZMBV BGR24 bounded geometry"))}
 if b.get(..7)!=Some(&[1,0,1,1,8,16,16]){return Err(no("ZMBV independent keyframe v0.1 zlib BGRX16x16 header required"))}
 let n=s.width as usize*s.height as usize;let raw=crate::zlib::inflate_sync(&b[7..],n*4)?;
 let mut out=Vec::with_capacity(n*3);for x in raw.chunks_exact(4){out.extend_from_slice(&x[..3]);}Ok(out)
}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
 if !supported(s)||raw.len()!=s.bytes()?{return Err(bad("ZMBV input extent"))}
 let n=s.width as usize*s.height as usize;let mut wire=Vec::with_capacity(n*4);for b in raw.chunks_exact(3){wire.extend_from_slice(b);wire.push(255)}
 let mut out=vec![1,0,1,1,8,16,16];out.extend_from_slice(&crate::zlib::encode_sync(&wire)?);Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn sync_boundaries(){let s=VideoShape{width:7,height:5,format:PixelId::Bgr24};let raw:Vec<_>=(0..s.bytes().unwrap()).map(|i|(i*73)as u8).collect();let y=encode(s,&raw).unwrap();assert_eq!(decode(&y,s).unwrap(),raw);assert!(decode(&y[..y.len()-1],s).is_err());let mut trailing=y.clone();trailing.push(0);assert!(decode(&trailing,s).is_err());let mut delta=y;delta[0]=0;assert!(decode(&delta,s).is_err());}}
