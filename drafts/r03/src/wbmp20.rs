//! Wireless Bitmap type 0, binary Gray8 (0 black, 255 white). Canonical
//! bounded 7-bit groups for dimensions, no extensions or concatenation.
//! Bits are MSB-first with 1 white; unused row-tail bits carry no pixels,
//! ignored on read and zeroed on encode.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind,MediaError,Result};

fn bad()->MediaError {MediaError::new(ErrorKind::InvalidData,"invalid WBMP type0 dimensions or raster")}
fn limit()->MediaError {MediaError::new(ErrorKind::ResourceLimit,"WBMP allocation")}
fn layout(s:VideoShape)->Result<(usize,usize)>{
    if s.format!=PixelId::Gray8{return Err(MediaError::new(ErrorKind::Unsupported,"WBMP requires binary Gray8"));}
    Ok((s.bytes()?,(s.width as usize).div_ceil(8)))
}
pub fn supported(s:VideoShape)->bool{layout(s).is_ok()}
fn number(input:&[u8],pos:&mut usize)->Result<u32>{
    let a=*input.get(*pos).ok_or_else(bad)?;*pos+=1;
    let n=if a&128==0{u32::from(a)}else{
        let b=*input.get(*pos).ok_or_else(bad)?;*pos+=1;
        if a==128||b&128!=0{return Err(bad());}
        (u32::from(a&127)<<7)|u32::from(b)
    };
    if n==0||n>4096{return Err(bad());}Ok(n)
}
fn put_number(n:u32,out:&mut Vec<u8>){
    if n>=128{out.push(((n>>7) as u8)|128);}
    out.push((n&127) as u8);
}
pub fn decode(input:&[u8],s:VideoShape)->Result<Vec<u8>>{
    let (n,stride)=layout(s)?;
    if input.get(..2)!=Some(&[0,0]){return Err(bad());}
    let mut pos=2;
    if number(input,&mut pos)?!=s.width||number(input,&mut pos)?!=s.height{return Err(bad());}
    let raster=&input[pos..];
    if raster.len()!=stride*s.height as usize{return Err(bad());}
    let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|limit())?;
    for row in raster.chunks_exact(stride){
        for x in 0..s.width as usize{out.push(if row[x/8]&(128>>(x%8))!=0{255}else{0});}
    }
    Ok(out)
}
pub fn encode(s:VideoShape,pixels:&[u8])->Result<Vec<u8>>{
    let (n,stride)=layout(s)?;
    if pixels.len()!=n||pixels.iter().any(|&x|x!=0&&x!=255){return Err(bad());}
    let mut out=Vec::new();out.try_reserve_exact(6+stride*s.height as usize).map_err(|_|limit())?;
    out.extend_from_slice(&[0,0]);put_number(s.width,&mut out);put_number(s.height,&mut out);
    for row in pixels.chunks_exact(s.width as usize){
        for group in row.chunks(8) {
            let mut b=0;
            for (i,&v) in group.iter().enumerate(){if v==255{b|=128>>i;}}
            out.push(b);
        }
    }
    Ok(out)
}
#[cfg(test)]
mod tests{
    use super::*;
    fn s(w:u32,h:u32)->VideoShape{VideoShape{width:w,height:h,format:PixelId::Gray8}}
    #[test]fn exact_polarity_and_padding(){
        let raw=[0,255,0,255,0,255];let frame=s(3,2);
        let wire=[0,0,3,2,0x40,0xa0];assert_eq!(encode(frame,&raw).unwrap(),wire);
        let alternate=[0,0,3,2,0x5f,0xbf];assert_eq!(decode(&alternate,frame).unwrap(),raw);
        assert!(encode(frame,&[1;6]).is_err());assert!(decode(&wire[..5],frame).is_err());
    }
    #[test]fn dimensions_are_canonical_and_bounded(){
        for n in [127,128,255,256,4096]{
            let raw=vec![255;n as usize];let frame=s(n,1);let b=encode(frame,&raw).unwrap();assert_eq!(decode(&b,frame).unwrap(),raw);
        }
        let frame=s(1,1);
        for b in [&[0,0,128,1,1,0][..],&[0,0,129,129,1,1,0],&[0,0,0,1,0],&[0,0,160,1,1,0],&[0,1,1,1,0],&[1,0,1,1,0],&[0,0,1,1,0,0]]{assert!(decode(b,frame).is_err());}
        assert!(!supported(s(4097,1)));
    }
}
