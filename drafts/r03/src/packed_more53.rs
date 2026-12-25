//! Avid AVrp 10-bit RGB: LE 32-bit words, low two bits zero, padded to
//! 64-pixel rows. RGB48LE upper ten bits (component *64).
//! 012v: LE 10-bit YUV 4:2:2, six-pixel groups (16 bytes), tight rows.
//! Only widths divisible by six, no stride guessing or chroma conversion.
use crate::video::VideoShape;
use fm_core::{ErrorKind,MediaError,Result};use fm_core::layout::PixelId;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"packed video allocation/extent")}
fn layout(codec:&str,s:VideoShape)->Result<(usize,usize)>{
 let n=s.bytes()?;
 let row=match(codec,s.format){
 ("avrp",PixelId::Rgb48Le)=>(s.width as usize).div_ceil(64)*256,
 ("012v",PixelId::Yuv422p10Le) if s.width%6==0=>s.width as usize/6*16,
 _=>return Err(MediaError::new(ErrorKind::Unsupported,"packed format/geometry"))
 };if row*s.height as usize>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}Ok((n,row))
}
pub fn supported(codec:&str,s:VideoShape)->bool{layout(codec,s).is_ok()}
fn buffer(n:usize)->Result<Vec<u8>>{let mut b=Vec::new();b.try_reserve_exact(n).map_err(|_|cap())?;b.resize(n,0);Ok(b)}
pub fn encode(s:VideoShape,input:&[u8])->Result<Vec<u8>>{
 let(n,row)=layout("avrp",s)?;if input.len()!=n{return Err(bad("AVrp source extent"))}
 let mut out=buffer(row*s.height as usize)?;
 for(y,line)in input.chunks_exact(s.width as usize*6).enumerate(){
  for(x,pix)in line.chunks_exact(6).enumerate(){
   let mut word=0u32;
   for c in pix.chunks_exact(2){
    let sample=u16::from_le_bytes([c[0],c[1]]);
    if sample&63!=0{return Err(bad("AVrp unaligned 10-bit sample"))}
    word=(word<<10)|u32::from(sample>>6)
   }
   let at=y*row+x*4;out[at..at+4].copy_from_slice(&(word<<2).to_le_bytes());
  }
 }Ok(out)
}
pub fn decode(codec:&str,s:VideoShape,input:&[u8])->Result<Vec<u8>>{
 let(n,row)=layout(codec,s)?;
 if input.len()!=row*s.height as usize{return Err(bad("packed video packet extent"))}
 let mut out=buffer(n)?;
 if codec=="avrp"{
  for(y,line)in input.chunks_exact(row).enumerate(){
   let(active,padding)=line.split_at(s.width as usize*4);
   if padding.iter().any(|&v|v!=0){return Err(bad("AVrp nonzero padding"))}
   for(x,pix)in active.chunks_exact(4).enumerate(){
    let word=u32::from_le_bytes(pix.try_into().unwrap());
    if word&3!=0{return Err(bad("AVrp reserved bits"))}
    let at=(y*s.width as usize+x)*6;
    for(c,shift)in [22,12,2].into_iter().enumerate(){out[at+c*2..at+c*2+2].copy_from_slice(&((((word>>shift)&1023) as u16)<<6).to_le_bytes())}
   }
  }
 }else{
  let samples=s.width as usize*s.height as usize;
  for(i,g)in input.chunks_exact(16).enumerate(){
   let mut v=[0u16;12];
   for(j,word)in g.chunks_exact(4).enumerate(){
    let word=u32::from_le_bytes(word.try_into().unwrap());
    if word>>30!=0{return Err(bad("012v reserved bits"))}
    for(k,shift)in [0,10,20].into_iter().enumerate(){v[j*3+k]=((word>>shift)&1023) as u16}
   }
   let mut put=|idx:usize,v:u16|out[2*idx..2*idx+2].copy_from_slice(&v.to_le_bytes());
   for(j,k)in [1,3,5,7,9,11].into_iter().enumerate(){put(i*6+j,v[k]);}
   for(j,k)in [0,4,8].into_iter().enumerate(){put(samples+i*3+j,v[k]);}
   for(j,k)in [2,6,10].into_iter().enumerate(){put(samples+samples/2+i*3+j,v[k]);}
  }
 }Ok(out)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn exact_avrp(){let s=VideoShape{width:1,height:1,format:PixelId::Rgb48Le};let raw=[0,64,0,128,192,255];
 let a=encode(s,&raw).unwrap();assert_eq!(a.len(),256);assert_eq!(&a[..4],&[252,15,32,64]);assert_eq!(decode("avrp",s,&a).unwrap(),raw);}
 #[test]fn exact_012v(){let s=VideoShape{width:6,height:1,format:PixelId::Yuv422p10Le};let a:Vec<_>=(0..4).flat_map(|i|{let v=3*i+1;((v)|((v+1)<<10)|((v+2)<<20) as u32).to_le_bytes()}).collect();let out=decode("012v",s,&a).unwrap();assert_eq!(out.chunks_exact(2).map(|p|u16::from_le_bytes([p[0],p[1]])).collect::<Vec<_>>(),[2,4,6,8,10,12,1,5,9,3,7,11]);}
}
