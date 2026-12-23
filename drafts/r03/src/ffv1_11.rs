//! Independent MIT-licensed codec_ffv1 engine, restricted to legacy
//! self-describing keyframes (version 0/1 range coder type 1, YUV420p8);
//! no config record, CRC, alpha, RGB, multi-slice, inter history or container.
use crate::video::VideoShape;
use codec_ffv1::{Decoder, Encoder, Format, Frame, Parameters, Plane};
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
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
pub fn decode(input: &[u8], shape: VideoShape) -> Result<Vec<u8>> {
    if !supported(shape) {
        return Err(unsupported("FFV1 YUV420p8 extent"));
    }
    if input.len() < 2 || input.len() > MAX_PACKET {
        return Err(limit("FFV1 coded extent"));
    }
    let mut dec = Decoder::new();
    let f = dec
        .decode_embedded_420p8_keyframe(input, shape.width, shape.height)
        .map_err(|_| bad("FFV1 legacy strict decode failed"))?;
    let p = dec
        .parameters()
        .ok_or_else(|| bad("FFV1 missing parameters"))?;
    if p.version > 1
        || p.coder_type != 1
        || p.colorspace_type != 0
        || p.bits_per_raw_sample != 8
        || !p.chroma_planes
        || p.log2_h_chroma_subsample != 1
        || p.log2_v_chroma_subsample != 1
        || p.extra_plane
        || !f.keyframe
        || f.width != shape.width
        || f.height != shape.height
        || f.sample_aspect_ratio != (0, 0)
        || f.planes.len() != 3
    {
        return Err(bad("FFV1 decoded profile mismatch"));
    }
    let mut out = Vec::new();
    out.try_reserve_exact(shape.bytes()?)
        .map_err(|_| limit("FFV1 output allocation"))?;
    for (i, p) in f.planes.iter().enumerate() {
        let sz = shape
            .format
            .plane_shape(i, shape.width as usize, shape.height as usize)?;
        if p.width as usize != sz.groups_wide
            || p.height as usize != sz.rows
            || p.data.len() != sz.tight_bytes
        {
            return Err(bad("FFV1 decoded plane extent"));
        }
        for &v in &p.data {
            out.push(u8::try_from(v).map_err(|_| bad("FFV1 output sample exceeds 8 bits"))?);
        }
    }
    Ok(out)
}
pub fn encode(shape: VideoShape, input: &[u8]) -> Result<Vec<u8>> {
    if !supported(shape) {
        return Err(unsupported("FFV1 YUV420p8 extent"));
    }
    if input.len() != shape.bytes()? {
        return Err(bad("FFV1 raw extent"));
    }
    let mut planes = Vec::with_capacity(3);
    let mut pos = 0;
    for i in 0..3 {
        let sz = shape
            .format
            .plane_shape(i, shape.width as usize, shape.height as usize)?;
        let data = input[pos..pos + sz.tight_bytes]
            .iter()
            .map(|&v| u16::from(v))
            .collect();
        pos += sz.tight_bytes;
        planes.push(Plane {
            width: sz.groups_wide as u32,
            height: sz.rows as u32,
            data,
        });
    }
    let params = Parameters::from_format(&Format {
        version: 1,
        coder_type: 1,
        ec: 0,
        ..Default::default()
    })
    .map_err(|_| bad("FFV1 encoder profile"))?;
    let enc = Encoder::new(params).map_err(|_| bad("FFV1 encoder init"))?;
    if enc.configuration_record().is_some() {
        return Err(bad("FFV1 unexpected config record"));
    }
    let pkt = enc
        .encode_frame(
            &Frame {
                keyframe: true,
                width: shape.width,
                height: shape.height,
                sample_aspect_ratio: (0, 0),
                planes,
            },
            true,
            shape.width,
            shape.height,
        )
        .map_err(|_| bad("FFV1 legacy encode failed"))?;
    if pkt.len() < 2 || pkt.len() > MAX_PACKET {
        return Err(limit("FFV1 output coded extent"));
    }
    Ok(pkt)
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
    fn exact_roundtrip_odd_geometry() {
        let shape = s(17, 19);
        let raw: Vec<u8> = (0..shape.bytes().unwrap())
            .map(|i| (i * 37) as u8)
            .collect();
        let p = encode(shape, &raw).unwrap();
        assert_eq!(decode(&p, shape).unwrap(), raw);
        assert!(decode(&p[..p.len() / 2], shape).is_err());
    }
    #[test]
    fn shape_and_extent_rejected() {
        assert!(!supported(s(2048, 1024)));
        assert!(encode(s(16, 16), &[7; 3]).is_err());
        assert!(decode(&[0], s(16, 16)).is_err());
    }
}
