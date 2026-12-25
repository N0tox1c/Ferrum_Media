//! Autodesk AASC (AASC FourCC), 24-bit BGR. A little-endian 32-bit
//! mode selects bottom-up 4-byte-aligned raw rows (0) or byte-RLE (1).
//! Byte-RLE uses repeated bytes and absolute literals with word padding,
//! EOL/EOP escapes, and writes every byte of every row. No delta holes,
//! partial updates, AAS4, palette, 16-bit, or trailing packet bytes.
//! Raw row padding and literal alignment data are not displayed.
//! Format facts: https://ffmpeg.org/doxygen/trunk/aasc_8c.html
//! RLE facts: https://ffmpeg.org/doxygen/trunk/msrledec_8c.html
//! Independent, strict complete-row implementation; no delegated C decoder.
use crate::video::VideoShape;
use fm_core::{ErrorKind,MediaError,Result,layout::PixelId};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"AASC mode, scanline, or packet extent")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AASC frame allocation or input bound")}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Bgr24&&s.bytes().is_ok()}
fn take<'a>(input:&mut &'a[u8],n:usize)->Result<&'a[u8]>{let b=input.get(..n).ok_or_else(bad)?;*input=&input[n..];Ok(b)}
pub fn decode(s:VideoShape,mut packet:&[u8])->Result<Vec<u8>>{
 if !supported(s){return Err(bad())}
 if packet.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}
 let mode=u32::from_le_bytes(take(&mut packet,4)?.try_into().unwrap());
 let row=3*s.width as usize;let total=s.bytes()?;let mut out=Vec::new();out.try_reserve_exact(total).map_err(|_|cap())?;out.resize(total,0);
 if mode==0{
  let stride=row.div_ceil(4)*4;if packet.len()!=stride*s.height as usize{return Err(bad())}
  for(dst,src)in out.chunks_exact_mut(row).rev().zip(packet.chunks_exact(stride)){dst.copy_from_slice(&src[..row]);}
  return Ok(out)
 }
 if mode!=1{return Err(bad())}
 for (y,dst) in out.chunks_exact_mut(row).rev().enumerate(){
  let mut x=0;
  loop{
   let pair=take(&mut packet,2)?;let(count,arg)=(usize::from(pair[0]),usize::from(pair[1]));
   if count!=0{
    let end=x+count;dst.get_mut(x..end).ok_or_else(bad)?.fill(arg as u8);x=end;
   }else{
    match arg{
     0=>{if x!=row{return Err(bad())}break},
     1=>{if x!=row||y+1!=s.height as usize||!packet.is_empty(){return Err(bad())}return Ok(out)},
     2=>return Err(bad()),
     n=>{let b=take(&mut packet,n)?;let end=x+n;dst.get_mut(x..end).ok_or_else(bad)?.copy_from_slice(b);x=end;if n%2!=0{take(&mut packet,1)?;}}
    }
   }
  }
 }
 if packet!=[0,1]{return Err(bad())}Ok(out)
}
#[test]fn raw_padding_flip_and_complete_literal(){
 let s=VideoShape{width:1,height:2,format:PixelId::Bgr24};
 let raw=[0,0,0,0,4,5,6,9,1,2,3,9];
 assert_eq!(decode(s,&raw).unwrap(),[1,2,3,4,5,6]);
 let b=[1,0,0,0,0,3,4,5,6,0,0,0,0,3,1,2,3,0,0,1];
 assert_eq!(decode(s,&b).unwrap(),[1,2,3,4,5,6]);
 for p in [&b[..b.len()-1],&[1,0,0,0,2,7,0,0,0,1],&[1,0,0,0,0,2,1,0,0,1]]{assert!(decode(s,p).is_err());}
}
