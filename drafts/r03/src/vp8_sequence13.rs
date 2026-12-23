//! Low-delay VP8 version 0. One shown frame per packet, fixed geometry,
//! one backend and last, golden and alt-ref buffers for the lifetime of an epoch.
use crate::video::{canonical_frame, copy_tight, VideoShape};
use fabric_vp8::Decoder as DecoderEngine;
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags, PacketHeader};
use fm_core::params::{FrameRate, MediaParams};
use fm_core::provider::{CatalogBuilder, DecodeFactory, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend};
use fm_core::{
    Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId,
    TimeBase, Timestamp,
};

pub const MAX_FRAMES: usize = 32;
const MAX_PACKET: usize = 512 * 1024;
const ID: &str = "fabric_vp8.vp8.sequence.decode";
fn bad(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::InvalidData, m)
}
fn unsupported(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::Unsupported, m)
}
fn limit(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::ResourceLimit, m)
}
fn state(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::InvalidState, m)
}
fn clock() -> TimeBase {
    TimeBase::new(1, 25).unwrap()
}
fn profile(s: VideoShape) -> bool {
    s.format == PixelId::Yuv420p8 && (16..=320).contains(&s.width) && (16..=240).contains(&s.height)
}
fn shape_for(c: &OpenConfig) -> Option<VideoShape> {
    let s = c.stream();
    if c.direction() != Direction::Decode
        || c.threads() != 1
        || c.options().is_some()
        || s.kind() != MediaKind::Video
        || s.codec_name() != "vp8"
        || s.time_base() != Some(clock())
        || s.extradata().is_some()
        || s.codec_tag().is_some()
        || !s.metadata().is_empty()
        || !s.side_data().is_empty()
    {
        return None;
    }
    let p = s.params()?;
    if p.coding != Default::default() {
        return None;
    }
    let MediaParams::Video(v) = &p.media else {
        return None;
    };
    if v.nominal_fps != FrameRate::new(25, 1).ok() {
        return None;
    }
    let z = v.coded?;
    let shape = VideoShape {
        width: z.width,
        height: z.height,
        format: v.pixel_id?,
    };
    profile(shape).then_some(shape)
}
fn header(data: &[u8], s: VideoShape, refs: u8) -> Result<(bool, u8)> {
    if data.len() > MAX_PACKET {
        return Err(limit("VP8 packet cap"));
    }
    let h = data.get(..3).ok_or_else(|| bad("VP8 short frame tag"))?;
    let tag = u32::from_le_bytes([h[0], h[1], h[2], 0]);
    if tag & 0x1e != 0x10 {
        return Err(unsupported("VP8 only shown version 0 frames"));
    }
    let key = tag & 1 == 0;
    let offset = if key {
        let hdr = data
            .get(3..10)
            .ok_or_else(|| bad("VP8 short keyframe header"))?;
        if hdr[..3] != [0x9d, 1, 0x2a] {
            return Err(bad("VP8 sync code"));
        }
        let w = u16::from_le_bytes([hdr[3], hdr[4]]);
        let h = u16::from_le_bytes([hdr[5], hdr[6]]);
        if (u32::from(w), u32::from(h)) != (s.width, s.height) {
            return Err(unsupported("VP8 dimension/scale change"));
        }
        10
    } else {
        if refs == 0 {
            return Err(bad("VP8 first frame must be key"));
        }
        3
    };
    let n = (tag >> 5) as usize;
    if n == 0 || n >= data.len() - offset {
        return Err(bad("VP8 first partition extent"));
    }
    // The first Boolean of a keyframe partition is color_space. The range
    // starts at 255 with probability 128, hence the initial split is 128.
    if key && data[offset] & 0x80 != 0 {
        return Err(unsupported("VP8 reserved color space"));
    }
    Ok((key, 1))
}
fn payload(d: &mut DecoderEngine, s: VideoShape, data: &[u8], _: i64) -> Result<Vec<u8>> {
    let f = d
        .decode(data)
        .map_err(|_| bad("VP8 compressed frame rejected"))?
        .ok_or_else(|| bad("VP8 expected one picture"))?;
    let w = s.width as usize;
    let h = s.height as usize;
    let cw = w.div_ceil(2);
    let ch = h.div_ceil(2);
    if (
        f.width,
        f.height,
        f.y_stride,
        f.uv_stride,
        f.horizontal_scale,
        f.vertical_scale,
    ) != (w, h, w, cw, 0, 0)
        || f.y.len() != w * h
        || f.u.len() != cw * ch
        || f.v.len() != cw * ch
    {
        return Err(bad("VP8 decoded layout mismatch"));
    }
    let mut out = f.y;
    out.try_reserve_exact(f.u.len() + f.v.len())
        .map_err(|_| limit("VP8 output allocation"))?;
    out.extend_from_slice(&f.u);
    out.extend_from_slice(&f.v);
    Ok(out)
}
struct Native(MemoryBudget);
struct Session {
    shape: VideoShape,
    budget: MemoryBudget,
    dec: DecoderEngine,
    pending: Option<Frame>,
    origin: Option<(StreamId, Epoch, i64)>,
    sent: usize,
    refs: u8,
    ended: bool,
    failed: bool,
}
impl Session {
    fn new(shape: VideoShape, budget: MemoryBudget) -> Self {
        Self {
            shape,
            budget,
            dec: DecoderEngine::new(),
            pending: None,
            origin: None,
            sent: 0,
            refs: 0,
            ended: false,
            failed: false,
        }
    }
}
impl DecodeFactory for Native {
    fn probe(&self, c: &OpenConfig) -> Result<Support> {
        Ok(if shape_for(c).is_some() {
            Support::Supported
        } else {
            Support::Unsupported
        })
    }
    fn open(&self, c: &OpenConfig) -> Result<Box<DecodeBackend>> {
        Ok(Box::new(Session::new(
            shape_for(c).ok_or_else(|| unsupported("VP8 sequence configuration"))?,
            self.0.clone(),
        )))
    }
}
impl CodecBackend<Packet, Frame> for Session {
    fn submit(&mut self, p: &Packet) -> Result<SubmitStatus> {
        if self.failed || self.ended {
            return Err(state("VP8 sequence sealed or failed"));
        }
        if self.pending.is_some() {
            return Ok(SubmitStatus::NeedOutput);
        }
        if self.sent >= MAX_FRAMES {
            return Err(limit("VP8 sequence frame cap"));
        }
        if p.flags().discard
            || p.flags().corrupt
            || !p.metadata().is_empty()
            || !p.side_data().is_empty()
        {
            return Err(unsupported("VP8 unexpected flags/annotations"));
        }
        let pts = p.pts().ok_or_else(|| unsupported("VP8 requires PTS"))?;
        if p.dts() != Some(pts)
            || pts.base() != clock()
            || p.duration() != Some(Timestamp::new(1, clock()))
        {
            return Err(unsupported("VP8 requires contiguous 25 fps PTS/DTS"));
        }
        let id = self.origin.unwrap_or((p.stream(), p.epoch(), pts.ticks()));
        if (id.0, id.1) != (p.stream(), p.epoch())
            || id.2.checked_add(self.sent as i64) != Some(pts.ticks())
        {
            return Err(unsupported("VP8 discontinuity requires reset"));
        }
        pts.ticks()
            .checked_add(1)
            .ok_or_else(|| limit("VP8 endpoint overflow"))?;
        let bytes = p.payload().as_slice();
        let (key, refs) = header(bytes, self.shape, self.refs)?;
        if key != p.flags().key {
            return Err(bad("VP8 key flag disagrees with bitstream"));
        }
        // Actual output charged to shared budget. Backend scratch is bounded by
        // coded size, packet cap and fixed number of reference slots, not charged.
        if self.shape.bytes()? > self.budget.limit().saturating_sub(self.budget.used()) {
            return Err(limit("VP8 output budget"));
        }
        self.failed = true;
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            payload(&mut self.dec, self.shape, bytes, pts.ticks())
        }))
        .map_err(|_| bad("VP8 backend failed"))??;
        self.pending = Some(canonical_frame(
            self.shape,
            "vp8",
            p.stream(),
            p.epoch(),
            p.pts(),
            p.duration(),
            SharedBytes::copy_from_slice(&self.budget, &out)?,
        )?);
        self.origin = Some(id);
        self.sent += 1;
        self.refs = refs;
        self.failed = false;
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Frame>> {
        if self.failed {
            return Err(state("VP8 failed; reset required"));
        }
        Ok(match self.pending.take() {
            Some(f) => PullOutcome::Item(f),
            None if self.ended => PullOutcome::Eof,
            None => PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self) -> Result<()> {
        if self.ended || self.failed {
            return Err(state("VP8 sealed or failed"));
        }
        self.ended = true;
        Ok(())
    }
    fn discard(&mut self, _: Epoch) -> Result<()> {
        *self = Self::new(self.shape, self.budget.clone());
        Ok(())
    }
}
pub fn register(b: &mut CatalogBuilder, budget: &MemoryBudget) -> Result<()> {
    b.register(
        Capability::new(
            ID.into(),
            "vp8".into(),
            vec![],
            MediaKind::Video,
            Operation::Decode,
            Provider::NativeRust,
            "0.1.3".into(),
            0,
            Availability::DeclaredAvailable,
        )?,
        Factory::Decode(Box::new(Native(budget.clone()))),
    )?;
    Ok(())
}
fn fixture_config(s: VideoShape, rate: Option<FrameRate>) -> Result<OpenConfig> {
    use fm_core::params::{CodecParams, CodedSize, VideoParams};
    use fm_core::provider::BackendPolicy;
    use fm_core::stream::StreamOptions;
    OpenConfig::new(
        fm_core::StreamDesc::new(
            StreamId(0),
            Epoch(0),
            MediaKind::Video,
            "vp8",
            StreamOptions {
                time_base: Some(clock()),
                params: Some(CodecParams {
                    media: MediaParams::Video(VideoParams {
                        coded: Some(CodedSize {
                            width: s.width,
                            height: s.height,
                        }),
                        pixel_id: Some(s.format),
                        nominal_fps: rate,
                    }),
                    coding: Default::default(),
                }),
                ..Default::default()
            },
        )?,
        Direction::Decode,
        BackendPolicy::Exact(Provider::NativeRust),
        1,
    )
}
/// Complete packet boundaries: repeat BE32 length followed by exactly one VP8 frame.
pub fn fixture_decode(w: u32, h: u32, count: usize, mut input: &[u8]) -> Result<Vec<u8>> {
    use fm_core::codec::{Decoder, PushOutcome};
    use fm_core::provider::Instance;
    let s = VideoShape {
        width: w,
        height: h,
        format: PixelId::Yuv420p8,
    };
    if !profile(s) || !(1..=MAX_FRAMES).contains(&count) {
        return Err(unsupported("VP8 fixture shape/count"));
    }
    let budget = MemoryBudget::new(16 * 1024 * 1024);
    let cat = crate::catalog(&budget)?;
    let c = fixture_config(s, FrameRate::new(25, 1).ok())?;
    let selected = cat.select(&c)?;
    if selected.capability().id() != ID {
        return Err(state("wrong VP8 sequence provider"));
    }
    let Instance::Decode(mut dec) = selected.open()?.instance else {
        return Err(state("VP8 decoder missing"));
    };
    let mut out = Vec::new();
    out.try_reserve_exact(s.bytes()? * count)
        .map_err(|_| limit("VP8 fixture allocation"))?;
    for i in 0..count {
        let sz = u32::from_be_bytes(
            input
                .get(..4)
                .ok_or_else(|| bad("VP8 missing packet length"))?
                .try_into()
                .unwrap(),
        ) as usize;
        if sz > MAX_PACKET {
            return Err(limit("VP8 fixture packet cap"));
        }
        let data = input
            .get(4..4 + sz)
            .ok_or_else(|| bad("VP8 truncated packet"))?;
        input = &input[4 + sz..];
        let pts = Timestamp::new(i as i64, clock());
        let dur = Timestamp::new(1, clock());
        let key = data.first().is_some_and(|b| b & 1 == 0);
        let p = Packet::new(
            StreamId(0),
            Epoch(0),
            SharedBytes::copy_from_slice(&budget, data)?,
            PacketHeader {
                pts: Some(pts),
                dts: Some(pts),
                duration: Some(dur),
                position: None,
                flags: PacketFlags {
                    key,
                    ..Default::default()
                },
            },
            Default::default(),
        )?;
        if !matches!(dec.push(p).map_err(|e| e.error)?, PushOutcome::Accepted) {
            return Err(state("VP8 unexpectedly blocked"));
        }
        let PullOutcome::Item(Frame::Video(v)) = dec.pull()? else {
            return Err(bad("VP8 missing shown frame"));
        };
        let f = Frame::Video(v);
        if f.pts() != Some(pts)
            || f.duration() != Some(dur)
            || f.stream() != StreamId(0)
            || f.epoch() != Epoch(0)
        {
            return Err(bad("VP8 output identity/timing"));
        }
        if let Frame::Video(v) = f {
            out.extend_from_slice(&copy_tight(&v, s)?);
        }
        if !matches!(dec.pull()?, PullOutcome::NeedInput) {
            return Err(bad("VP8 unexpected output count"));
        }
    }
    if !input.is_empty() {
        return Err(bad("VP8 trailing packet"));
    }
    dec.finish()?;
    if !matches!(dec.pull()?, PullOutcome::Eof) {
        return Err(bad("VP8 unexpected flush output"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    // Deterministic two-frame libvpx gray 64x64 fixture.
    const K: &[u8] = &[
        240, 2, 0, 157, 1, 42, 64, 0, 64, 0, 0, 71, 8, 133, 133, 136, 133, 132, 136, 2, 2, 0, 6,
        112, 73, 217, 111, 84, 22, 164, 37, 226, 0, 254, 104, 0,
    ];
    const P: &[u8] = &[
        209, 1, 0, 5, 16, 172, 0, 24, 0, 24, 88, 47, 244, 0, 8, 142, 128, 0,
    ];
    fn shape() -> VideoShape {
        VideoShape {
            width: 64,
            height: 64,
            format: PixelId::Yuv420p8,
        }
    }
    fn packet(b: &MemoryBudget, d: &[u8], i: i64, epoch: u64) -> Packet {
        let t = Timestamp::new(i, clock());
        Packet::new(
            StreamId(3),
            Epoch(epoch),
            SharedBytes::copy_from_slice(b, d).unwrap(),
            PacketHeader {
                pts: Some(t),
                dts: Some(t),
                duration: Some(Timestamp::new(1, clock())),
                position: None,
                flags: PacketFlags {
                    key: d[0] & 1 == 0,
                    ..Default::default()
                },
            },
            Default::default(),
        )
        .unwrap()
    }
    fn start() -> (Session, MemoryBudget) {
        let b = MemoryBudget::new(1024 * 1024);
        (Session::new(shape(), b.clone()), b)
    }
    #[test]
    fn references_backpressure_and_reset() {
        let (mut s, b) = start();
        let k = packet(&b, K, -2, 7);
        let p = packet(&b, P, -1, 7);
        assert!(s.submit(&p).is_err());
        assert!(matches!(s.submit(&k).unwrap(), SubmitStatus::Accepted));
        assert!(matches!(s.submit(&p).unwrap(), SubmitStatus::NeedOutput));
        let PullOutcome::Item(first) = s.receive().unwrap() else {
            panic!()
        };
        assert_eq!(first.pts(), k.pts());
        assert!(s.submit(&packet(&b, P, 2, 7)).is_err());
        assert!(matches!(s.submit(&p).unwrap(), SubmitStatus::Accepted));
        s.finish().unwrap();
        let PullOutcome::Item(f) = s.receive().unwrap() else {
            panic!()
        };
        assert_eq!(f.pts(), p.pts());
        assert!(matches!(s.receive().unwrap(), PullOutcome::Eof));
        s.discard(Epoch(8)).unwrap();
        assert!(s.submit(&packet(&b, P, 0, 8)).is_err());
        assert!(s.submit(&packet(&b, K, 0, 8)).is_ok());
    }
    #[test]
    fn bounds_flags_and_partition() {
        let mut frame = K.to_vec();
        frame[10] |= 128;
        assert!(header(&frame, shape(), 0).is_err());
        for (index, bit) in [(0, 2), (0, 16), (7, 64), (9, 64)] {
            let mut frame = K.to_vec();
            frame[index] ^= bit;
            assert!(header(&frame, shape(), 0).is_err());
        }
        assert!(header(&K[..10], shape(), 0).is_err());
        let mut over = K.to_vec();
        over.resize(MAX_PACKET + 1, 0);
        assert!(header(&over, shape(), 0).is_err());
    }
}
