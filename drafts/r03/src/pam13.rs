//! Single-image P7 PAM, 8-bit grayscale, RGB and straight-alpha RGB.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind,MediaError,Result};

fn bad() -> MediaError {MediaError::new(ErrorKind::InvalidData,"PAM header or raster differs from configured shape")}
fn oom() -> MediaError {MediaError::new(ErrorKind::ResourceLimit,"PAM allocation limit")}
fn profile(s:VideoShape)->Result<(usize,&'static str)> {
    match s.format {PixelId::Gray8=>Ok((1,"GRAYSCALE")),PixelId::Rgb24=>Ok((3,"RGB")),PixelId::Rgba8=>Ok((4,"RGB_ALPHA")),_=>Err(MediaError::new(ErrorKind::Unsupported,"unsupported PAM tuple type"))}
}
pub fn supported(s:VideoShape)->bool {profile(s).is_ok() && s.bytes().is_ok()}
pub fn encode(s:VideoShape,pixels:&[u8])->Result<Vec<u8>> {
    let (d,t)=profile(s)?; let n=s.bytes()?;
    if pixels.len()!=n{return Err(bad())}
    let h=format!("P7\nWIDTH {}\nHEIGHT {}\nDEPTH {d}\nMAXVAL 255\nTUPLTYPE {t}\nENDHDR\n",s.width,s.height);
    let mut out=Vec::new();out.try_reserve_exact(h.len()+n).map_err(|_|oom())?;
    out.extend_from_slice(h.as_bytes());out.extend_from_slice(pixels);Ok(out)
}
pub fn decode(bytes:&[u8],s:VideoShape)->Result<Vec<u8>> {
    let (d,t)=profile(s)?;let n=s.bytes()?;
    let mut pos=0;let mut seen=0_u8;
    loop {
        let window=bytes.get(pos..bytes.len().min(4096)).ok_or_else(bad)?;
        let nl=window.iter().position(|&b|b==b'\n').ok_or_else(bad)?;
        let line=std::str::from_utf8(&window[..nl]).map_err(|_|bad())?;
        let first=pos==0;pos+=nl+1;
        if first{if line.trim_end_matches('\r')!="P7"{return Err(bad())}continue}
        let mut words=line.split('#').next().unwrap_or("").split_ascii_whitespace();
        let Some(k)=words.next() else {continue};
        if k=="ENDHDR"{if words.next().is_some()||seen!=31{return Err(bad())}break}
        let v=words.next().ok_or_else(bad)?;
        let (bit,ok)=match k {
            "WIDTH"=>(1,v.parse::<u32>().ok()==Some(s.width)),
            "HEIGHT"=>(2,v.parse::<u32>().ok()==Some(s.height)),
            "DEPTH"=>(4,v.parse::<usize>().ok()==Some(d)),
            "MAXVAL"=>(8,v.parse::<u16>().ok()==Some(255)),
            "TUPLTYPE"=>(16,v==t),_=>return Err(bad()),
        };
        if !ok||seen&bit!=0||words.next().is_some(){return Err(bad())}seen|=bit;
    }
    let raw=&bytes[pos..];if raw.len()!=n{return Err(bad())}
    let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|oom())?;out.extend_from_slice(raw);Ok(out)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn raster_is_not_header(){for (format,n) in [(PixelId::Gray8,1),(PixelId::Rgb24,3),(PixelId::Rgba8,4)] {
        let s=VideoShape{width:3,height:1,format};let raw=b"#\n \0\xff\x01\x02\x03\x04\x05\x06\x07";let p=encode(s,&raw[..3*n]).unwrap();
        assert_eq!(decode(&p,s).unwrap(),&raw[..3*n]);assert!(decode(&p[..p.len()-1],s).is_err());
    }}
    #[test] fn reject_ambiguous(){let s=VideoShape{width:1,height:1,format:PixelId::Gray8};
        for extra in ["WIDTH 1\n","TUPLTYPE GRAYSCALE\n","FOO 1\n"]{
            let p=format!("P7\n{extra}WIDTH 1\nHEIGHT 1\nDEPTH 1\nMAXVAL 255\nTUPLTYPE GRAYSCALE\nENDHDR\nZ");assert!(decode(p.as_bytes(),s).is_err());
        }}
}
