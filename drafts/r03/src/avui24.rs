//! Avid Meridien uncompressed progressive image packets, 720x486/576,
//! zero VBI prefix, UYVY storage <-> planar YUV422P8 component transport.
//! No interlaced layout, alternative dimensions, alpha, color conversion,
//! or container-specific metadata/extradata semantics.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid progressive AVUI wire")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AVUI allocation")}
fn layout(s:VideoShape)->Result<(usize,usize)>{
    if s.width!=720||!matches!(s.height,486|576)||s.format!=PixelId::Yuv422p8{return Err(MediaError::new(ErrorKind::Unsupported,"AVUI progressive 720x486/576 YUV422P8 only"));}
    let n=s.bytes()?;let prefix=720*2*if s.height==486{10}else{16};
    Ok((n,prefix))
}
pub fn supported(s:VideoShape)->bool{layout(s).is_ok()}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
    let(n,prefix)=layout(s)?;
    if raw.len()!=n{return Err(bad());}
    let y=n/2;let u=y+y/2;
    let mut out=Vec::new();out.try_reserve_exact(prefix+n).map_err(|_|limit())?;out.resize(prefix,0);
    for i in 0..y/2{out.extend([raw[y+i],raw[2*i],raw[u+i],raw[2*i+1]]);}
    Ok(out)
}
pub fn decode(input:&[u8],s:VideoShape)->Result<Vec<u8>>{
    let(n,prefix)=layout(s)?;
    if input.len()!=n+prefix||input[..prefix].iter().any(|&v|v!=0){return Err(bad());}
    let y=n/2;let u=y+y/2;
    let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|limit())?;out.resize(n,0);
    for(i,g) in input[prefix..].chunks_exact(4).enumerate(){out[y+i]=g[0];out[2*i]=g[1];out[u+i]=g[2];out[2*i+1]=g[3];}
    Ok(out)
}
#[cfg(test)]
mod tests{
use super::*;
#[test]fn both_dimensions_and_plane_order(){
for h in [486,576]{let s=VideoShape{width:720,height:h,format:PixelId::Yuv422p8};let(n,p)=layout(s).unwrap();let mut b=vec![0;n];b[0]=33;b[1]=44;b[n/2]=55;b[3*n/4]=66;let mut wire=encode(s,&b).unwrap();assert_eq!(&wire[p..p+4],&[55,33,66,44]);assert_eq!(decode(&wire,s).unwrap(),b);wire[0]=1;assert!(decode(&wire,s).is_err());assert!(decode(&wire[..wire.len()-1],s).is_err());assert!(!supported(VideoShape{height:480,..s}));}
}
}
