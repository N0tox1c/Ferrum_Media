//! Bounded AV1 Main base-layer low-delay I/P decoding.
use crate::video::{copy_tight, VideoShape};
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
const MAX_PACKET: usize = 512 * 1024;
pub const MAX_FRAMES: usize = 32;
fn unsupported(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::Unsupported, m)
}
fn internal(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::Internal, m)
}
fn limit(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::ResourceLimit, m)
}
fn state(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::InvalidState, m)
}
fn clock() -> TimeBase {
    TimeBase::new(1, 25).expect("fixed positive clock")
}
fn profile(s: VideoShape) -> bool {
    matches!(s.format, PixelId::Yuv420p8 | PixelId::Yuv420p10Le | PixelId::Yuv444p8 | PixelId::Gray8)
        && (16..=320).contains(&s.width)
        && (16..=240).contains(&s.height)
        && s.width % 2 == 0
        && s.height % 2 == 0
}
fn shape_for(c: &OpenConfig) -> Option<VideoShape> {
    let s = c.stream();
    if c.direction() != Direction::Decode
        || c.threads() != 1
        || c.options().is_some()
        || s.kind() != MediaKind::Video
        || s.codec_name() != "av1"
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
fn bad(s: &'static str) -> MediaError {
    MediaError::new(ErrorKind::InvalidData, s)
}
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}
impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn f(&mut self, n: usize) -> Result<u32> {
        if self.pos + n > self.data.len() * 8 || n > 32 {
            return Err(bad("AV1 truncated header"));
        }
        let v = (self.pos..self.pos + n).fold(0, |v, i| {
            v << 1 | u32::from((self.data[i / 8] >> (7 - i % 8)) & 1)
        });
        self.pos += n;
        Ok(v)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Previous {
    screen: u32,
    integer: u32,
    order_bits: usize,
}
fn header(shape: VideoShape, bytes: &[u8]) -> Result<Previous> {
    let mut b = Bits::new(bytes);
    let high=shape.format==PixelId::Yuv444p8;
    let mono=shape.format==PixelId::Gray8;
    if b.f(5)? != if high{4}else{0} {
        return Err(unsupported("AV1 selected Main/High sequence required"));
    }
    if b.f(1)? != 0 {
        let tick = b.f(32)?;
        let scale = b.f(32)?;
        // Fixed 25 fps timing only; equal_picture_interval and uvlc(0).
        if tick == 0
            || u64::from(tick) * 25 != u64::from(scale)
            || b.f(1)? != 1
            || b.f(1)? != 1
            || b.f(1)? != 0
        {
            return Err(unsupported("AV1 requires fixed 25fps and no decoder model"));
        }
    }
    if b.f(1)? != 0 || b.f(5)? != 0 || b.f(12)? != 0 {
        return Err(unsupported(
            "AV1 single operating point without presentation delay required",
        ));
    }
    if b.f(5)? > 7 {
        b.f(1)?;
    }
    let (a, c) = (b.f(4)? + 1, b.f(4)? + 1);
    if b.f(a as usize)? + 1 != shape.width || b.f(c as usize)? + 1 != shape.height || b.f(1)? != 0 {
        return Err(unsupported("AV1 sequence dimensions or frame ids"));
    }
    b.f(7)?; // SB128/filter-intra/intra-edge/interintra/masked/warped/dual
    let hints = b.f(1)? != 0;
    if hints {
        b.f(2)?;
    }
    let screen = if b.f(1)? == 1 { 2 } else { b.f(1)? };
    let integer = if screen == 0 || b.f(1)? == 1 {
        2
    } else {
        b.f(1)?
    };
    let order_bits = if hints { b.f(3)? as usize + 1 } else { 0 };
    if b.f(1)? != 0 {
        return Err(unsupported("AV1 superres"));
    }
    b.f(2)?;
    if b.f(1)? != u32::from(shape.format == PixelId::Yuv420p10Le) || (!high && b.f(1)? != u32::from(mono)) {
        return Err(unsupported("AV1 monochrome flag and depth must match output"));
    }
    if b.f(1)? != 0 && b.f(24)? != 0x020202 {
        return Err(unsupported("AV1 color metadata"));
    }
    if b.f(if high||mono{1}else{3})? != 0 {
        return Err(unsupported("AV1 range/chroma position"));
    }
    if !mono{b.f(1)?;}
    if b.f(1)? != 0 {
        return Err(unsupported("AV1 film grain"));
    }
    if b.f(1)? != 1 || bytes.len() * 8 - b.pos >= 8 {
        return Err(bad("AV1 sequence trailing bits"));
    }
    while b.pos < bytes.len() * 8 {
        if b.f(1)? != 0 {
            return Err(bad("AV1 seq padding"));
        }
    }
    Ok(Previous {
        screen,
        integer,
        order_bits,
    })
}
fn inspect(
    shape: VideoShape,
    mut input: &[u8],
    prev: Option<Previous>,
) -> Result<(bool, Previous)> {
    if input.is_empty() || input.len() > MAX_PACKET {
        return Err(bad("AV1 AU size"));
    }
    let mut seq = None;
    let mut td = false;
    while let Some((&h, rest)) = input.split_first() {
        input = rest;
        if h & 0x87 != 2 {
            return Err(unsupported("AV1 low overhead base layer OBU"));
        }
        let mut size = 0usize;
        for i in 0..4 {
            let (&b, rest) = input.split_first().ok_or_else(|| bad("AV1 OBU size"))?;
            input = rest;
            size |= usize::from(b & 127) << (7 * i);
            if b < 128 {
                break;
            }
            if i == 3 {
                return Err(bad("AV1 OBU length cap"));
            }
        }
        let (data, rest) = input
            .split_at_checked(size)
            .ok_or_else(|| bad("AV1 truncated OBU"))?;
        input = rest;
        match (h >> 3) & 15 {
            2 if !td && seq.is_none() && data.is_empty() => td = true,
            1 if seq.is_none() => seq = Some(header(shape, data)?),
            6 if input.is_empty() => {
                let s = seq
                    .or(prev)
                    .ok_or_else(|| bad("AV1 needs initial sequence header"))?;
                let mut b = Bits::new(data);
                if b.f(1)? != 0 {
                    return Err(unsupported("show-existing frame"));
                }
                let ft = b.f(2)?;
                if ft > 1 || b.f(1)? != 1 {
                    return Err(unsupported("AV1 visible I/P required"));
                }
                let key = ft == 0;
                if key != seq.is_some() {
                    return Err(unsupported(
                        "AV1 each key needs sequence header; inter must inherit it",
                    ));
                }
                let resilient = key || b.f(1)? != 0;
                b.f(1)?;
                let screen = if s.screen == 2 { b.f(1)? } else { s.screen };
                if screen != 0 && s.integer == 2 {
                    b.f(1)?;
                }
                if b.f(1)? != 0 {
                    return Err(unsupported("AV1 frame size override"));
                }
                b.f(s.order_bits)?;
                if !key {
                    if !resilient {
                        b.f(3)?;
                    }
                    b.f(8)?; // refresh_frame_flags
                    if resilient {
                        for _ in 0..8 {
                            b.f(s.order_bits)?;
                        }
                    }
                    let short = s.order_bits != 0 && b.f(1)? != 0;
                    b.f(if short { 6 } else { 21 })?;
                }
                // No super-resolution and no explicit coded size allowed above.
                if b.f(1)? != 0 {
                    return Err(unsupported("AV1 explicit render dimensions"));
                }
                return Ok((key, s));
            }
            _ => return Err(unsupported("AV1 unexpected OBU")),
        }
    }
    Err(bad("AV1 missing picture"))
}
struct FactoryImpl(MemoryBudget);
struct Session {
    shape: VideoShape,
    budget: MemoryBudget,
    decoder: fabric_av1::Decoder,
    prev: Option<Previous>,
    origin: Option<(StreamId, Epoch, i64)>,
    sent: usize,
    pending: Option<Frame>,
    end: bool,
    failed: bool,
}
impl Session {
    fn new(shape: VideoShape, budget: MemoryBudget) -> Self {
        Self {
            shape,
            budget,
            decoder: fabric_av1::Decoder::new(),
            prev: None,
            origin: None,
            sent: 0,
            pending: None,
            end: false,
            failed: false,
        }
    }
}
impl DecodeFactory for FactoryImpl {
    fn probe(&self, c: &OpenConfig) -> Result<Support> {
        Ok(if shape_for(c).is_some() {
            Support::Supported
        } else {
            Support::Unsupported
        })
    }
    fn open(&self, c: &OpenConfig) -> Result<Box<DecodeBackend>> {
        Ok(Box::new(Session::new(
            shape_for(c).ok_or_else(|| unsupported("unsupported AV1 sequence config"))?,
            self.0.clone(),
        )))
    }
}
impl CodecBackend<Packet, Frame> for Session {
    fn submit(&mut self, p: &Packet) -> Result<SubmitStatus> {
        if self.end || self.failed {
            return Err(state("closed or failed AV1 decoder"));
        }
        if self.pending.is_some() {
            return Ok(SubmitStatus::NeedOutput);
        }
        if self.sent >= MAX_FRAMES {
            return Err(limit("AV1 frame cap"));
        }
        let pts = p.pts().ok_or_else(|| unsupported("AV1 requires PTS"))?;
        if p.flags().discard
            || p.flags().corrupt
            || !p.metadata().is_empty()
            || !p.side_data().is_empty()
            || p.dts() != Some(pts)
            || pts.base() != clock()
            || p.duration() != Some(Timestamp::new(1, clock()))
        {
            return Err(unsupported("AV1 packet timing/metadata"));
        }
        let origin = self.origin.unwrap_or((p.stream(), p.epoch(), pts.ticks()));
        if origin.0 != p.stream()
            || origin.1 != p.epoch()
            || origin.2.checked_add(self.sent as i64) != Some(pts.ticks())
            || pts.ticks() == i64::MAX
        {
            return Err(unsupported("AV1 discontinuity requires reset"));
        }
        let shape = self.shape;
        let input = p.payload().as_slice();
        let need = 2 * input.len().min(MAX_PACKET) + 16 * shape.bytes()? + 65536;
        if need > self.budget.limit().saturating_sub(self.budget.used()) {
            return Err(limit("AV1 decoder scratch/output budget"));
        }
        let (key, next) = inspect(shape, input, self.prev)?;
        if key != p.flags().key {
            return Err(bad("AV1 key flag inconsistent"));
        }
        self.failed = true;
        if key {
            self.decoder = fabric_av1::Decoder::new()
        }
        let mut fs =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.decoder.decode(input)))
                .map_err(|_| bad("AV1 decoder panic"))?
                .map_err(|_| bad("AV1 reconstruction failed"))?;
        if fs.len() != 1 {
            return Err(bad("AV1 expected one picture"));
        }
        let f = fs.pop().unwrap();
        let w = shape.width as usize;
        let h = shape.height as usize;
        let sub=shape.format!=PixelId::Yuv444p8;
        let mono=shape.format==PixelId::Gray8;
        if f.width != w
            || f.height != h
            || f.bit_depth
                != if shape.format == PixelId::Yuv420p10Le {
                    10
                } else {
                    8
                }
            || f.monochrome!=mono
            || f.subsampling_x!=sub
            || f.subsampling_y!=sub
            || f.full_range
            || f.matrix_coefficients != 2
        {
            return Err(bad("AV1 output geometry/color mismatch"));
        }
        let mut out = Vec::with_capacity(shape.bytes()?);
        for (i,(plane, stride, pw, ph)) in [
            (f.y, f.y_stride, w, h),
            (f.u, f.uv_stride, if sub{w/2}else{w}, if sub{h/2}else{h}),
            (f.v, f.uv_stride, if sub{w/2}else{w}, if sub{h/2}else{h}),
        ].into_iter().enumerate() {
            if mono && i>0 {if plane.len()!=0{return Err(bad("AV1 monochrome carries chroma bytes"))}continue;}
            if stride < pw
                || plane.len()
                    != stride
                        .checked_mul(ph)
                        .ok_or_else(|| bad("AV1 plane size overflow"))?
            {
                return Err(bad("AV1 plane shape"));
            }
            match (shape.format, plane) {
                (PixelId::Yuv420p8|PixelId::Yuv444p8|PixelId::Gray8, fabric_av1::Samples::Eight(v)) => {
                    for r in v.chunks_exact(stride) {
                        out.extend_from_slice(&r[..pw]);
                    }
                }
                (PixelId::Yuv420p10Le, fabric_av1::Samples::High(v)) => {
                    for r in v.chunks_exact(stride) {
                        for x in &r[..pw] {
                            if *x > 1023 {
                                return Err(bad("AV1 invalid 10-bit sample"));
                            }
                            out.extend_from_slice(&x.to_le_bytes());
                        }
                    }
                }
                _ => return Err(bad("AV1 output storage depth")),
            }
        }
        self.pending = Some(crate::video::canonical_frame(
            shape,
            "av1",
            p.stream(),
            p.epoch(),
            Some(pts),
            p.duration(),
            SharedBytes::copy_from_slice(&self.budget, &out)?,
        )?);

        self.prev = Some(next);
        self.origin = Some(origin);
        self.sent += 1;
        self.failed = false;
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Frame>> {
        if self.failed {
            return Err(state("AV1 decoder failed"));
        }
        Ok(match self.pending.take() {
            Some(f) => PullOutcome::Item(f),
            None if self.end => PullOutcome::Eof,
            None => PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self) -> Result<()> {
        if self.end || self.failed {
            return Err(state("AV1 decoder closed or failed"));
        }
        self.end = true;
        Ok(())
    }
    fn discard(&mut self, _: Epoch) -> Result<()> {
        *self = Session::new(self.shape, self.budget.clone());
        Ok(())
    }
}
pub fn register(b: &mut CatalogBuilder, budget: &MemoryBudget) -> Result<()> {
    b.register(
        Capability::new(
            "rust.fabric_av1.av1.sequence.decode".into(),
            "av1".into(),
            vec![],
            MediaKind::Video,
            Operation::Decode,
            Provider::NativeRust,
            "0.1.1".into(),
            // Prefer this decoder only for its explicit 25 fps bounded format.
            1,
            Availability::DeclaredAvailable,
        )?,
        Factory::Decode(Box::new(FactoryImpl(budget.clone()))),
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
            "av1",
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

/// Big-endian u32 length plus a low-overhead AV1 AU per packet.
pub fn fixture_decode(w: u32, h: u32, count: usize, input: &[u8]) -> Result<Vec<u8>> {
    fixture_decode_format(w, h, count, input, PixelId::Yuv420p8)
}
pub fn fixture_decode_high(w: u32, h: u32, count: usize, input: &[u8]) -> Result<Vec<u8>> {
    fixture_decode_format(w, h, count, input, PixelId::Yuv420p10Le)
}
pub fn fixture_decode_444(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
    fixture_decode_format(w,h,count,input,PixelId::Yuv444p8)
}
pub fn fixture_decode_gray(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
    fixture_decode_format(w,h,count,input,PixelId::Gray8)
}
fn fixture_decode_format(
    w: u32,
    h: u32,
    count: usize,
    mut input: &[u8],
    format: PixelId,
) -> Result<Vec<u8>> {
    use fm_core::codec::{Decoder as _, PushOutcome};
    use fm_core::provider::Instance;
    let s = VideoShape {
        width: w,
        height: h,
        format,
    };
    if !profile(s) || !(1..=MAX_FRAMES).contains(&count) {
        return Err(unsupported("AV1 fixture shape/count"));
    }
    let budget = MemoryBudget::new(16 * 1024 * 1024);
    let cat = crate::catalog(&budget)?;
    let c = fixture_config(s, FrameRate::new(25, 1).ok())?;
    let selected = cat.select(&c)?;
    if selected.capability().id() != "rust.fabric_av1.av1.sequence.decode" {
        return Err(internal("wrong AV1 provider"));
    }
    let Instance::Decode(mut dec) = selected.open()?.instance else {
        return Err(internal("AV1 decoder missing"));
    };
    let mut out = Vec::new();
    let mut prev = None;
    for i in 0..count {
        let n = u32::from_be_bytes(
            input
                .get(..4)
                .ok_or_else(|| bad("AU length"))?
                .try_into()
                .unwrap(),
        ) as usize;
        if n > MAX_PACKET {
            return Err(limit("AU length cap"));
        }
        let au = input.get(4..4 + n).ok_or_else(|| bad("AU extent"))?;
        input = &input[4 + n..];
        let (key, next) = inspect(s, au, prev)?;
        prev = Some(next);
        let pts = Timestamp::new(i as i64, clock());
        let dur = Timestamp::new(1, clock());
        let p = Packet::new(
            StreamId(0),
            Epoch(0),
            SharedBytes::copy_from_slice(&budget, au)?,
            PacketHeader {
                pts: Some(pts),
                dts: Some(pts),
                duration: Some(dur),
                flags: PacketFlags {
                    key,
                    ..Default::default()
                },
                ..Default::default()
            },
            Default::default(),
        )?;
        if !matches!(dec.push(p).map_err(|e| e.error)?, PushOutcome::Accepted) {
            return Err(internal("unexpected backpressure"));
        }
        let PullOutcome::Item(frame) = dec.pull()? else {
            return Err(bad("no reconstructed picture"));
        };
        if frame.pts() != Some(pts) || frame.duration() != Some(dur) {
            return Err(internal("AV1 output timing mismatch"));
        }
        let Frame::Video(v) = frame else {
            return Err(internal("not video"));
        };
        out.extend_from_slice(&copy_tight(&v, s)?);
        if !matches!(dec.pull()?, PullOutcome::NeedInput) {
            return Err(internal("unexpected extra picture"));
        }
    }
    if !input.is_empty() {
        return Err(bad("trailing AU records"));
    }
    dec.finish()?;
    if !matches!(dec.pull()?, PullOutcome::Eof) {
        return Err(internal("AV1 drain mismatch"));
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn bytes(s: &str) -> Vec<u8> {
        s.as_bytes()
            .chunks_exact(2)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect()
    }
    fn i() -> Vec<u8> {
        bytes("12000a0a000000019ff9b5f30080320e1000900000020000000057b6d0e9")
    }
    fn p() -> Vec<u8> {
        bytes("1200321230038080000046a880000240000080007b10")
    }
    fn record(data: &[u8]) -> Vec<u8> {
        [&(data.len() as u32).to_be_bytes()[..], data].concat()
    }
    fn shape() -> VideoShape {
        VideoShape {
            width: 16,
            height: 16,
            format: PixelId::Yuv420p8,
        }
    }
    #[test]
    fn libaom_ip_requires_persistent_refs() {
        let raw = fixture_decode(16, 16, 2, &[record(&i()), record(&p())].concat()).unwrap();
        for f in raw.chunks_exact(384) {
            assert!(f[..256].iter().all(|&x| x == 16));
            assert!(f[256..].iter().all(|&x| x == 128));
        }
        assert_eq!(raw.len(), 768);
        assert!(fixture_decode(16, 16, 1, &record(&p())).is_err());
    }
    #[test]
    fn shape_order_and_extent_are_strict() {
        assert!(inspect(
            VideoShape {
                width: 18,
                ..shape()
            },
            &i(),
            None
        )
        .is_err());
        assert!(inspect(shape(), &i()[..18], None).is_err());
        assert!(inspect(shape(), &[i(), p()].concat(), None).is_err());
        assert!(fixture_decode(16, 16, 2, &record(&i())).is_err());
        assert!(fixture_decode(16, 16, 1, &[record(&i()), vec![0]].concat()).is_err());
        assert!(inspect(shape(), &[0x1a, 0], None).is_err());
        let mut render = i();
        render[17] |= 2; // render_and_frame_size_different, after the frame order hint.
        assert_eq!(
            inspect(shape(), &render, None).unwrap_err().kind,
            ErrorKind::Unsupported
        );
    }
    fn pkt(b: &MemoryBudget, au: &[u8], i: i64, key: bool, epoch: u64) -> Packet {
        let t = Timestamp::new(i, clock());
        Packet::new(
            StreamId(0),
            Epoch(epoch),
            SharedBytes::copy_from_slice(b, au).unwrap(),
            PacketHeader {
                pts: Some(t),
                dts: Some(t),
                duration: Some(Timestamp::new(1, clock())),
                flags: PacketFlags {
                    key,
                    ..Default::default()
                },
                ..Default::default()
            },
            Default::default(),
        )
        .unwrap()
    }
    #[test]
    fn persistent_backpressure_retry_drain_reset() {
        let a = [i(), p()];
        let b = MemoryBudget::new(8 << 20);
        let mut d = Session::new(shape(), b.clone());
        assert!(d.submit(&pkt(&b, &a[1], 0, false, 0)).is_err());
        assert_eq!(
            d.submit(&pkt(&b, &a[0], -2, true, 0)).unwrap(),
            SubmitStatus::Accepted
        );
        assert_eq!(
            d.submit(&pkt(&b, &a[1], -1, false, 0)).unwrap(),
            SubmitStatus::NeedOutput
        );
        assert!(matches!(d.receive().unwrap(), PullOutcome::Item(_)));
        for p in [
            pkt(&b, &a[1], -1, true, 0),
            pkt(&b, &a[1], 0, false, 0),
            pkt(&b, &a[1], -1, false, 1),
        ] {
            assert!(d.submit(&p).is_err());
        }
        assert_eq!(
            d.submit(&pkt(&b, &a[1], -1, false, 0)).unwrap(),
            SubmitStatus::Accepted
        );
        d.finish().unwrap();
        assert!(matches!(d.receive().unwrap(), PullOutcome::Item(_)));
        assert!(matches!(d.receive().unwrap(), PullOutcome::Eof));
        d.discard(Epoch(1)).unwrap();
        assert!(d.submit(&pkt(&b, &a[1], 0, false, 1)).is_err());
        assert!(d.submit(&pkt(&b, &a[0], 0, true, 1)).is_ok());
    }

    #[test]
    fn ten_bit_sequence_persistent_refs_and_depth_mismatch() {
        let a = bytes("12000a0a000000019ff9b5f38080320e1000938000020000000057b6d0e9");
        let b = bytes("1200321230038080000046aa00000240000080007b10");
        let records = [record(&a), record(&b)].concat();
        let raw = fixture_decode_high(16, 16, 2, &records).unwrap();
        assert_eq!(raw.len(), 1536);
        for f in raw.chunks_exact(768) {
            assert!(f[..512]
                .chunks_exact(2)
                .all(|p| u16::from_le_bytes([p[0], p[1]]) == 65));
            assert!(f[512..]
                .chunks_exact(2)
                .all(|p| u16::from_le_bytes([p[0], p[1]]) == 512));
        }
        assert!(fixture_decode(16, 16, 2, &records).is_err());
        assert!(fixture_decode_high(16, 16, 1, &record(&b)).is_err());
    }
}
