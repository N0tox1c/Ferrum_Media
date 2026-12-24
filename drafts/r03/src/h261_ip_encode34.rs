//! Closed-GOP low-delay H.261 I/P encoder; scoped to the same fixed clock.
use crate::video::{copy_tight, VideoShape};
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags, PacketHeader};
use fm_core::params::{FrameRate, MediaParams};
use fm_core::provider::{CatalogBuilder, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::CodecBackend;
use fm_core::{
    Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId,
    TimeBase, Timestamp,
};
pub const MAX_FRAMES: usize = 32;
const MAX_PACKET: usize = 512 * 1024;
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
    TimeBase::new(1001, 30000).unwrap()
}
fn profile(s: VideoShape) -> bool {
    s.format == PixelId::Yuv420p8 && matches!((s.width, s.height), (176, 144) | (352, 288))
}

use fm_core::provider::EncodeFactory;
use fm_core::session::EncodeBackend;
use oxideav_core::bits::BitReader;
use oxideav_h261::{
    decoder::decode_picture_body,
    encoder::{encode_inter_picture, encode_intra_picture_with_recon},
    mb::Picture,
    picture::{parse_picture_header, SourceFormat},
};
const ENC_ID: &str = "oxideav-h261.h261.ip.encode";
const GOP: usize = 8;
const QP: u32 = 3;
const PROFILE: &str = "closed-gop8";
fn internal(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::Internal, m)
}
fn shape_for(c: &OpenConfig) -> Option<VideoShape> {
    let s = c.stream();
    if c.direction() != Direction::Encode
        || c.threads() != 1
        || c.options().is_some()
        || s.kind() != MediaKind::Video
        || s.codec_name() != "h261"
        || s.time_base() != Some(clock())
        || s.extradata().is_some()
        || s.codec_tag().is_some()
        || !s.metadata().is_empty()
        || !s.side_data().is_empty()
    {
        return None;
    }
    let p = s.params()?;
    if p.coding.level.is_some()
        || p.coding.bitrate_bps.is_some()
        || !matches!(&p.coding.profile,Some(fm_core::params::ProfileId::Named(x)) if x==PROFILE)
    {
        return None;
    }
    let MediaParams::Video(v) = &p.media else {
        return None;
    };
    if v.nominal_fps != FrameRate::new(30000, 1001).ok() {
        return None;
    }
    let z = v.coded?;
    let shape = VideoShape {
        width: z.width,
        height: z.height,
        format: v.pixel_id?,
    };
    (shape.format == PixelId::Yuv420p8 && profile(shape)).then_some(shape)
}

// Closed-loop baseline IP: zero motion vector plus coded residuals.
struct EncoderState {
    reference: Option<Picture>,
    fmt: SourceFormat,
}
impl EncoderState {
    fn encode(&mut self, raw: &[u8], index: usize) -> Result<Vec<u8>> {
        let key = index % GOP == 0;
        let prior = if key {
            None
        } else {
            Some(
                self.reference
                    .as_ref()
                    .ok_or_else(|| internal("missing H261 anchor"))?,
            )
        };
        let (w, h) = self.fmt.dimensions();
        let w = w as usize;
        let n = w * h as usize;
        let (y, uv) = raw.split_at(n);
        let (cb, cr) = uv.split_at(n / 4);
        let tr = (index % 32) as u8;
        let (mut bytes, _) = match prior {
            None => encode_intra_picture_with_recon(self.fmt, y, w, cb, w / 2, cr, w / 2, QP, tr),
            Some(r) => encode_inter_picture(self.fmt, y, w, cb, w / 2, cr, w / 2, QP, tr, r),
        }
        .map_err(|_| internal("H261 bitstream generation"))?;
        // A complete refresh permits a freeze-picture release, matching the
        // conventional H.261 key-picture indication used by FFmpeg.
        if bytes.len() < 4 {
            return Err(internal("H261 short header"));
        }
        if key {
            bytes[3] |= 0x10;
        }
        if bytes.len() > MAX_PACKET {
            return Err(limit("H261 AU cap"));
        }
        let mut br = BitReader::new(&bytes);
        let hdr = parse_picture_header(&mut br).map_err(|_| internal("H261 header"))?;
        if hdr.source_format != self.fmt || hdr.temporal_reference != tr {
            return Err(internal("H261 header geometry/TR"));
        }
        let decoded = decode_picture_body(&mut br, &hdr, &bytes, prior)
            .map_err(|_| internal("H261 self-reconstruction"))?;
        if (decoded.y.len(), decoded.cb.len(), decoded.cr.len()) != (n, n / 4, n / 4) {
            return Err(internal("H261 reconstructed geometry"));
        }
        self.reference = Some(decoded);
        Ok(bytes)
    }
}
fn context(s: VideoShape, _: &MemoryBudget) -> Result<EncoderState> {
    Ok(EncoderState {
        reference: None,
        fmt: if s.width == 176 {
            SourceFormat::Qcif
        } else {
            SourceFormat::Cif
        },
    })
}
fn preflight(s: VideoShape, b: &MemoryBudget) -> Result<()> {
    if s.bytes()? + MAX_PACKET > b.limit().saturating_sub(b.used()) {
        return Err(limit("H261 encoder input/output quota"));
    }
    Ok(())
}
struct Native(MemoryBudget);
struct Session {
    shape: VideoShape,
    budget: MemoryBudget,
    enc: EncoderState,
    pending: Option<Packet>,
    origin: Option<(StreamId, Epoch, i64)>,
    sent: usize,
    ended: bool,
    failed: bool,
}
impl Session {
    fn new(shape: VideoShape, budget: MemoryBudget) -> Result<Self> {
        Ok(Self {
            shape,
            enc: context(shape, &budget)?,
            budget,
            pending: None,
            origin: None,
            sent: 0,
            ended: false,
            failed: false,
        })
    }
}
impl EncodeFactory for Native {
    fn probe(&self, c: &OpenConfig) -> Result<Support> {
        Ok(if shape_for(c).is_some() {
            Support::Supported
        } else {
            Support::Unsupported
        })
    }
    fn open(&self, c: &OpenConfig) -> Result<Box<EncodeBackend>> {
        Ok(Box::new(Session::new(
            shape_for(c).ok_or_else(|| unsupported("unsupported H261 sequence configuration"))?,
            self.0.clone(),
        )?))
    }
}
impl CodecBackend<Frame, Packet> for Session {
    fn submit(&mut self, f: &Frame) -> Result<SubmitStatus> {
        if self.failed || self.ended {
            return Err(state("H261 sequence sealed or failed"));
        }
        if self.pending.is_some() {
            return Ok(SubmitStatus::NeedOutput);
        }
        if self.sent >= MAX_FRAMES {
            return Err(limit("H261 sequence frame cap"));
        }
        let Frame::Video(v) = f else {
            return Err(unsupported("H261 sequence requires CPU video"));
        };
        if v.presentation().is_some()
            || v.desc().color != crate::video::color_for("h261")
            || !f.annotations().side_data().is_empty()
            || !f.annotations().metadata().is_empty()
        {
            return Err(unsupported("H261 sequence cannot signal frame attributes"));
        }
        let pts = f
            .pts()
            .ok_or_else(|| unsupported("H261 sequence requires known PTS"))?;
        if pts.base() != clock() || f.duration() != Some(Timestamp::new(1, clock())) {
            return Err(unsupported(
                "H261 sequence requires exact 30000/1001 fps packet clock",
            ));
        }
        let identity = self.origin.unwrap_or((f.stream(), f.epoch(), pts.ticks()));
        let wanted = identity
            .2
            .checked_add(self.sent as i64)
            .ok_or_else(|| limit("H261 sequence PTS overflow"))?;
        if identity.0 != f.stream() || identity.1 != f.epoch() || pts.ticks() != wanted {
            return Err(unsupported(
                "H261 sequence timestamp/identity discontinuity requires reset",
            ));
        }
        wanted
            .checked_add(1)
            .ok_or_else(|| limit("H261 sequence duration endpoint overflow"))?;
        preflight(self.shape, &self.budget)?;
        let raw = copy_tight(v, self.shape)?;
        self.failed = true;
        let bytes = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.enc.encode(&raw, self.sent)
        }))
        .map_err(|_| internal("H261 encode panic"))??;
        if bytes.is_empty() || bytes.len() > MAX_PACKET {
            return Err(internal("H261 packet extent"));
        }
        let key = self.sent % GOP == 0;
        let packet = Packet::new(
            f.stream(),
            f.epoch(),
            SharedBytes::copy_from_slice(&self.budget, &bytes)?,
            PacketHeader {
                pts: Some(pts),
                dts: Some(pts),
                duration: Some(Timestamp::new(1, clock())),
                flags: PacketFlags {
                    key,
                    ..Default::default()
                },
                ..Default::default()
            },
            Default::default(),
        )?;
        self.pending = Some(packet);
        self.origin = Some(identity);
        self.sent += 1;
        self.failed = false;
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Packet>> {
        if self.failed {
            return Err(state("H261 sequence failed; reset required"));
        }
        Ok(match self.pending.take() {
            Some(p) => PullOutcome::Item(p),
            None if self.ended => PullOutcome::Eof,
            None => PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self) -> Result<()> {
        if self.ended || self.failed {
            return Err(state("H261 sequence sealed or failed"));
        }
        self.failed = true;

        // Direct API emits one packet per submitted frame.
        self.ended = true;
        self.failed = false;
        Ok(())
    }
    fn discard(&mut self, _: Epoch) -> Result<()> {
        self.pending = None;
        self.enc = context(self.shape, &self.budget)?;
        self.origin = None;
        self.sent = 0;
        self.ended = false;
        self.failed = false;
        Ok(())
    }
}
pub fn register(b: &mut CatalogBuilder, budget: &MemoryBudget) -> Result<()> {
    b.register(
        Capability::new(
            ENC_ID.into(),
            "h261".into(),
            vec![],
            MediaKind::Video,
            Operation::Encode,
            Provider::NativeRust,
            "0.0.7".into(),
            1,
            Availability::DeclaredAvailable,
        )?,
        Factory::Encode(Box::new(Native(budget.clone()))),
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
            "h261",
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
                    coding: fm_core::params::CodingHints {
                        profile: Some(fm_core::params::ProfileId::Named(PROFILE.into())),
                        ..Default::default()
                    },
                }),
                ..Default::default()
            },
        )?,
        Direction::Encode,
        BackendPolicy::Exact(Provider::NativeRust),
        1,
    )
}
pub fn fixture_encode(w: u32, h: u32, count: usize, input: &[u8]) -> Result<Vec<u8>> {
    use fm_core::codec::{Encoder, PushOutcome};
    use fm_core::provider::Instance;
    let s = VideoShape {
        width: w,
        height: h,
        format: PixelId::Yuv420p8,
    };
    if !profile(s) || !(1..=MAX_FRAMES).contains(&count) {
        return Err(unsupported("H261 sequence fixture shape/count"));
    }
    let extent = s.bytes()?;
    if extent.checked_mul(count) != Some(input.len()) {
        return Err(unsupported("H261 sequence fixture raw extent"));
    }
    let budget = MemoryBudget::new(16 * 1024 * 1024);
    let cat = crate::catalog(&budget)?;
    let c = fixture_config(s, FrameRate::new(30000, 1001).ok())?;
    let selected = cat.select(&c)?;
    if selected.capability().id() != ENC_ID {
        return Err(internal("wrong H261 encoder"));
    }
    let Instance::Encode(mut enc) = selected.open()?.instance else {
        return Err(internal("H261 sequence encoder missing"));
    };
    let mut out = Vec::new();
    for (i, pixels) in input.chunks_exact(extent).enumerate() {
        let pts = Timestamp::new(i as i64 - 5, clock());
        let f = crate::video::canonical_frame(
            s,
            "h261",
            StreamId(0),
            Epoch(0),
            Some(pts),
            Some(Timestamp::new(1, clock())),
            SharedBytes::copy_from_slice(&budget, pixels)?,
        )?;
        if !matches!(enc.push(f).map_err(|e| e.error)?, PushOutcome::Accepted) {
            return Err(internal("H261 sequence input unexpectedly blocked"));
        }
        let PullOutcome::Item(p) = enc.pull()? else {
            return Err(internal("H261 sequence missing immediate AU"));
        };
        if p.pts() != Some(pts)
            || p.dts() != Some(pts)
            || p.duration() != Some(Timestamp::new(1, clock()))
            || p.stream() != StreamId(0)
            || p.epoch() != Epoch(0)
            || p.flags().key != (i % GOP == 0)
        {
            return Err(internal("H261 sequence packet timing/flags mismatch"));
        }
        if out
            .len()
            .checked_add(p.payload().len())
            .map_or(true, |n| n > MAX_FRAMES * MAX_PACKET)
        {
            return Err(limit("H261 sequence output extent cap"));
        }
        out.try_reserve(4 + p.payload().len())
            .map_err(|_| limit("H261 sequence fixture output allocation"))?;
        out.extend_from_slice(&(p.payload().len() as u32).to_be_bytes());
        out.extend_from_slice(p.payload().as_slice());
        if !matches!(enc.pull()?, PullOutcome::NeedInput) {
            return Err(internal("H261 sequence unexpected output count"));
        }
    }
    enc.finish()?;
    if !matches!(enc.pull()?, PullOutcome::Eof) {
        return Err(internal("H261 sequence unexpected flush data"));
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn s() -> VideoShape {
        VideoShape {
            width: 176,
            height: 144,
            format: PixelId::Yuv420p8,
        }
    }
    #[test]
    fn encoder_backpressure_and_reset() {
        let b = MemoryBudget::new(4 * 1024 * 1024);
        let mut e = Session::new(s(), b.clone()).unwrap();
        let make = |i: i64, ep: u64| {
            crate::video::canonical_frame(
                s(),
                "h261",
                StreamId(2),
                Epoch(ep),
                Some(Timestamp::new(i, clock())),
                Some(Timestamp::new(1, clock())),
                SharedBytes::copy_from_slice(&b, &[128u8; 38016]).unwrap(),
            )
            .unwrap()
        };
        e.submit(&make(-2, 3)).unwrap();
        assert!(matches!(
            e.submit(&make(-1, 3)).unwrap(),
            SubmitStatus::NeedOutput
        ));
        let PullOutcome::Item(p) = e.receive().unwrap() else {
            panic!()
        };
        assert!(p.flags().key);
        assert!(e.submit(&make(0, 3)).is_err());
        e.submit(&make(-1, 3)).unwrap();
        e.finish().unwrap();
        let PullOutcome::Item(p) = e.receive().unwrap() else {
            panic!()
        };
        assert!(!p.flags().key);
        assert_eq!(p.pts().unwrap().ticks(), -1);
        assert!(matches!(e.receive().unwrap(), PullOutcome::Eof));
        e.discard(Epoch(4)).unwrap();
        e.submit(&make(0, 4)).unwrap();
        let PullOutcome::Item(p) = e.receive().unwrap() else {
            panic!()
        };
        assert!(p.flags().key);
    }
    #[test]
    fn closed_loop_anchor_and_skips() {
        let mut e = context(s(), &MemoryBudget::new(4 << 20)).unwrap();
        let raw: Vec<u8> = (0..38016)
            .map(|i| (16 + (i * 19 + i / 176 * 17) % 220) as u8)
            .collect();
        let i = e.encode(&raw, 0).unwrap();
        let anchor = e.reference.as_ref().unwrap();
        assert_ne!(anchor.y, raw[..25344]);
        let (expected, _) = encode_inter_picture(
            SourceFormat::Qcif,
            &raw[..25344],
            176,
            &raw[25344..31680],
            88,
            &raw[31680..],
            88,
            QP,
            1,
            anchor,
        )
        .unwrap();
        let p = e.encode(&raw, 1).unwrap();
        assert_eq!(p, expected);
        assert!(p.len() < i.len());
    }
}
