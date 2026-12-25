//! r210 and r10k BE 10-bit RGB words. RGB48LE is an explicit 10-bit
//! aligned carrier (component *64); no scaling, dithering or color conversion.
//! r210 has 64-pixel aligned rows with zero padding; r10k is tight.
use crate::video::VideoShape;
use fm_core::{ErrorKind,MediaError,Result};
use fm_core::layout::PixelId;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"packed RGB extent/allocation")}
fn layout(codec:&str,s:VideoShape)->Result<(usize,usize)>{
 let n=s.bytes()?;
 if s.format!=PixelId::Rgb48Le{return Err(MediaError::new(ErrorKind::Unsupported,"packed RGB requires 10-bit-aligned RGB48LE"))}
 let row=match codec{"r10k"=>s.width as usize*4,"r210"=>(s.width as usize).div_ceil(64)*256,_=>return Err(bad("unknown packed RGB codec"))};
 if row*s.height as usize>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}Ok((n,row))
}
pub fn supported(codec:&str,s:VideoShape)->bool{layout(codec,s).is_ok()}
fn buffer(n:usize)->Result<Vec<u8>>{let mut b=Vec::new();b.try_reserve_exact(n).map_err(|_|cap())?;b.resize(n,0);Ok(b)}
pub fn encode(codec:&str,s:VideoShape,input:&[u8])->Result<Vec<u8>>{
 let(n,row)=layout(codec,s)?;
 if input.len()!=n{return Err(bad("packed RGB input extent"))}
 let mut out=buffer(row*s.height as usize)?;
 for(y,line)in input.chunks_exact(s.width as usize*6).enumerate(){
  for(x,pix)in line.chunks_exact(6).enumerate(){
   let mut word=0u32;
   for c in pix.chunks_exact(2){
    let sample=u16::from_le_bytes([c[0],c[1]]);
    if sample&63!=0{return Err(bad("packed RGB unaligned 10-bit input"))}
    word=(word<<10)|u32::from(sample>>6)
   }
   if codec=="r10k"{word<<=2}
   let at=y*row+x*4;out[at..at+4].copy_from_slice(&word.to_be_bytes());
  }
 }Ok(out)
}
pub fn decode(codec:&str,s:VideoShape,input:&[u8])->Result<Vec<u8>>{
 let(n,row)=layout(codec,s)?;
 if input.len()!=row*s.height as usize{return Err(bad("packed RGB packet extent"))}
 let mut out=buffer(n)?;
 for(y,line)in input.chunks_exact(row).enumerate(){
  let(active,padding)=line.split_at(s.width as usize*4);
  if padding.iter().any(|&v|v!=0){return Err(bad("packed RGB nonzero row padding"))}
  for(x,pix)in active.chunks_exact(4).enumerate(){
   let mut word=u32::from_be_bytes(pix.try_into().unwrap());
   if codec=="r10k"{if word&3!=0{return Err(bad("r10k reserved bits"))}word>>=2}
   else if word>>30!=0{return Err(bad("r210 reserved bits"))}
   let at=(y*s.width as usize+x)*6;
   for(c,shift)in [20,10,0].into_iter().enumerate(){out[at+c*2..at+c*2+2].copy_from_slice(&((((word>>shift)&1023) as u16)<<6).to_le_bytes())}
  }
 }Ok(out)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn exact_words(){let s=VideoShape{width:1,height:1,format:PixelId::Rgb48Le};let raw=[0,64,0,128,192,255];
 let a=encode("r10k",s,&raw).unwrap();assert_eq!(a,[64,32,15,252]);assert_eq!(decode("r10k",s,&a).unwrap(),raw);
 let b=encode("r210",s,&raw).unwrap();assert_eq!(b.len(),256);assert_eq!(&b[..4],&[16,8,3,255]);assert_eq!(decode("r210",s,&b).unwrap(),raw);}
}
