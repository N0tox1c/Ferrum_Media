//! Single Sun rasterfile image. Types 1 (standard) and 2 (byte-encoded),
//! no colormap, Gray8/BGR24. Scanlines are padded to an even byte count.
//! The pad byte participates in RLE but has no pixel value.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};

const MAGIC: u32 = 0x59a66a95;
const ESC: u8 = 0x80;
const MAX_PIXELS: usize = 1 << 20;
fn bad() -> MediaError { MediaError::new(ErrorKind::InvalidData, "invalid Sun rasterfile") }
fn limit() -> MediaError { MediaError::new(ErrorKind::ResourceLimit, "Sun rasterfile extent limit") }
fn layout(s: VideoShape) -> Result<(usize, usize, usize)> {
    let channels = match s.format {
        PixelId::Gray8 => 1,
        PixelId::Bgr24 => 3,
        _ => return Err(MediaError::new(ErrorKind::Unsupported, "Sun raster pixel format")),
    };
    let n = s.bytes()?;
    if n / channels > MAX_PIXELS { return Err(limit()); }
    let row = s.width as usize * channels;
    Ok((channels, row, row + (row & 1)))
}
pub fn supported(s: VideoShape) -> bool { layout(s).is_ok() }
fn buffer(cap: usize) -> Result<Vec<u8>> {
    let mut v = Vec::new(); v.try_reserve_exact(cap).map_err(|_| limit())?; Ok(v)
}

pub fn decode(bytes: &[u8], s: VideoShape) -> Result<Vec<u8>> {
    let (channels, row, stride) = layout(s)?;
    let hdr = bytes.get(..32).ok_or_else(bad)?;
    let mut words = [0u32;8];
    for (v,b) in words.iter_mut().zip(hdr.chunks_exact(4)) {
        *v = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    }
    let [magic, w, h, depth, len, kind, maptype, maplen] = words;
    let input = &bytes[32..];
    if magic != MAGIC || w != s.width || h != s.height || depth != (channels * 8) as u32
        || len as usize != input.len() || maptype != 0 || maplen != 0 {
        return Err(bad());
    }
    let extent = stride * h as usize;
    if !(kind == 1 || kind == 2) || input.len() > 2 * extent { return Err(bad()); }
    let mut out = buffer(row * h as usize)?;
    if kind == 1 {
        if input.len() != extent { return Err(bad()); }
        for r in input.chunks_exact(stride) { out.extend_from_slice(&r[..row]); }
    } else {
        let mut bytes = input.iter().copied();
        let mut pos = 0;
        while let Some(c) = bytes.next() {
            let (n,v) = if c != ESC { (1,c) } else {
                match bytes.next().ok_or_else(bad)? {
                    0 => (1,ESC),
                    k => (usize::from(k) + 1, bytes.next().ok_or_else(bad)?),
                }
            };
            if n > extent-pos { return Err(bad()); }
            for i in pos..pos+n { if i % stride < row { out.push(v); } }
            pos += n;
        }
        if pos != extent { return Err(bad()); }
    }
    Ok(out)
}

fn emit(out: &mut Vec<u8>, v: u8, n: usize) {
    if n >= 3 || (v == ESC && n >= 2) { out.extend_from_slice(&[ESC, (n-1) as u8, v]); }
    else if v == ESC { out.extend_from_slice(&[ESC,0]); }
    else { for _ in 0..n { out.push(v); } }
}
pub fn encode(s: VideoShape, pixels: &[u8]) -> Result<Vec<u8>> {
    let (channels, row, stride) = layout(s)?;
    if pixels.len() != row * s.height as usize { return Err(bad()); }
    let mut out = buffer(32 + 2 * stride * s.height as usize)?;
    for v in [MAGIC,s.width,s.height,(channels*8) as u32,0,2,0,0] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    for scan in pixels.chunks_exact(row) {
        let mut n = 0; let mut prev = 0;
        for v in scan.iter().copied().chain(std::iter::repeat(0).take(stride-row)) {
            if n != 0 && (prev != v || n == 256) { emit(&mut out, prev, n); n = 0; }
            prev = v; n += 1;
        }
        if n != 0 { emit(&mut out, prev, n); }
    }
    let len = (out.len()-32) as u32;
    out[16..20].copy_from_slice(&len.to_be_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn gray(w:u32,h:u32)->VideoShape { VideoShape{width:w,height:h,format:PixelId::Gray8} }
    #[test] fn runs_span_and_ignore_row_padding() {
        let s=gray(1,2);
        let mut b=encode(s,&[7,7]).unwrap();
        b.truncate(32); b.extend_from_slice(&[ESC,3,7]); b[16..20].copy_from_slice(&3u32.to_be_bytes());
        assert_eq!(decode(&b,s).unwrap(),[7,7]);
        b[33]=4; assert!(decode(&b,s).is_err());
        b[33]=2; assert!(decode(&b,s).is_err());
    }
    #[test] fn escape_and_long_run() {
        let s=gray(513,1); let mut raw=vec![ESC;513];raw[256]=0;
        let b=encode(s,&raw).unwrap(); assert_eq!(decode(&b,s).unwrap(),raw);
        assert!(decode(&b[..b.len()-1],s).is_err());
        assert!(decode(&b,gray(513,2)).is_err());
    }
    #[test] fn rejects_nonprofile_header() {
        let s=gray(1,1); let b=encode(s,&[0x80]).unwrap();
        for idx in [0,4,8,12,16,20,24,28] {
            let mut x=b.clone(); x[idx]^=1; assert!(decode(&x,s).is_err());
        }
        assert!(!supported(gray(4096,4096)));
    }
}
