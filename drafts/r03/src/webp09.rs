//! Simple WebP lossless still-image profile (Google WebP RIFF and VP8L specs).
//! Independent Rust image-webp backend. No animation, metadata, VP8 lossy,
//! or extended VP8X framing. Packed RGB24/RGBA8 (straight alpha).
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
use image_webp::{ColorType, DecodingError, WebPDecoder, WebPEncoder};
use std::io::{Cursor, Write};

const MAX_PIXELS: usize = 2 * 1024 * 1024;
const MAX_MEMORY: usize = 96 * 1024 * 1024;
fn bad(s: &'static str) -> MediaError {
    MediaError::new(ErrorKind::InvalidData, s)
}
fn unsupported(s: &'static str) -> MediaError {
    MediaError::new(ErrorKind::Unsupported, s)
}
fn limit(s: &'static str) -> MediaError {
    MediaError::new(ErrorKind::ResourceLimit, s)
}

fn layout(shape: VideoShape) -> Result<(usize, usize)> {
    let c = match shape.format {
        PixelId::Rgb24 => 3,
        PixelId::Rgba8 => 4,
        _ => return Err(unsupported("WebP RGB24/RGBA8 only")),
    };
    let n = shape.bytes()?;
    if n / c > MAX_PIXELS {
        return Err(limit("WebP profile pixel limit"));
    }
    Ok((c, n))
}
pub fn supported(shape: VideoShape) -> bool {
    layout(shape).is_ok()
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
fn inspect(data: &[u8], shape: VideoShape) -> Result<()> {
    layout(shape)?;
    if data.len() > crate::MAX_CODED_VIDEO_BYTES {
        return Err(limit("WebP coded limit"));
    }
    if data.len() < 25 || &data[..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return Err(bad("WebP RIFF header"));
    }
    if le32(&data[4..8]) as usize != data.len() - 8 {
        return Err(bad("WebP RIFF size mismatch"));
    }
    if &data[12..16] != b"VP8L" {
        return Err(unsupported("WebP simple VP8L still only"));
    }
    let n = le32(&data[16..20]) as usize;
    if n < 5 || n.checked_add(n % 2) != Some(data.len() - 20) {
        return Err(bad("WebP sole chunk extent mismatch"));
    }
    if n % 2 == 1 && data[data.len() - 1] != 0 {
        return Err(bad("WebP nonzero padding"));
    }
    if data[20] != 0x2f {
        return Err(bad("WebP VP8L signature"));
    }
    let bits = le32(&data[21..25]);
    let w = (bits & 0x3fff) + 1;
    let h = ((bits >> 14) & 0x3fff) + 1;
    if bits >> 29 != 0 {
        return Err(unsupported("WebP VP8L version"));
    }
    if (w, h) != (shape.width, shape.height) {
        return Err(bad("WebP geometry mismatch"));
    }
    Ok(())
}
fn zeroed(n: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| limit("WebP output allocation"))?;
    out.resize(n, 0);
    Ok(out)
}
pub fn decode(data: &[u8], shape: VideoShape) -> Result<Vec<u8>> {
    let (c, n) = layout(shape)?;
    inspect(data, shape)?;
    let mut decoder =
        WebPDecoder::new(Cursor::new(data)).map_err(|_| bad("WebP decoder rejected headers"))?;
    decoder.set_memory_limit(MAX_MEMORY);
    if decoder.dimensions() != (shape.width, shape.height) {
        return Err(bad("WebP decoder geometry mismatch"));
    }
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    // VP8L's alpha hint is not authoritative. Decode the same compressed
    // stream as RGBA even when the optional alpha hint says opaque.
    if channels == 3 {
        let mut hinted = Vec::new();
        hinted
            .try_reserve_exact(data.len())
            .map_err(|_| limit("WebP alpha scratch"))?;
        hinted.extend_from_slice(data);
        hinted[24] |= 0x10;
        // A false alpha hint may be present even in a valid stream. Treat
        // only the independently decoded RGBA values as authoritative.
        let mut rgba = WebPDecoder::new(Cursor::new(hinted.as_slice()))
            .map_err(|_| bad("WebP RGBA headers"))?;
        rgba.set_memory_limit(MAX_MEMORY);
        return unpack(&mut rgba, c, n);
    }
    unpack(&mut decoder, c, n)
}
fn unpack<R: std::io::BufRead + std::io::Seek>(
    decoder: &mut WebPDecoder<R>,
    c: usize,
    n: usize,
) -> Result<Vec<u8>> {
    if !decoder.has_alpha() {
        return Err(bad("WebP RGBA decoder did not select alpha"));
    }
    let mut rgba = zeroed(n / c * 4)?;
    decoder.read_image(&mut rgba).map_err(|e| match e {
        DecodingError::ImageTooLarge => limit("WebP decoder work limit"),
        _ => bad("WebP lossless decoding failed"),
    })?;
    if c == 4 {
        return Ok(rgba);
    }
    if rgba.chunks_exact(4).any(|p| p[3] != 255) {
        return Err(unsupported("WebP nonopaque image needs RGBA output"));
    }
    let mut out = zeroed(n)?;
    for (dst, src) in out.chunks_exact_mut(3).zip(rgba.chunks_exact(4)) {
        dst.copy_from_slice(&src[..3]);
    }
    Ok(out)
}
struct Bounded(Vec<u8>);
impl Write for Bounded {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() > crate::MAX_CODED_VIDEO_BYTES - self.0.len() {
            return Err(std::io::Error::other("WebP coded limit"));
        }
        self.0
            .try_reserve(data.len())
            .map_err(|_| std::io::Error::other("WebP allocation"))?;
        self.0.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
pub fn encode(shape: VideoShape, raw: &[u8]) -> Result<Vec<u8>> {
    let (c, n) = layout(shape)?;
    if n != raw.len() {
        return Err(bad("WebP input extent"));
    }
    let mut output = Bounded(Vec::new());
    WebPEncoder::new(&mut output)
        .encode(
            raw,
            shape.width,
            shape.height,
            if c == 4 {
                ColorType::Rgba8
            } else {
                ColorType::Rgb8
            },
        )
        .map_err(|_| bad("WebP lossless encoding failed"))?;
    inspect(&output.0, shape)?;
    Ok(output.0)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn s(w: u32, h: u32, format: PixelId) -> VideoShape {
        VideoShape {
            width: w,
            height: h,
            format,
        }
    }
    #[test]
    fn exact_rgba_including_hidden_rgb_and_false_alpha_hint() {
        let shape = s(3, 1, PixelId::Rgba8);
        let pixels = [7, 8, 9, 0, 20, 30, 40, 255, 1, 2, 3, 200];
        let mut encoded = encode(shape, &pixels).unwrap();
        assert_eq!(decode(&encoded, shape).unwrap(), pixels);
        encoded[24] &= !0x10;
        assert_eq!(decode(&encoded, shape).unwrap(), pixels);
        assert!(decode(&encoded, s(3, 1, PixelId::Rgb24)).is_err());
    }
    #[test]
    fn rgb_roundtrip_and_opaque_rgba() {
        let shape = s(7, 3, PixelId::Rgb24);
        let pixels: Vec<u8> = (0..63).map(|i| (i * 31) as u8).collect();
        let data = encode(shape, &pixels).unwrap();
        assert_eq!(decode(&data, shape).unwrap(), pixels);
        let rgba = decode(&data, s(7, 3, PixelId::Rgba8)).unwrap();
        assert!(rgba
            .chunks_exact(4)
            .zip(pixels.chunks_exact(3))
            .all(|(p, r)| p[..3] == *r && p[3] == 255));
    }
    #[test]
    fn extent_and_metadata_rejected() {
        let shape = s(1, 1, PixelId::Rgb24);
        let data = encode(shape, &[1, 2, 3]).unwrap();
        for n in 0..data.len() {
            assert!(decode(&data[..n], shape).is_err());
        }
        let mut extra = data.clone();
        extra.extend_from_slice(b"EXIF\0\0\0\0");
        let len = (extra.len() - 8) as u32;
        extra[4..8].copy_from_slice(&len.to_le_bytes());
        assert!(decode(&extra, shape).is_err());
        assert!(decode(&data, s(2, 1, PixelId::Rgb24)).is_err());
        assert!(encode(shape, &[1]).is_err());
        assert!(!supported(s(4096, 4096, PixelId::Rgb24)));
    }
}
