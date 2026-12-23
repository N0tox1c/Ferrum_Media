//! Bounded profile 0 and profile 2 (10/12-bit) VP9 independently decodable, shown keyframes only.
//! Single packet, no superframe, references, render resize or color conversion.
//! Source engine is a separately pinned Rust implementation; uncompressed
//! prefix preflight follows WebM VP9 bitstream specification section 6.2.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
use rusty_vp9::{Error, Vp9Decoder, Vp9Encoder, Vp9EncoderConfig};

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
    matches!(shape.format,PixelId::Yuv420p8|PixelId::Yuv420p10Le|PixelId::Yuv420p12Le|PixelId::Yuv422p8|PixelId::Yuv444p8|PixelId::Yuv444p12Le|PixelId::Yuv422p10Le)
        && shape.bytes().is_ok()
        && shape.width as usize * shape.height as usize <= MAX_PIXELS
}
pub(crate) fn bit_depth(s:VideoShape)->u32{match s.format{PixelId::Yuv420p10Le|PixelId::Yuv422p10Le=>10,PixelId::Yuv420p12Le|PixelId::Yuv444p12Le=>12,_=>8}}
pub(crate) fn prefix_bits(s:VideoShape)->u32{match s.format{
    PixelId::Yuv422p8|PixelId::Yuv444p8=>2,
    PixelId::Yuv444p12Le|PixelId::Yuv422p10Le=>3,_ if bit_depth(s)>8=>1,_=>0}}
pub(crate) fn subsampling(s:VideoShape)->(u32,u32){match s.format{
    PixelId::Yuv422p8|PixelId::Yuv422p10Le=>(1,0),PixelId::Yuv444p8|PixelId::Yuv444p12Le=>(0,0),_=>(1,1)}}
pub(crate) fn extra_profile_bit(s:VideoShape)->bool{prefix_bits(s)==3}
pub(crate) fn explicit_chroma(s:VideoShape)->bool{prefix_bits(s)&2!=0}
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}
impl Bits<'_> {
    fn take(&mut self, n: usize) -> Result<u32> {
        let mut v = 0;
        for _ in 0..n {
            let b = self
                .data
                .get(self.pos / 8)
                .ok_or_else(|| bad("VP9 truncated header"))?;
            v = (v << 1) | u32::from((b >> (7 - self.pos % 8)) & 1);
            self.pos += 1;
        }
        Ok(v)
    }
}
fn preflight(input: &[u8], shape: VideoShape) -> Result<()> {
    if !supported(shape) {
        return Err(unsupported("VP9 format/geometry outside keyframe profile"));
    }
    if input.len() > MAX_PACKET {
        return Err(limit("VP9 coded extent"));
    }
    if let Some(&m) = input.last() {
        if m & 0xe0 == 0xc0 {
            let n = 2 + usize::from((m & 7) + 1) * usize::from(((m >> 3) & 3) + 1);
            if input.len() >= n && input[input.len() - n] == m {
                return Err(unsupported("VP9 superframe outside profile"));
            }
        }
    }
    let mut b = Bits {
        data: input,
        pos: 0,
    };
    if b.take(2)? != 2 {
        return Err(bad("VP9 frame marker"));
    }
    if b.take(2)? != prefix_bits(shape) || (extra_profile_bit(shape)&&b.take(1)?!=0) || b.take(1)? != 0 || b.take(1)? != 0 || b.take(1)? != 1 {
        return Err(unsupported("VP9 not selected profile shown keyframe"));
    }
    b.take(1)?; // error resilience
    if b.take(24)? != 0x498342 {
        return Err(bad("VP9 sync code"));
    }
    if bit_depth(shape)>8 && b.take(1)?!=u32::from(bit_depth(shape)==12){return Err(unsupported("VP9 bit depth differs from negotiated profile"));}
    if b.take(3)? != 1 || b.take(1)? != 0 {
        return Err(unsupported("VP9 only BT.601 matrix, limited range"));
    }
    if explicit_chroma(shape) {
        if (b.take(1)?,b.take(1)?)!=subsampling(shape)||b.take(1)?!=0{return Err(unsupported("VP9 chroma syntax differs from negotiated profile"))}
    }
    let w = b.take(16)? + 1;
    let h = b.take(16)? + 1;
    if (w, h) != (shape.width, shape.height) {
        return Err(bad("VP9 declared geometry mismatch"));
    }
    if b.take(1)? != 0 {
        if (b.take(16)? + 1, b.take(16)? + 1) != (w, h) {
            return Err(unsupported("VP9 render size differs from coded size"));
        }
    }
    Ok(())
}
pub fn decode(input: &[u8], shape: VideoShape) -> Result<Vec<u8>> {
    preflight(input, shape)?;
    let mut dec = Vp9Decoder::new();
    dec.push(input, None)
        .map_err(|_| bad("VP9 packet rejected"))?;
    let f = dec
        .next_frame()
        .map_err(|_| bad("VP9 keyframe decode failed"))?;
    if (
        f.width,
        f.height,
        f.bit_depth,
        f.subsampling_x,
        f.subsampling_y,
    ) != (shape.width, shape.height, bit_depth(shape), subsampling(shape).0, subsampling(shape).1)
        || f.planes.len() != 3
        || f.strides.len() != 3
        || f.pts.is_some()
    {
        return Err(bad("VP9 decoded geometry/chroma/timing mismatch"));
    }
    let n = shape.bytes()?;
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| limit("VP9 output allocation"))?;
    for i in 0..3 {
        let p = shape
            .format
            .plane_shape(i, shape.width as usize, shape.height as usize)?;
        if f.strides[i] != p.row_bytes || f.planes[i].len() != p.tight_bytes {
            return Err(bad("VP9 plane extent mismatch"));
        }
        out.extend_from_slice(&f.planes[i]);
    }
    if !matches!(dec.next_frame(), Err(Error::Again)) {
        return Err(bad("VP9 extra frame"));
    }
    dec.flush();
    if !matches!(dec.next_frame(), Err(Error::Eof)) {
        return Err(bad("VP9 drain mismatch"));
    }
    Ok(out)
}

/// Fixed-qindex, intra-only, no lookahead or adaptive time budget encoding.
pub fn supports_encode(shape: VideoShape) -> bool {
    shape.format==PixelId::Yuv420p8 && supported(shape)
        && shape.width >= 16
        && shape.height >= 16
        && shape.width <= 512
        && shape.height <= 512
}
pub fn encode(shape: VideoShape, raw: &[u8]) -> Result<Vec<u8>> {
    if !supports_encode(shape) {
        return Err(unsupported(
            "VP9 encode geometry outside bounded keyframe profile",
        ));
    }
    if raw.len() != shape.bytes()? {
        return Err(bad("VP9 source extent mismatch"));
    }
    let y = shape
        .format
        .plane_shape(0, shape.width as usize, shape.height as usize)?;
    let c = shape
        .format
        .plane_shape(1, shape.width as usize, shape.height as usize)?;
    let (a, rest) = raw.split_at(y.tight_bytes);
    let (u, v) = rest.split_at(c.tight_bytes);
    let mut enc = Vp9Encoder::default();
    enc.configure(&Vp9EncoderConfig {
        qindex: Some(64),
        lag: Some(0),
        dispatch_budget_ms: Some(0.),
        speed: Some(4),
        keyframe_interval: Some(1),
        chain: Some(false),
        ..Default::default()
    })
    .map_err(|_| bad("VP9 encoder configuration rejected"))?;
    enc.push_frame(
        [a, u, v],
        [y.row_bytes, c.row_bytes, c.row_bytes],
        shape.width,
        shape.height,
    )
    .map_err(|_| bad("VP9 keyframe encode failed"))?;
    let p = enc
        .next_packet()
        .map_err(|_| bad("VP9 encoder produced no packet"))?;
    if !p.keyframe || p.pts.is_some() {
        return Err(bad("VP9 encoder packet flags/timing mismatch"));
    }
    if !matches!(enc.next_packet(), Err(Error::Again)) {
        return Err(bad("VP9 encoder produced extra packet"));
    }
    enc.flush();
    if !matches!(enc.next_packet(), Err(Error::Eof)) {
        return Err(bad("VP9 encoder drain mismatch"));
    }
    preflight(&p.data, shape)?;
    Ok(p.data)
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
    fn header(w: u32, h: u32) -> Vec<u8> {
        let mut bits = Vec::new();
        for (v, n) in [
            (2, 2),
            (0, 2),
            (0, 1),
            (0, 1),
            (1, 1),
            (0, 1),
            (0x498342, 24),
            (1, 3),
            (0, 1),
            (w - 1, 16),
            (h - 1, 16),
            (0, 1),
        ] {
            for i in (0..n).rev() {
                bits.push(((v >> i) & 1) as u8);
            }
        }
        bits.resize(bits.len().div_ceil(8) * 8, 0);
        bits.chunks_exact(8)
            .map(|p| p.iter().fold(0, |v, b| (v << 1) | b))
            .collect()
    }
    #[test]
    fn header_geometry_checked_before_engine() {
        let b = header(17, 19);
        assert!(preflight(&b, s(17, 19)).is_ok());
        assert!(preflight(&b, s(16, 19)).is_err());
        assert!(preflight(&b, s(4096, 4096)).is_err());
        for i in 0..b.len() {
            assert!(preflight(&b[..i], s(17, 19)).is_err());
        }
        assert!(decode(&b, s(17, 19)).is_err());
    }
    #[test]
    fn encode_scope_and_extent() {
        assert!(!supports_encode(s(15, 16)));
        assert!(!supports_encode(VideoShape{format:PixelId::Yuv420p10Le,..s(16,16)}));
        assert!(!supports_encode(s(513, 16)));
        assert!(encode(s(16, 16), &[0; 7]).is_err());
        let packet = encode(s(16, 16), &[128; 384]).unwrap();
        let pixels = decode(&packet, s(16, 16)).unwrap();
        assert_eq!(pixels.len(), 384);
        assert!(pixels.iter().all(|v| v.abs_diff(128) <= 3));
    }
    #[test]
    fn registry_metadata_negotiation_and_timing() {
        use fm_core::{
            codec::{Decoder, Encoder, PullOutcome, PushOutcome},
            frame::{ColorRange, Matrix, Primaries, Transfer},
            params::{CodecParams, CodedSize, MediaParams, VideoParams},
            provider::{BackendPolicy, Direction, Instance, OpenConfig},
            registry::{MediaKind, Provider},
            stream::StreamOptions,
            Epoch, Frame, MemoryBudget, SharedBytes, StreamId, TimeBase, Timestamp,
        };
        let clock = TimeBase::new(1, 25).unwrap();
        let cfg = |shape: VideoShape, direction: Direction| {
            OpenConfig::new(
                fm_core::StreamDesc::new(
                    StreamId(3),
                    Epoch(1),
                    MediaKind::Video,
                    "vp9",
                    StreamOptions {
                        time_base: Some(clock),
                        params: Some(CodecParams {
                            media: MediaParams::Video(VideoParams {
                                coded: Some(CodedSize {
                                    width: shape.width,
                                    height: shape.height,
                                }),
                                pixel_id: Some(shape.format),
                                nominal_fps: None,
                            }),
                            coding: Default::default(),
                        }),
                        ..Default::default()
                    },
                )
                .unwrap(),
                direction,
                BackendPolicy::Exact(Provider::NativeRust),
                1,
            )
            .unwrap()
        };
        let budget = MemoryBudget::new(65536);
        let cat = crate::catalog(&budget).unwrap();
        assert!(cat.select(&cfg(s(15, 16), Direction::Encode)).is_err());
        assert!(cat.select(&cfg(s(1024, 1024), Direction::Encode)).is_err());
        assert!(cat.select(&cfg(s(2048, 1024), Direction::Decode)).is_err());
        let shape = s(16, 16);
        let pts = Timestamp::new(-7, clock);
        let duration = Timestamp::new(1, clock);
        let Instance::Encode(mut enc) = cat
            .select(&cfg(shape, Direction::Encode))
            .unwrap()
            .open()
            .unwrap()
            .instance
        else {
            panic!("encoder")
        };
        let Instance::Decode(mut dec) = cat
            .select(&cfg(shape, Direction::Decode))
            .unwrap()
            .open()
            .unwrap()
            .instance
        else {
            panic!("decoder")
        };
        let frame = crate::video::canonical_frame(
            shape,
            "vp9",
            StreamId(3),
            Epoch(1),
            Some(pts),
            Some(duration),
            SharedBytes::copy_from_slice(&budget, &[128; 384]).unwrap(),
        )
        .unwrap();
        assert!(matches!(enc.push(frame).unwrap(), PushOutcome::Accepted));
        let PullOutcome::Item(p) = enc.pull().unwrap() else {
            panic!("packet")
        };
        assert_eq!((p.pts(), p.duration()), (Some(pts), Some(duration)));
        assert!(p.flags().key);
        assert!(matches!(dec.push(p).unwrap(), PushOutcome::Accepted));
        let PullOutcome::Item(frame) = dec.pull().unwrap() else {
            panic!("frame")
        };
        assert_eq!((frame.pts(), frame.duration()), (Some(pts), Some(duration)));
        let Frame::Video(v) = frame else {
            panic!("video frame")
        };
        let c = v.desc().color;
        assert_eq!(
            (c.matrix, c.range, c.primaries, c.transfer),
            (
                Matrix::Bt601,
                ColorRange::Limited,
                Primaries::Unspecified,
                Transfer::Unspecified
            )
        );
        assert!(crate::video::copy_tight(&v, shape)
            .unwrap()
            .iter()
            .all(|v| v.abs_diff(128) <= 3));
    }

    #[test]
    fn packet_profile_strict() {
        let mut b = header(16, 16);
        b[0] |= 0x04;
        assert!(preflight(&b, s(16, 16)).is_err());
        let mut b = header(16, 16);
        b[4] |= 0x10;
        assert!(preflight(&b, s(16, 16)).is_err());
        let mut b = header(16, 16);
        b.extend_from_slice(&[0xc0, 10, 0xc0]);
        assert!(preflight(&b, s(16, 16)).is_err());
    }
}
