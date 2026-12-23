//! Binary portable bitmap P4, one image. Samples are Gray8: zero is black,
//! 255 is white. Other intensities are rejected rather than thresholded.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};

fn invalid() -> MediaError { MediaError::new(ErrorKind::InvalidData, "invalid PBM raster or bounded P4 header") }
fn alloc() -> MediaError { MediaError::new(ErrorKind::ResourceLimit, "PBM allocation limit") }
fn extent(s: VideoShape) -> Result<(usize, usize)> {
    if s.format != PixelId::Gray8 { return Err(MediaError::new(ErrorKind::Unsupported, "PBM requires binary gray8")); }
    let n = s.bytes()?;
    Ok((n, (s.width as usize).div_ceil(8)))
}
pub fn supported(s: VideoShape) -> bool { extent(s).is_ok() }
pub fn encode(s: VideoShape, pixels: &[u8]) -> Result<Vec<u8>> {
    let (n, stride) = extent(s)?;
    if pixels.len() != n || pixels.iter().any(|&p| p != 0 && p != 255) { return Err(invalid()); }
    let header = format!("P4\n{} {}\n", s.width, s.height);
    let mut out = Vec::new();
    out.try_reserve_exact(header.len()+stride*s.height as usize).map_err(|_|alloc())?;
    out.extend_from_slice(header.as_bytes());
    for row in pixels.chunks_exact(s.width as usize) {
        for block in row.chunks(8) {
            let mut v = 0;
            for (i,p) in block.iter().enumerate() { if *p == 0 { v |= 0x80 >> i; } }
            out.push(v);
        }
    }
    Ok(out)
}

fn number(h: &[u8], i: &mut usize) -> Result<u32> {
    loop {
        while h.get(*i).is_some_and(u8::is_ascii_whitespace) { *i += 1; }
        if h.get(*i) != Some(&b'#') { break; }
        while h.get(*i).is_some_and(|c| !matches!(c,b'\r'|b'\n')) { *i += 1; }
    }
    let start = *i;
    let mut n = 0u32;
    while let Some(c) = h.get(*i).filter(|c| c.is_ascii_digit()) {
        n=n.checked_mul(10).and_then(|n| n.checked_add(u32::from(*c-b'0'))).ok_or_else(invalid)?;
        *i+=1;
    }
    if *i==start || !h.get(*i).is_some_and(u8::is_ascii_whitespace) { return Err(invalid()); }
    Ok(n)
}
pub fn decode(bytes: &[u8], s: VideoShape) -> Result<Vec<u8>> {
    let (n,stride) = extent(s)?;
    // Determine header end from the expected raster size. Never scan raster
    // bytes as comments or whitespace, even if a row begins with '#' or LF.
    let header_len=bytes.len().checked_sub(stride*s.height as usize).ok_or_else(invalid)?;
    if !(7..=4096).contains(&header_len) { return Err(invalid()); }
    let (h,data)=bytes.split_at(header_len);
    if !h.starts_with(b"P4") || !h[2].is_ascii_whitespace() { return Err(invalid()); }
    let mut i=2;
    if number(h,&mut i)?!=s.width || number(h,&mut i)?!=s.height { return Err(invalid()); }
    if !(h[i..].len()==1 || &h[i..]==b"\r\n") { return Err(invalid()); }
    let mut out=Vec::new(); out.try_reserve_exact(n).map_err(|_|alloc())?;
    for row in data.chunks_exact(stride) {
        for x in 0..s.width as usize { out.push(if row[x/8] & (0x80 >> (x%8)) != 0 {0} else {255}); }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn gray(w:u32,h:u32)->VideoShape { VideoShape{width:w,height:h,format:PixelId::Gray8} }
    #[test] fn exact_rows_and_padding() {
        let s=gray(9,2); let mut input=[255;18]; input[0]=0;input[8]=0;input[10]=0;
        assert_eq!(encode(s,&input).unwrap(),b"P4\n9 2\n\x80\x80\x40\0");
        assert_eq!(decode(b"P4\r\n# hi\n9 2\r\n\x80\xff\x40\x7f",s).unwrap(),input);
    }
    #[test] fn raster_prefix_is_opaque() {
        for b in [10,13,35,32,0,255] { let mut p=b"P4\n8 1\n".to_vec();p.push(b);assert_eq!(encode(gray(8,1),&decode(&p,gray(8,1)).unwrap()).unwrap(),p); }
    }
    #[test] fn fail_closed() {
        let s=gray(1,1);
        for b in [b"P1\n1 1\n1".as_slice(),b"P4\n2 1\nX",b"P4\n1 1\n",b"P4\n1 1\nXY",b"P4\n42949672960 1\nX"] { assert!(decode(b,s).is_err()); }
        assert!(encode(s,&[128]).is_err());assert!(encode(s,&[]).is_err());assert!(!supported(gray(4097,1)));
    }
}
