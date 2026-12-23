//! One complete binary Netpbm image: P5/PGM Gray8 or P6/PPM packed RGB24,
//! maximum sample 255 or 65535 (16-bit grayscale/RGB). No palette, conversion, concatenation, scaling, ASCII
//! raster or P4 bitmap. Samples are returned in wire order, top to bottom.
//!
//! The complete ASCII header (including comments) is bounded to 4096 bytes.
//! Between fields, ASCII whitespace and # comments ending at CR or LF are
//! accepted. Decimal fields have at most 10 digits. After the final number
//! exactly ONE ASCII whitespace byte belongs to the header. The next byte is
//! always a sample, even if it is LF, space, NUL or '#'. In particular CRLF
//! is not silently folded after the final number. This strict single-image
//! API rejects padding/trailing bytes rather than guessing a raster boundary.

use crate::video::VideoShape;
use crate::MAX_CODED_VIDEO_BYTES;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
use std::io::{Cursor, Write};

const MAX_HEADER: usize = 4096;
const MAX_DIGITS: usize = 10;

fn bad(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, msg) }
fn limit(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::ResourceLimit, msg) }

fn magic(codec: &str, format: PixelId) -> Result<&'static [u8; 2]> {
    match (codec, format) {
        ("pgm", PixelId::Gray8 | PixelId::Gray16Le | PixelId::Gray16Be) => Ok(b"P5"),
        ("ppm", PixelId::Rgb24 | PixelId::Rgb48Le | PixelId::Rgb48Be) => Ok(b"P6"),
        _ => Err(MediaError::new(ErrorKind::Unsupported, "unsupported binary PGM/PPM sample format")),
    }
}

fn maxval(format:PixelId)->u32 {
    if matches!(format,PixelId::Gray16Le|PixelId::Gray16Be|PixelId::Rgb48Le|PixelId::Rgb48Be){65535}else{255}
}
fn little16(format:PixelId)->bool{matches!(format,PixelId::Gray16Le|PixelId::Rgb48Le)}
fn whitespace(b: u8) -> bool { matches!(b, b' ' | 9..=13) }

struct Header<'a> { input: &'a [u8], pos: usize }
impl Header<'_> {
    fn peek(&self) -> Result<u8> {
        if self.pos >= MAX_HEADER { return Err(limit("PNM header limit")); }
        self.input.get(self.pos).copied().ok_or_else(||bad("truncated PNM header"))
    }
    // Require at least one separator, not merely the absence of a decimal
    // prefix. This rejects missing field boundaries (including after magic).
    fn separate(&mut self) -> Result<()> {
        let start = self.pos;
        loop {
            let b = self.peek()?;
            if whitespace(b) {
                self.pos += 1;
            } else if b == b'#' {
                self.pos += 1;
                while !matches!(self.peek()?, b'\r' | b'\n') { self.pos += 1; }
            } else {
                break;
            }
        }
        if self.pos == start { return Err(bad("missing PNM field separator")); }
        Ok(())
    }
    fn number(&mut self) -> Result<u32> {
        self.separate()?;
        let start = self.pos;
        let mut value = 0u32;
        loop {
            let b = self.peek()?;
            if !b.is_ascii_digit() { break; }
            if self.pos - start == MAX_DIGITS { return Err(limit("PNM decimal token limit")); }
            value = value.checked_mul(10).and_then(|v|v.checked_add(u32::from(b - b'0')))
                .ok_or_else(||bad("PNM decimal overflow"))?;
            self.pos += 1;
        }
        if self.pos == start { return Err(bad("expected unsigned PNM decimal field")); }
        Ok(value)
    }
}

/// Decode into tightly packed pixels. No allocation until the magic, geometry,
/// maxval, exact raster size and expected stream shape have all been checked.
pub fn decode(codec: &str, input: &[u8], shape: VideoShape) -> Result<Vec<u8>> {
    let expected_magic = magic(codec, shape.format)?;
    let wanted = shape.bytes()?;
    if input.len() > MAX_CODED_VIDEO_BYTES { return Err(limit("coded PNM limit")); }
    if input.get(..2) != Some(expected_magic.as_slice()) { return Err(bad("incorrect binary PNM magic")); }
    let mut h = Header { input, pos: 2 };
    let width = h.number()?;
    let height = h.number()?;
    let max = h.number()?;
    if !whitespace(h.peek()?) { return Err(bad("missing PNM raster separator")); }
    h.pos += 1;
    if width == 0 || height == 0 || max == 0 || max > 65535 { return Err(bad("invalid PNM header fields")); }
    if max != maxval(shape.format) { return Err(MediaError::new(ErrorKind::Unsupported, "PNM requires full-range maxval for selected sample format")); }
    let actual = VideoShape { width, height, format: shape.format };
    actual.bytes()?;
    if actual != shape { return Err(bad("PNM dimensions differ from stream")); }
    let samples = &input[h.pos..];
    if samples.len() != wanted { return Err(bad("PNM raster length mismatch")); }
    let mut out = Vec::new();
    out.try_reserve_exact(wanted).map_err(|_|limit("PNM pixel allocation"))?;
    out.extend_from_slice(samples);
    if little16(shape.format){for x in out.chunks_exact_mut(2){x.swap(0,1);}}
    Ok(out)
}

/// Encode one canonical LF-delimited, comment-free header and exact sample bytes.
pub fn encode(codec: &str, shape: VideoShape, pixels: &[u8]) -> Result<Vec<u8>> {
    let tag = magic(codec, shape.format)?;
    let raster = shape.bytes()?;
    if pixels.len() != raster { return Err(bad("PNM pixel length mismatch")); }
    // Form the dimensions without allocating a temporary String. Even two
    // decimal u32::MAX dimensions fit this fixed buffer with magic and maxval.
    let mut header = [0u8; 32];
    let mut cursor = Cursor::new(&mut header[..]);
    cursor.write_all(tag).and_then(|_| write!(cursor, "\n{} {}\n{}\n", shape.width, shape.height, maxval(shape.format)))
        .map_err(|_|MediaError::new(ErrorKind::Internal, "PNM header buffer too small"))?;
    let header_len = cursor.position() as usize;
    let n = header_len.checked_add(raster).filter(|&v|v <= MAX_CODED_VIDEO_BYTES)
        .ok_or_else(||limit("coded PNM limit"))?;
    let mut out = Vec::new();
    out.try_reserve_exact(n).map_err(|_|limit("coded PNM allocation"))?;
    out.extend_from_slice(&header[..header_len]);
    out.extend_from_slice(pixels);
    if little16(shape.format){for x in out[header_len..].chunks_exact_mut(2){x.swap(0,1);}}
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn gray(w: u32, h: u32) -> VideoShape { VideoShape { width:w, height:h, format:PixelId::Gray8 } }
    fn rgb(w: u32, h: u32) -> VideoShape { VideoShape { width:w, height:h, format:PixelId::Rgb24 } }

    #[test]
    fn exact_sixteen_bit_wire(){
        for (codec,le,be,n) in [("pgm",PixelId::Gray16Le,PixelId::Gray16Be,2),("ppm",PixelId::Rgb48Le,PixelId::Rgb48Be,6)]{
            let l=VideoShape{width:1,height:1,format:le};let b=VideoShape{format:be,..l};
            let raw:Vec<u8>=(0..n).map(|i| (i*37+10) as u8).collect();
            let wire=encode(codec,l,&raw).unwrap(); let mut swapped=raw.clone();for x in swapped.chunks_exact_mut(2){x.swap(0,1);}
            assert!(wire.ends_with(&swapped));assert_eq!(wire,encode(codec,b,&swapped).unwrap());
            assert_eq!(decode(codec,&wire,l).unwrap(),raw);assert_eq!(decode(codec,&wire,b).unwrap(),swapped);
        }
    }
    #[test]
    fn canonical_goldens_validate_width_height_and_raster_order() {
        let g = b"P5\n2 2\n255\n\x00\x80\xff\x07";
        let c = b"P6\n2 1\n255\n\xff\x00\x80\x01\x02\x03";
        for (codec,shape,coded,raster) in [
            ("pgm",gray(2,2),g.as_slice(),&[0,128,255,7][..]),
            ("ppm",rgb(2,1),c.as_slice(),&[255,0,128,1,2,3][..]),
        ] {
            assert_eq!(decode(codec,coded,shape).unwrap(),raster);
            assert_eq!(encode(codec,shape,raster).unwrap(),coded);
        }
        assert!(decode("pgm",g,gray(1,4)).is_err());
        assert!(encode("ppm",rgb(2,2),&[0;11]).is_err());
        assert!(encode("pgm",rgb(1,1),&[0;3]).is_err());
        assert!(decode("pbm",b"P4\n1 1\n\x80",gray(1,1)).is_err());
    }

    #[test]
    fn comments_and_mixed_separators_are_header_only() {
        // Adjacent comment after a field, CR, CRLF, tab and vertical tab.
        let coded = b"P6#dimensions\r\n\t2#columns\r\x0b1\x0c#maximum\n255 \x23\x0a\x20\x00\xff\x80";
        assert_eq!(decode("ppm",coded,rgb(2,1)).unwrap(),b"#\n \x00\xff\x80");
        for first in 0u8..=255 {
            let mut coded=b"P5\n1 1\n255\r".to_vec(); coded.push(first);
            assert_eq!(decode("pgm",&coded,gray(1,1)).unwrap(),[first]);
        }
        assert!(decode("pgm",b"P5\n1 1\n255\r\nX",gray(1,1)).is_err());
        assert!(decode("pgm",b"P5\n1 1\n255#comment\nX",gray(1,1)).is_err());
    }

    #[test]
    fn truncation_trailing_bytes_and_bad_tokens_are_never_pixels() {
        let g=b"P5\n1 1\n255\nQ";
        for end in 0..g.len() { assert!(decode("pgm",&g[..end],gray(1,1)).is_err()); }
        for invalid in [b"P2\n1 1\n255\nQ".as_slice(), b"P51 1 255 Q", b"P5 1+1 255 Q", b"P5 1 1 255XQ",
                        b"P5 -1 1 255 Q", b"P5 1 0 255 Q", b"P5 1 1 0 Q", b"P5 1 1 65536 Q",
                        b"P5 1 1 255 QQ", b"P5 1 1 255 QP5 1 1 255 Z", b"P5 #unterminated"] {
            assert!(decode("pgm",invalid,gray(1,1)).is_err(),"{invalid:?}");
        }
        for max in [1,254,256,65535] {
            let s=format!("P5 1 1 {max} Q");
            assert_eq!(decode("pgm",s.as_bytes(),gray(1,1)).unwrap_err().kind,ErrorKind::Unsupported);
        }
    }

    #[test]
    fn hard_limits_and_last_allowed_separator() {
        let suffix=b"\n1 1 255\n";
        let mut header=b"P5 #".to_vec(); header.resize(MAX_HEADER-suffix.len(),b'x'); header.extend_from_slice(suffix);
        assert_eq!(header.len(),MAX_HEADER);
        header.push(b'Z');
        assert_eq!(decode("pgm",&header,gray(1,1)).unwrap(),b"Z");
        header.insert(4,b'q'); assert_eq!(decode("pgm",&header,gray(1,1)).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!(decode("pgm",b"P5 00000000001 1 255 X",gray(1,1)).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert!(decode("pgm",b"P5 4294967296 1 255 X",gray(1,1)).is_err());
        assert_eq!(decode("ppm",b"P6 4096 4096 255 X",rgb(1,1)).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert!(encode("pgm",gray(4097,1),&[]).is_err());
    }
}
