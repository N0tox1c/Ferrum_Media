//! QuickTime Animation previous-picture update for RGB24 and ARGB32 samples.
//! A seven-byte no-change sample repeats a frame. Partial updates preserve all
//! omitted pixels, including transparent RGB. The caller owns the reference;
//! errors never mutate it. Full initial frames use the independent intra path.
use crate::video::VideoShape;
use fm_core::{layout::PixelId, ErrorKind, MediaError, Result};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"qtrle temporal packet/extent")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"qtrle temporal buffer limit")}
fn take<'a>(p:&mut &'a[u8],n:usize)->Result<&'a[u8]>{let(a,b)=p.split_at_checked(n).ok_or_else(bad)?;*p=b;Ok(a)}
fn word(p:&mut &[u8])->Result<usize>{Ok(u16::from_be_bytes(take(p,2)?.try_into().unwrap())as usize)}
pub fn decode(shape:VideoShape,input:&[u8],previous:Option<&[u8]>)->Result<Vec<u8>>{
 let n=shape.bytes()?;let(w,h)=(shape.width as usize,shape.height as usize);
 let c=match shape.format{PixelId::Rgb24=>3,PixelId::Rgba8=>4,_=>return Err(bad())};
 if input.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(limit())}
 let Some(prev)=previous else{return crate::lossless_video08::decode(input,shape)};
 if prev.len()!=n{return Err(bad())}
 let mut p=input;
 if u32::from_be_bytes(take(&mut p,4)?.try_into().unwrap()) as usize!=input.len(){return Err(bad())}
 let flags=word(&mut p)?;
 let(first,count)=match flags{0=>(0,h),8=>{let start=word(&mut p)?;let a=word(&mut p)?;let lines=word(&mut p)?;let b=word(&mut p)?;if a|b!=0||lines==0||start+lines>h{return Err(bad())}(start,lines)},_=>return Err(bad())};
 let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|limit())?;out.extend_from_slice(prev);
 if flags==0 && p==[0]{return Ok(out)}
 for y in first..first+count{
  let mut x=(take(&mut p,1)?[0] as usize).checked_sub(1).ok_or_else(bad)?;if x>w{return Err(bad())}
  loop{let op=take(&mut p,1)?[0] as i8;
   if op==-1{break}
   if op==0{let skip=take(&mut p,1)?[0] as usize;if skip<2||skip-1>w-x{return Err(bad())}x+=skip-1;continue}
   let k=op.unsigned_abs() as usize;if k>w-x{return Err(bad())}
   let data=take(&mut p,if op<0{c}else{k*c})?;
   for i in 0..k{let a=if op<0{0}else{i*c};let d=(y*w+x+i)*c;if c==3{out[d..d+3].copy_from_slice(&data[a..a+3])}else{out[d..d+3].copy_from_slice(&data[a+1..a+4]);out[d+3]=data[a]}}
   x+=k;
  }
 }
 if p!=[0]{return Err(bad())}Ok(out)
}
pub fn sequence(shape:VideoShape,mut packets:&[u8])->Result<Vec<u8>>{
 let n=shape.bytes()?;let mut output:Vec<u8>=Vec::new();let mut frames=0;
 while !packets.is_empty(){frames+=1;if frames>512||output.len()+n>64*1024*1024{return Err(limit())}
  let size=u32::from_be_bytes(packets.get(..4).ok_or_else(bad)?.try_into().unwrap())as usize;
  if size<7{return Err(bad())}let packet=take(&mut packets,size)?;
  let prev=if output.is_empty(){None}else{Some(&output[output.len()-n..])};let frame=decode(shape,packet,prev)?;
  output.try_reserve_exact(n).map_err(|_|limit())?;output.extend_from_slice(&frame);
 }
 if frames==0{return Err(bad())}Ok(output)
}
#[cfg(test)]mod tests{use super::*;#[test]fn repeat_requires_reference(){let s=VideoShape{width:3,height:2,format:PixelId::Rgb24};let packet=[0,0,0,7,0,0,0];assert!(decode(s,&packet,None).is_err());assert_eq!(decode(s,&packet,Some(&[97;18])).unwrap(),[97;18]);}}
