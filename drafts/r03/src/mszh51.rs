//! LCL MSZH, BGR24 bottom-up, one slice. Canonical 8-byte codec-private
//! descriptor; zero flags (no predictors/multithread mode). Decode only.
//! Compressed runs operate in four-byte units with an 11-bit byte distance.
use crate::video::VideoShape;
use fm_core::{ErrorKind, MediaError, Result};
use fm_core::layout::PixelId;
fn bad(s:&'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,s) }
pub fn mode(extra:&[u8])->Option<bool>{
 match extra { [4,0,0,0,2,0,0,1]=>Some(true),[4,0,0,0,2,1,0,1]=>Some(false),_=>None }
}
pub fn supported(s:VideoShape)->bool{
 s.format==PixelId::Bgr24 && s.width%4==0 && s.bytes().is_ok()
}
pub fn decode(s:VideoShape,compressed:bool,packet:&[u8])->Result<Vec<u8>>{
 if !supported(s){return Err(MediaError::new(ErrorKind::Unsupported,"MSZH four-pixel-aligned BGR24 required"))}
 let n=s.bytes()?;
 if packet.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(bad("MSZH coded limit"))}
 let mut output=Vec::new();
 output.try_reserve_exact(n).map_err(|_|MediaError::new(ErrorKind::ResourceLimit,"MSZH allocation"))?;
 if !compressed{
  if packet.len()!=n{return Err(bad("MSZH stored extent"))}
  output.extend_from_slice(packet);
 }else{
  let mut at=0;let mut pending=0u8;let mut mask=0u8;
  while output.len()<n{
   if mask==0{pending=*packet.get(at).ok_or_else(||bad("MSZH missing tag"))?;at+=1;mask=128}
   if pending&mask==0{
    let literal=packet.get(at..at+4).ok_or_else(||bad("MSZH missing literal"))?;
    output.extend_from_slice(literal);at+=4;
   }else{
    let token=packet.get(at..at+2).ok_or_else(||bad("MSZH missing copy"))?;at+=2;
    let token=u16::from_le_bytes([token[0],token[1]]) as usize;
    let distance=token&2047;let count=4*(1+(token>>11));
    if distance==0||distance>output.len()||count>n-output.len(){return Err(bad("MSZH invalid copy"))}
    for _ in 0..count{output.push(output[output.len()-distance])}
   }
   pending&=!mask;mask>>=1;
  }
  if at!=packet.len()||pending!=0{return Err(bad("MSZH trailing bytes or noncanonical unused tag bits"))}
 }
 let row=s.width as usize*3;for y in 0..s.height as usize/2{
  let (front,tail)=output.split_at_mut((s.height as usize-1-y)*row);
  front[y*row..(y+1)*row].swap_with_slice(&mut tail[..row]);
 }
 Ok(output)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn overlap_and_bounds(){let s=VideoShape{width:4,height:1,format:PixelId::Bgr24};
 assert_eq!(decode(s,true,&[64,1,2,3,4,3,8]).unwrap(),[1,2,3,4,2,3,4,2,3,4,2,3]);
 for x in [[64,1,2,3,4,0,8],[64,1,2,3,4,5,8],[64,1,2,3,4,3,16],[65,1,2,3,4,3,8]]{assert!(decode(s,true,&x).is_err())}
 assert!(mode(&[4,0,0,0,2,0,1,1]).is_none());}
}
