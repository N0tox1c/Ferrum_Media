//! Elementary VP8 keyframe decode through the already-admitted independent
//! Rust VP8 engine in image-webp; never wraps the packet as WebP or converts
//! to RGB. Bounded version-0 shown keyframes, YUV420p8 BT601 limited range,
//! no scaling flags, inter pictures, or reference history.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
use image_webp::vp8::Vp8Decoder;
const MAX_PIXELS: usize = 1024 * 1024;
const MAX_PACKET: usize = 4 * 1024 * 1024;
fn bad(s: &'static str) -> MediaError {
    MediaError::new(ErrorKind::InvalidData, s)
}
fn unsupported(s: &'static str) -> MediaError {
    MediaError::new(ErrorKind::Unsupported, s)
}
fn limit(s: &'static str) -> MediaError {
    MediaError::new(ErrorKind::ResourceLimit, s)
}
pub fn supported(shape: VideoShape) -> bool {
    shape.format == PixelId::Yuv420p8
        && shape.bytes().is_ok()
        && shape.width as usize * shape.height as usize <= MAX_PIXELS
}
fn preflight(input: &[u8], shape: VideoShape) -> Result<()> {
    if !supported(shape) {
        return Err(unsupported("VP8 format/geometry outside keyframe profile"));
    }
    if input.len() > MAX_PACKET {
        return Err(limit("VP8 coded size"));
    }
    let hdr = input
        .get(..10)
        .ok_or_else(|| bad("VP8 short keyframe header"))?;
    let tag = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], 0]);
    if tag & 31 != 16 {
        return Err(unsupported("VP8 shown version-zero keyframes only"));
    }
    if hdr[3..6] != [0x9d, 1, 0x2a] {
        return Err(bad("VP8 keyframe signature"));
    }
    let w = u16::from_le_bytes([hdr[6], hdr[7]]);
    let h = u16::from_le_bytes([hdr[8], hdr[9]]);
    if w >> 14 != 0 || h >> 14 != 0 {
        return Err(unsupported("VP8 render scaling flags"));
    }
    if (u32::from(w), u32::from(h)) != (shape.width, shape.height) {
        return Err(bad("VP8 geometry mismatch"));
    }
    let partition = (tag >> 5) as usize;
    if partition == 0 || partition >= input.len() - 10 {
        return Err(bad("VP8 first partition extent"));
    }
    Ok(())
}
pub fn decode(input: &[u8], shape: VideoShape) -> Result<Vec<u8>> {
    preflight(input, shape)?;
    let f = Vp8Decoder::decode_frame(input).map_err(|_| bad("VP8 keyframe decode rejected"))?;
    if (u32::from(f.width), u32::from(f.height)) != (shape.width, shape.height)
        || !f.keyframe
        || !f.for_display
    {
        return Err(bad("VP8 decoded frame attributes mismatch"));
    }
    // RFC 6386 pixel type is a clamping hint, not a transfer/range indicator.
    let mut out = Vec::new();
    out.try_reserve_exact(shape.bytes()?)
        .map_err(|_| limit("VP8 output allocation"))?;
    let (w, h) = (shape.width as usize, shape.height as usize);
    let pw = w.div_ceil(16) * 16;
    let ph = h.div_ceil(16) * 16;
    for (i, p) in [f.ybuf, f.ubuf, f.vbuf].iter().enumerate() {
        let visible = shape.format.plane_shape(i, w, h)?;
        let (stride, rows) = if i == 0 { (pw, ph) } else { (pw / 2, ph / 2) };
        if p.len() != stride * rows || visible.rows > rows || visible.row_bytes > stride {
            return Err(bad("VP8 padded plane extent"));
        }
        for r in 0..visible.rows {
            out.extend_from_slice(&p[r * stride..r * stride + visible.row_bytes]);
        }
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn s(w: u32, h: u32) -> VideoShape {
        VideoShape {
            width: w,
            height: h,
            format: PixelId::Yuv420p8,
        }
    }
    #[test]
    fn strict_header_scope_and_geometry() {
        let b = [0x30, 0, 0, 0x9d, 1, 0x2a, 17, 0, 19, 0, 0, 0];
        assert!(preflight(&b, s(17, 19)).is_ok());
        assert!(preflight(&b, s(16, 19)).is_err());
        assert!(preflight(&b, s(2048, 1024)).is_err());
        for n in 0..b.len() {
            assert!(preflight(&b[..n], s(17, 19)).is_err());
        }
        let mut b = b;
        b[0] |= 1;
        assert!(preflight(&b, s(17, 19)).is_err());
        b[0] = 0x32;
        assert!(preflight(&b, s(17, 19)).is_err());
        b[0] = 0x30;
        b[7] = 0x40;
        assert!(preflight(&b, s(17, 19)).is_err());
    }
    #[test]
    fn rejects_missing_entropy_data() {
        let b = [0x30, 0, 0, 0x9d, 1, 0x2a, 17, 0, 19, 0, 0, 0];
        assert!(decode(&b, s(17, 19)).is_err());
    }
}
