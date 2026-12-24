//! Canonical single-surface Vizrt VBN v3 RAW, RGB24/RGBA8, bottom row first.
//! No DXT, mip levels, metadata, alternate headers or trailing data.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid canonical VBN RAW packet")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"VBN allocation limit")}
fn layout(s:VideoShape)->Result<(usize,usize,[u8;192])>{
    let c=match s.format{PixelId::Rgb24=>3,PixelId::Rgba8=>4,_=>return Err(MediaError::new(ErrorKind::Unsupported,"VBN RAW needs RGB24/RGBA8"))};
    let n=s.bytes()?;
    let mut hdr=[0;192];
    for (off,value) in [(0,0x900df11e),(4,3),(8,4),(12,s.width),(16,s.height),(20,c),(28,if c==3{3}else{5}),(36,n as u32),(64,n as u32)]{
        hdr[off..off+4].copy_from_slice(&value.to_le_bytes());
    }
    Ok((n,s.width as usize*c as usize,hdr))
}
pub fn supported(s:VideoShape)->bool{layout(s).is_ok()}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
    let (n,stride,hdr)=layout(s)?;
    if raw.len()!=n{return Err(bad());}
    let mut out=Vec::new();out.try_reserve_exact(192+n).map_err(|_|limit())?;
    out.extend(hdr);for row in raw.chunks_exact(stride).rev(){out.extend_from_slice(row);}
    Ok(out)
}
pub fn decode(input:&[u8],s:VideoShape)->Result<Vec<u8>>{
    let(n,stride,hdr)=layout(s)?;
    if input.len()!=192+n || input[..192]!=hdr {return Err(bad());}
    let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|limit())?;
    for row in input[192..].chunks_exact(stride).rev(){out.extend_from_slice(row);}
    Ok(out)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn bottom_up_preserves_channels_and_alpha(){
        let s=VideoShape{width:1,height:2,format:PixelId::Rgba8};let b=[1,2,3,4,5,6,7,8];
        let wire=encode(s,&b).unwrap();assert_eq!(&wire[192..],&[5,6,7,8,1,2,3,4]);assert_eq!(decode(&wire,s).unwrap(),b);
    }
    #[test]fn rejects_inconsistent_header_and_trailing(){
        let s=VideoShape{width:2,height:1,format:PixelId::Rgb24};let b=encode(s,&[0;6]).unwrap();
        for i in [0,4,8,12,16,20,24,28,32,36,64,191] {let mut x=b.clone();x[i]^=1;assert!(decode(&x,s).is_err());}
        assert!(decode(&b[..191],s).is_err());let mut x=b;x.push(0);assert!(decode(&x,s).is_err());
    }
}
