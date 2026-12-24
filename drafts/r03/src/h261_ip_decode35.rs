//! Baseline H.261 I/P sequence with explicit 30000/1001 fps packet clock.
use crate::video::{canonical_frame, copy_tight, VideoShape};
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
use oxideav_core::bits::BitReader;
use oxideav_h261::{
    gob::{cif_gob_origin_luma, parse_gob_header, qcif_gob_origin_luma},
    mb::{decode_macroblock, MbContext, Picture},
    picture::{parse_picture_header, SourceFormat},
    tables::{decode_vlc, MbaSym, MBA_TABLE},
};

pub const MAX_FRAMES: usize = 32;
const MAX_PACKET: usize = 512 * 1024;
const ID: &str = "oxideav-h261.h261.ip.decode";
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
    TimeBase::new(1001, 30000).unwrap()
}
fn profile(s: VideoShape) -> bool {
    s.format == PixelId::Yuv420p8 && matches!((s.width, s.height), (176, 144) | (352, 288))
}
fn shape_for(c: &OpenConfig) -> Option<VideoShape> {
    let s = c.stream();
    if c.direction() != Direction::Decode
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
    if p.coding != Default::default() {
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
    profile(shape).then_some(shape)
}
fn header(data: &[u8]) -> Result<(u16, u16, bool, u8)> {
    if data.len() < 8 || data.len() > MAX_PACKET {
        return Err(bad("H261 picture extent"));
    }
    let mut br = BitReader::new(data);
    let h = parse_picture_header(&mut br).map_err(|_| bad("H261 header"))?;
    if br.bit_position() != 32 || !h.hi_res_off || h.split_screen || h.document_camera {
        return Err(unsupported("H261 extended picture flags"));
    }
    Ok((
        h.width as u16,
        h.height as u16,
        h.freeze_release,
        h.temporal_reference,
    ))
}
// Walk every coded macroblock. Never infer independence solely from the
// display-control freeze-release bit. Require complete intra anchors.
fn reconstruct(data: &[u8], prior: Option<&Picture>, key: bool) -> oxideav_core::Result<Picture> {
    use oxideav_core::Error;
    let invalid = || Error::invalid("H261 strict whole-picture syntax");
    let mut br = BitReader::new(data);
    let h = parse_picture_header(&mut br)?;
    let mut pic = prior
        .cloned()
        .unwrap_or_else(|| Picture::new(h.width as usize, h.height as usize));
    for &g in h.source_format.gob_numbers() {
        // GOB alignment may add 0–7 zero bits.
        let mut padding = 0;
        while br.bits_remaining() >= 16 && br.peek_u32(16)? != 1 && padding < 7 {
            if br.read_u1()? != 0 {
                return Err(invalid());
            }
            padding += 1;
        }
        let gob_start = br.bit_position();
        let gh = parse_gob_header(&mut br)?;
        if gh.gn != g || br.bit_position() - gob_start != 26 {
            return Err(invalid());
        }
        let (x, y) = match h.source_format {
            SourceFormat::Qcif => qcif_gob_origin_luma(g),
            SourceFormat::Cif => cif_gob_origin_luma(g),
        };
        let mut q = gh.gquant as u32;
        let mut ctx = MbContext::reset();
        let mut mba = 0u8;
        loop {
            let rem = br.bits_remaining();
            if rem == 0 || rem <= 7 && br.peek_u32(rem as u32)? == 0 {
                break;
            }
            if rem >= 16 && br.peek_u32(16)? == 1 {
                break;
            }
            // A byte alignment before a GOB start is allowed; do not eat a
            // partial VLC or arbitrary invalid residue.
            let mut boundary = false;
            for pad in 1..=7 {
                if rem >= 16 + pad && br.peek_u32((16 + pad) as u32)? == 1 {
                    boundary = true;
                    break;
                }
            }
            if boundary {
                break;
            }
            let diff = match decode_vlc(&mut br, MBA_TABLE)? {
                MbaSym::Diff(d) => d,
                MbaSym::Stuffing => continue,
            };
            let next = mba.checked_add(diff).ok_or_else(invalid)?;
            if next > 33 || key && diff != 1 {
                return Err(invalid());
            }
            if key && br.peek_u32(4)? != 1 && br.peek_u32(7)? != 1 {
                return Err(invalid());
            }
            if diff != 1 {
                ctx = MbContext::reset()
            }
            decode_macroblock(&mut br, next, x, y, &mut q, &mut ctx, &mut pic, prior)?;
            mba = next;
        }
        if key && mba != 33 {
            return Err(invalid());
        }
    }
    if br.bits_remaining() > 7 {
        return Err(invalid());
    }
    while br.bits_remaining() > 0 {
        if br.read_u1()? != 0 {
            return Err(invalid());
        }
    }
    Ok(pic)
}
pub struct Sequence {
    w: u16,
    h: u16,
    last: Option<(i64, u8)>,
    reference: Option<Picture>,
}
impl Sequence {
    pub fn new(w: u16, h: u16) -> Result<Self> {
        if !matches!((w, h), (176, 144) | (352, 288)) {
            return Err(bad("H261 geometry"));
        }
        Ok(Self {
            w,
            h,
            last: None,
            reference: None,
        })
    }
    pub fn reset(&mut self) {
        self.last = None;
        self.reference = None;
    }
    pub fn decode(&mut self, pts: i64, data: &[u8]) -> Result<Vec<u8>> {
        let (w, h, key, tr) = header(data)?;
        if (w, h) != (self.w, self.h)
            || (!key && self.reference.is_none())
            || self
                .last
                .is_some_and(|(p, t)| p.checked_add(1) != Some(pts) || (t + 1) % 32 != tr)
        {
            return Err(bad("H261 reference geometry or clock mismatch"));
        }
        let prev = if key { None } else { self.reference.as_ref() };
        let f = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            reconstruct(data, prev, key)
        }))
        .map_err(|_| bad("backend panic"))?
        .map_err(|_| bad("invalid H261 picture"))?;
        let n = usize::from(w) * usize::from(h);
        if f.y.len() != n || f.cb.len() != n / 4 || f.cr.len() != n / 4 {
            return Err(bad("reconstructed extent"));
        }
        let out = [&f.y[..], &f.cb[..], &f.cr[..]].concat();
        self.reference = Some(f);
        self.last = Some((pts, tr));
        Ok(out)
    }
}
struct Native(MemoryBudget);
struct Session {
    shape: VideoShape,
    budget: MemoryBudget,
    dec: Sequence,
    pending: Option<Frame>,
    origin: Option<(StreamId, Epoch, i64)>,
    sent: usize,

    ended: bool,
    failed: bool,
}
impl Session {
    fn new(shape: VideoShape, budget: MemoryBudget) -> Self {
        Self {
            shape,
            budget,
            dec: Sequence::new(shape.width as u16, shape.height as u16).unwrap(),
            pending: None,
            origin: None,
            sent: 0,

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
            shape_for(c).ok_or_else(|| unsupported("H261 sequence configuration"))?,
            self.0.clone(),
        )))
    }
}
impl CodecBackend<Packet, Frame> for Session {
    fn submit(&mut self, p: &Packet) -> Result<SubmitStatus> {
        if self.failed || self.ended {
            return Err(state("H261 sequence sealed or failed"));
        }
        if self.pending.is_some() {
            return Ok(SubmitStatus::NeedOutput);
        }
        if self.sent >= MAX_FRAMES {
            return Err(limit("H261 sequence frame cap"));
        }
        if p.flags().discard
            || p.flags().corrupt
            || !p.metadata().is_empty()
            || !p.side_data().is_empty()
        {
            return Err(unsupported("H261 unexpected flags/annotations"));
        }
        let pts = p.pts().ok_or_else(|| unsupported("H261 requires PTS"))?;
        if p.dts() != Some(pts)
            || pts.base() != clock()
            || p.duration() != Some(Timestamp::new(1, clock()))
        {
            return Err(unsupported(
                "H261 requires contiguous 30000/1001 fps PTS/DTS",
            ));
        }
        let id = self.origin.unwrap_or((p.stream(), p.epoch(), pts.ticks()));
        if (id.0, id.1) != (p.stream(), p.epoch())
            || id.2.checked_add(self.sent as i64) != Some(pts.ticks())
        {
            return Err(unsupported("H261 discontinuity requires reset"));
        }
        pts.ticks()
            .checked_add(1)
            .ok_or_else(|| limit("H261 endpoint overflow"))?;
        let bytes = p.payload().as_slice();
        if bytes.len() > MAX_PACKET {
            return Err(limit("H261 packet cap"));
        }
        let (_, _, key, _) = header(bytes)?;
        if key != p.flags().key {
            return Err(bad("H261 key flag disagrees with bitstream"));
        }
        // Actual output charged to shared budget. Backend scratch is bounded by
        // coded size, packet cap and fixed number of reference slots, not charged.
        if self.shape.bytes()? > self.budget.limit().saturating_sub(self.budget.used()) {
            return Err(limit("H261 output budget"));
        }
        self.failed = true;
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.dec.decode(pts.ticks(), bytes)
        }))
        .map_err(|_| bad("H261 backend failed"))??;
        self.pending = Some(canonical_frame(
            self.shape,
            "h261",
            p.stream(),
            p.epoch(),
            p.pts(),
            p.duration(),
            SharedBytes::copy_from_slice(&self.budget, &out)?,
        )?);
        self.origin = Some(id);
        self.sent += 1;

        self.failed = false;
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Frame>> {
        if self.failed {
            return Err(state("H261 failed; reset required"));
        }
        Ok(match self.pending.take() {
            Some(f) => PullOutcome::Item(f),
            None if self.ended => PullOutcome::Eof,
            None => PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self) -> Result<()> {
        if self.ended || self.failed {
            return Err(state("H261 sealed or failed"));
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
            "h261".into(),
            vec![],
            MediaKind::Video,
            Operation::Decode,
            Provider::NativeRust,
            "0.0.7".into(),
            1,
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
pub fn fixture(w: u16, h: u16, mut input: &[u8]) -> Result<Vec<u8>> {
    use fm_core::codec::{Decoder, PushOutcome};
    use fm_core::provider::Instance;
    let s = VideoShape {
        width: w.into(),
        height: h.into(),
        format: PixelId::Yuv420p8,
    };
    if !profile(s) || input.is_empty() {
        return Err(unsupported("H261 fixture shape/count"));
    }
    let budget = MemoryBudget::new(16 * 1024 * 1024);
    let cat = crate::catalog(&budget)?;
    let c = fixture_config(s, FrameRate::new(30000, 1001).ok())?;
    let selected = cat.select(&c)?;
    if selected.capability().id() != ID {
        return Err(state("wrong H261 sequence provider"));
    }
    let Instance::Decode(mut dec) = selected.open()?.instance else {
        return Err(state("H261 decoder missing"));
    };
    let mut out = Vec::new();
    out.try_reserve_exact(s.bytes()?)
        .map_err(|_| limit("H261 fixture allocation"))?;
    let mut count = 0;
    while !input.is_empty() {
        count += 1;
        if count > MAX_FRAMES || input.len() < 12 {
            return Err(bad("record count/extent"));
        }
        let pts = Timestamp::new(i64::from_le_bytes(input[..8].try_into().unwrap()), clock());
        let sz = u32::from_le_bytes(input[8..12].try_into().unwrap()) as usize;
        if sz > MAX_PACKET || sz > input.len() - 12 {
            return Err(bad("packet extent"));
        }
        let data = &input[12..12 + sz];
        input = &input[12 + sz..];
        let dur = Timestamp::new(1, clock());
        let key = header(data)?.2;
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
            return Err(state("H261 unexpectedly blocked"));
        }
        let PullOutcome::Item(Frame::Video(v)) = dec.pull()? else {
            return Err(bad("H261 missing shown frame"));
        };
        let f = Frame::Video(v);
        if f.pts() != Some(pts)
            || f.duration() != Some(dur)
            || f.stream() != StreamId(0)
            || f.epoch() != Epoch(0)
        {
            return Err(bad("H261 output identity/timing"));
        }
        if let Frame::Video(v) = f {
            out.extend_from_slice(&copy_tight(&v, s)?);
        }
        if !matches!(dec.pull()?, PullOutcome::NeedInput) {
            return Err(bad("H261 unexpected output count"));
        }
    }
    if !input.is_empty() {
        return Err(bad("H261 trailing packet"));
    }
    dec.finish()?;
    if !matches!(dec.pull()?, PullOutcome::Eof) {
        return Err(bad("H261 unexpected flush output"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reset_clock_and_reference() {
        let mut d = Sequence::new(176, 144).unwrap();
        let f = vec![96; 176 * 144];
        let uv = vec![128; 88 * 72];
        let (mut i, r) = oxideav_h261::encoder::encode_intra_picture_with_recon(
            SourceFormat::Qcif,
            &f,
            176,
            &uv,
            88,
            &uv,
            88,
            3,
            31,
        )
        .unwrap();
        i[3] |= 0x10;
        let (p, _) = oxideav_h261::encoder::encode_inter_picture(
            SourceFormat::Qcif,
            &f,
            176,
            &uv,
            88,
            &uv,
            88,
            3,
            0,
            &r,
        )
        .unwrap();
        assert!(d.decode(-3, &p).is_err());
        assert!(d.decode(-3, &i).is_ok());
        assert!(d.decode(0, &p).is_err());
        assert!(d.decode(-2, &p).is_ok());
        d.reset();
        assert!(d.decode(0, &i).is_ok());
        let mut fake = p;
        fake[3] |= 0x10;
        d.reset();
        assert!(d.decode(0, &fake).is_err());
    }
}
