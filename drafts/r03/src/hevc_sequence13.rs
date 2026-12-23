//! Bounded HEVC Main/Main10 Annex-B, closed GOPs, each one IDR followed by P access units.
//! A P-slice can retain short-term pictures in its RPS, but its only active
//! L0 reference must be the immediate predecessor. The last picture is held
//! until finish or marked IDR renewal; flush is never called between P packets because
//! the dependency's flush also clears its decoded-picture buffer.
//! No open GOP, resynchronization, or blanket HEVC conformance claim.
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
// An unwind from syntax or reconstruction is an invalid packet, never usable
// reconstructed output. A mutated backend is left poisoned until reset.
fn guarded<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .map_err(|_| bad("HEVC provider failed during reconstruction or syntax validation"))?
}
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
    matches!(s.format,PixelId::Yuv420p8|PixelId::Yuv420p10Le)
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
        || s.codec_name() != "hevc"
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
use crate::hevc_decode10::{nals, validate};
use rusty_h265::{
    bits::BitReader,
    nal::{unescape, NalHeader},
    ps::{parse_pps, parse_sps, Pps, Sps},
    slice::{parse_slice_header, SliceType},
    Decoder,
};
struct Header {
    s: Sps,
    p: Pps,
    config: Vec<Vec<u8>>,
}
fn inspect<'a>(
    shape: VideoShape,
    input: &'a [u8],
    header: Option<&Header>,
    index: usize,
) -> Result<(Vec<&'a [u8]>, Option<Header>)> {
    if index == 0 {
        let n = validate(shape, input)?;
        let read = |ty: u8| {
            n.iter()
                .find(|x| (x[0] >> 1) & 63 == ty)
                .map(|x| unescape(&x[2..]))
                .ok_or_else(|| bad("HEVC missing parameter set"))
        };
        let s = parse_sps(&read(33)?.data).map_err(|_| bad("invalid SPS"))?;
        let p = parse_pps(&read(34)?.data).map_err(|_| bad("invalid PPS"))?;
        if let Some(v) = &s.vui {
            if v.timing_info_present
                && u64::from(v.time_scale) != 25 * u64::from(v.num_units_in_tick)
            {
                return Err(unsupported("HEVC contradictory VUI timing"));
            }
        }
        let config: Vec<Vec<u8>>=n.iter().filter(|x|matches!((x[0]>>1)&63,32|33|34)).map(|x|x.to_vec()).collect();
        if header.is_some_and(|h|h.config!=config){return Err(unsupported("HEVC IDR changes parameter sets"));}
        return Ok((n, Some(Header { s, p,config })));
    }
    let h = header.ok_or_else(|| bad("HEVC missing IDR"))?;
    let n = nals(input)?;
    if n.len() != 1 {
        return Err(unsupported(
            "HEVC requires one TRAIL_R slice per P access unit",
        ));
    }
    let hdr = NalHeader::parse(n[0]).ok_or_else(|| bad("invalid HEVC NAL header"))?;
    if hdr.nal_type.id() != 1 || hdr.layer_id != 0 || hdr.temporal_id != 0 {
        return Err(unsupported("HEVC subsequent AU not base-layer TRAIL_R"));
    }
    let r = unescape(&n[0][2..]);
    let sh = parse_slice_header(
        &mut BitReader::new(&r.data),
        &hdr,
        &|id| (id == h.p.id).then_some((&h.s, &h.p)),
        None,
    )
    .map_err(|_| bad("invalid HEVC P slice header"))?;
    if sh.slice_type != SliceType::P
        || !sh.first_slice_segment_in_pic
        || sh.dependent_slice_segment
        || sh.segment_address != 0
        || !sh.pic_output_flag
        || sh.poc_lsb != index as u32 % (1 << h.s.log2_max_poc_lsb)
        || !sh.long_term.is_empty()
        || !sh.entry_point_offsets.is_empty()
        || sh.num_pic_total_curr == 0
        || sh.num_pic_total_curr > 5
        || sh.ref_pic_list_modification_l0.is_some()
        || sh.num_ref_idx_l0_active != 1
        || !sh.st_rps.pos.is_empty()
        || sh.st_rps.neg.first() != Some(&(-1, true))
        || sh.st_rps.neg.len() > 5
        || sh
            .st_rps
            .neg
            .iter()
            .any(|(delta, _)| *delta >= 0 || i64::from(*delta) < -(index as i64))
    {
        return Err(unsupported(
            "HEVC requires consecutive P pictures referencing only the immediately prior picture",
        ));
    }
    Ok((n, None))
}
fn tight(shape: VideoShape, f: rusty_h265::Frame) -> Result<Vec<u8>> {
    crate::hevc_decode10::copy_picture(shape,&f)
}

struct FactoryImpl(MemoryBudget);
struct Session {
    shape: VideoShape,
    budget: MemoryBudget,
    decoder: Decoder,
    header: Option<Header>,
    origin: Option<(StreamId, Epoch, i64)>,
    sent: usize,
    gop_start:usize,
    ready: std::collections::VecDeque<Frame>,
    end: bool,
    failed: bool,
}
impl Session {
    fn new(shape: VideoShape, budget: MemoryBudget) -> Self {
        Self {
            shape,
            budget,
            decoder: Decoder::new(),
            header: None,
            origin: None,
            sent: 0,
            gop_start:0,
            ready: Default::default(),
            end: false,
            failed: false,
        }
    }
    fn harvest(&mut self, expected: Option<usize>) -> Result<()> {
        let st = self.decoder.stats;
        if st.errors != 0
            || st.generated_refs != 0
            || st.incomplete_pictures != 0
            || st.skipped_rasl != 0
            || st.slices != (self.sent-self.gop_start) as u64
            || st.pictures != expected.map_or(0, |i| i + 1-self.gop_start) as u64
        {
            return Err(bad("HEVC incomplete/concealed reconstruction"));
        }
        if let Some(i) = expected {
            let (stream, epoch, t0) = self.origin.ok_or_else(|| internal("HEVC lost timeline"))?;
            let t = t0
                .checked_add(i as i64)
                .ok_or_else(|| bad("HEVC PTS overflow"))?;
            let f = self
                .decoder
                .next_frame()
                .map_err(|_| bad("HEVC missing output"))?;
            if f.poc != (i-self.gop_start) as i32 || f.pts != Some(t) {
                return Err(bad("HEVC unexpected POC/PTS"));
            }
            let out = tight(self.shape, f)?;
            self.ready.push_back(crate::video::canonical_frame(
                self.shape,
                "hevc",
                stream,
                epoch,
                Some(Timestamp::new(t, clock())),
                Some(Timestamp::new(1, clock())),
                SharedBytes::copy_from_slice(&self.budget, &out)?,
            )?);
        }
        if self.decoder.next_frame().is_ok() {
            return Err(bad("HEVC duplicate output"));
        }
        Ok(())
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
            shape_for(c).ok_or_else(|| unsupported("unsupported HEVC sequence config"))?,
            self.0.clone(),
        )))
    }
}
impl CodecBackend<Packet, Frame> for Session {
    fn submit(&mut self, p: &Packet) -> Result<SubmitStatus> {
        if self.end || self.failed {
            return Err(state("closed or failed HEVC decoder"));
        }
        if !self.ready.is_empty() {
            return Ok(SubmitStatus::NeedOutput);
        }
        if self.sent >= MAX_FRAMES {
            return Err(limit("HEVC frame cap"));
        }
        let pts = p.pts().ok_or_else(|| unsupported("HEVC requires PTS"))?;
        if p.flags().discard
            || p.flags().corrupt
            || !p.metadata().is_empty()
            || !p.side_data().is_empty()
            || p.dts() != Some(pts)
            || pts.base() != clock()
            || p.duration() != Some(Timestamp::new(1, clock()))
        {
            return Err(unsupported("HEVC packet timing/metadata"));
        }
        let origin = self.origin.unwrap_or((p.stream(), p.epoch(), pts.ticks()));
        if origin.0 != p.stream()
            || origin.1 != p.epoch()
            || origin.2.checked_add(self.sent as i64) != Some(pts.ticks())
            || pts.ticks() == i64::MAX
        {
            return Err(unsupported("HEVC discontinuity requires reset"));
        }
        let shape = self.shape;
        let input = p.payload().as_slice();
        let coded = VideoShape { width:shape.width.next_multiple_of(8), height:shape.height.next_multiple_of(8), ..shape };
        let need = 2 * input.len().min(MAX_PACKET) + 16 * coded.bytes()? + 65536;
        if need > self.budget.limit().saturating_sub(self.budget.used()) {
            return Err(limit("HEVC decoder scratch/output budget"));
        }

        let key=p.flags().key;
        if self.sent==0&&!key{return Err(bad("HEVC initial IDR must be key-marked"));}
        let renew=key&&self.sent!=0;
        let local=if key{0}else{self.sent-self.gop_start};
        let (n,updated)=guarded(||inspect(shape,input,self.header.as_ref(),local))?;
        self.failed=true;
        if renew{
            guarded(||{self.decoder.flush();Ok(())})?;
            self.harvest(self.sent.checked_sub(1))?;
            self.decoder=Decoder::new();
            self.gop_start=self.sent;
        }
        guarded(|| {
            for nal in n {
                self.decoder
                    .push_nal(nal, Some(pts.ticks()))
                    .map_err(|_| bad("HEVC decode failed"))?;
            }
            Ok(())
        })?;
        if let Some(h) = updated {
            self.header = Some(h)
        }
        self.origin = Some(origin);
        self.sent += 1;
        self.harvest(if self.sent-self.gop_start>=2 {self.sent.checked_sub(2)}else{None})?;
        self.failed = false;
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Frame>> {
        if self.failed {
            return Err(state("HEVC decoder failed"));
        }
        Ok(match self.ready.pop_front() {
            Some(f) => PullOutcome::Item(f),
            None if self.end => PullOutcome::Eof,
            None => PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self) -> Result<()> {
        if self.end || self.failed {
            return Err(state("HEVC decoder closed or failed"));
        }
        self.failed = true;
        guarded(|| {
            self.decoder.flush();
            Ok(())
        })?;
        self.harvest(self.sent.checked_sub(1))?;
        self.end = true;
        self.failed = false;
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
            "rusty_h265.hevc.sequence.decode".into(),
            "hevc".into(),
            vec![],
            MediaKind::Video,
            Operation::Decode,
            Provider::NativeRust,
            "0.7.3".into(),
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
            "hevc",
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

/// Big-endian u32 length plus a full Annex-B AU per packet.
pub fn fixture_decode(w: u32, h: u32, count: usize, input: &[u8]) -> Result<Vec<u8>> {
    fixture_decode_format(w,h,count,PixelId::Yuv420p8,input)
}
pub fn fixture_decode_format(w: u32, h: u32, count: usize, format:PixelId, input: &[u8]) -> Result<Vec<u8>> {
    fixture_impl(w,h,count,format,input,false)
}
pub fn fixture_decode_gop(w:u32,h:u32,count:usize,format:PixelId,input:&[u8])->Result<Vec<u8>>{
    fixture_impl(w,h,count,format,input,true)
}
fn fixture_impl(w: u32, h: u32, count: usize, format:PixelId, mut input: &[u8],periodic:bool) -> Result<Vec<u8>> {
    use fm_core::codec::{Decoder as _, PushOutcome};
    use fm_core::provider::Instance;
    let s = VideoShape {
        width: w,
        height: h,
        format,
    };
    if !profile(s) || !(1..=MAX_FRAMES).contains(&count) {
        return Err(unsupported("HEVC fixture shape/count"));
    }
    let budget = MemoryBudget::new(16 * 1024 * 1024);
    let cat = crate::catalog(&budget)?;
    let c = fixture_config(s, FrameRate::new(25, 1).ok())?;
    let selected = cat.select(&c)?;
    if selected.capability().id() != "rusty_h265.hevc.sequence.decode" {
        return Err(internal("wrong HEVC provider"));
    }
    let Instance::Decode(mut dec) = selected.open()?.instance else {
        return Err(internal("HEVC decoder missing"));
    };
    let mut out = Vec::new();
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
        let key = i == 0 || (periodic&&nals(au)?.iter().any(|nal|matches!((nal[0]>>1)&63,19|20)));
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

        if i == 0 {
            if !matches!(dec.pull()?, PullOutcome::NeedInput) {
                return Err(bad("unexpected early output"));
            }
        } else {
            push_frame(&mut out, dec.pull()?, s, i - 1)?;
        }
    }
    if !input.is_empty() {
        return Err(bad("trailing records"));
    }
    dec.finish()?;
    push_frame(&mut out, dec.pull()?, s, count - 1)?;
    if !matches!(dec.pull()?, PullOutcome::Eof) {
        return Err(internal("HEVC drain mismatch"));
    }
    Ok(out)
}
fn push_frame(out: &mut Vec<u8>, p: PullOutcome<Frame>, s: VideoShape, i: usize) -> Result<()> {
    let PullOutcome::Item(f) = p else {
        return Err(bad("HEVC missing picture"));
    };
    if f.pts() != Some(Timestamp::new(i as i64, clock()))
        || f.duration() != Some(Timestamp::new(1, clock()))
    {
        return Err(internal("HEVC output timing mismatch"));
    }
    let Frame::Video(v) = f else {
        return Err(internal("HEVC nonvideo output"));
    };
    out.extend_from_slice(&copy_tight(&v, s)?);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn shape() -> VideoShape {
        VideoShape {
            width: 32,
            height: 32,
            format: PixelId::Yuv420p8,
        }
    }
    // Three black 32x32 x265 Main pictures (IDR,P,P), info SEI disabled.
    fn bytes() -> Vec<u8> {
        let hex="0000000140010c01ffff01600000030090000003000003001eba02400000000142010101600000030090000003000003001ea04208596e92930bc05a020000030002000003003210000000014401c073c0890000012801ac76071fffc46be0000000010201d0097883b0cc20000000010201d011fe20e4cc20";
        hex.as_bytes()
            .chunks_exact(2)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect()
    }
    fn pkt(i: usize, t: i64, stream: u32, epoch: u64) -> Packet {
        let b = bytes();
        let b = match i {
            0 => &b[..95],
            1 => &b[95..108],
            _ => &b[108..],
        };
        let pts = Some(Timestamp::new(t, clock()));
        Packet::new(
            StreamId(stream),
            Epoch(epoch),
            SharedBytes::copy_from_slice(&MemoryBudget::new(2048), b).unwrap(),
            PacketHeader {
                pts,
                dts: pts,
                duration: Some(Timestamp::new(1, clock())),
                flags: PacketFlags {
                    key: i == 0,
                    ..Default::default()
                },
                ..Default::default()
            },
            Default::default(),
        )
        .unwrap()
    }
    #[test]
    fn pressure_delayed_output_finish_with_unpulled_frame() {
        let mut d = Session::new(shape(), MemoryBudget::new(2 << 20));
        let p = |i: usize| pkt(i, -7 + i as i64, 0, 9);
        assert_eq!(d.submit(&p(0)).unwrap(), SubmitStatus::Accepted);
        assert!(matches!(d.receive().unwrap(), PullOutcome::NeedInput));
        assert_eq!(d.submit(&p(1)).unwrap(), SubmitStatus::Accepted);
        assert_eq!(d.submit(&p(2)).unwrap(), SubmitStatus::NeedOutput);
        let PullOutcome::Item(first) = d.receive().unwrap() else {
            panic!()
        };
        assert_eq!(first.pts().unwrap().ticks(), -7);
        assert_eq!(d.submit(&p(2)).unwrap(), SubmitStatus::Accepted);
        d.finish().unwrap();
        for t in [-6, -5] {
            let PullOutcome::Item(f) = d.receive().unwrap() else {
                panic!()
            };
            assert_eq!(f.pts(), Some(Timestamp::new(t, clock())));
            assert_eq!(f.duration(), Some(Timestamp::new(1, clock())));
        }
        assert!(matches!(d.receive().unwrap(), PullOutcome::Eof));
        assert!(d.finish().is_err());
        assert!(d.submit(&p(0)).is_err());
    }
    #[test]
    fn renewed_idr_drains_previous_gop_and_keeps_stream_clock() {
        let mut d=Session::new(shape(),MemoryBudget::new(2<<20));
        assert_eq!(d.submit(&pkt(0,7,3,7)).unwrap(),SubmitStatus::Accepted);
        assert!(matches!(d.receive().unwrap(),PullOutcome::NeedInput));
        assert_eq!(d.submit(&pkt(1,8,3,7)).unwrap(),SubmitStatus::Accepted);
        let PullOutcome::Item(first)=d.receive().unwrap()else{panic!()};
        assert_eq!(first.pts().unwrap().ticks(),7);
        // Initial IDR packet reused as a new key-marked closed GOP.
        assert_eq!(d.submit(&pkt(0,9,3,7)).unwrap(),SubmitStatus::Accepted);
        assert_eq!(d.submit(&pkt(1,10,3,7)).unwrap(),SubmitStatus::NeedOutput);
        let PullOutcome::Item(last)=d.receive().unwrap()else{panic!()};
        assert_eq!(last.pts().unwrap().ticks(),8);
        assert_eq!(d.submit(&pkt(1,10,3,7)).unwrap(),SubmitStatus::Accepted);
        let PullOutcome::Item(first)=d.receive().unwrap()else{panic!()};
        assert_eq!(first.pts().unwrap().ticks(),9);
        d.finish().unwrap();
        let PullOutcome::Item(last)=d.receive().unwrap()else{panic!()};
        assert_eq!(last.pts().unwrap().ticks(),10);
        assert!(matches!(d.receive().unwrap(),PullOutcome::Eof));
    }
    #[test]
    fn discontinuity_identity_and_reset() {
        let mut d = Session::new(shape(), MemoryBudget::new(2 << 20));
        d.submit(&pkt(0, 7, 3, 7)).unwrap();
        for (t, s, e) in [(7, 3, 7), (9, 3, 7), (8, 0, 7), (8, 3, 8)] {
            assert!(d.submit(&pkt(1, t, s, e)).is_err());
        }
        d.submit(&pkt(1, 8, 3, 7)).unwrap();
        d.discard(Epoch(8)).unwrap();
        assert!(matches!(d.receive().unwrap(), PullOutcome::NeedInput));
        assert!(d.submit(&pkt(1, 8, 3, 8)).is_err());
        d.submit(&pkt(0, -81, 3, 8)).unwrap();
        d.finish().unwrap();
        let PullOutcome::Item(f) = d.receive().unwrap() else {
            panic!()
        };
        assert_eq!(f.pts().unwrap().ticks(), -81);
    }
    #[test]
    fn fixture_planes_framing_and_quota() {
        let x = bytes();
        let mut b = Vec::new();
        for a in [&x[..95], &x[95..108], &x[108..]] {
            b.extend_from_slice(&(a.len() as u32).to_be_bytes());
            b.extend_from_slice(a);
        }
        let out = fixture_decode(32, 32, 3, &b).unwrap();
        assert_eq!(out.len(), 4608);
        for yuv in out.chunks_exact(1536) {
            assert!(yuv[..1024].iter().all(|v| *v == 16));
            assert!(yuv[1024..].iter().all(|v| *v == 128));
        }
        b.push(0);
        assert!(fixture_decode(32, 32, 3, &b).is_err());
        assert!(fixture_decode(32, 32, 33, &[]).is_err());
        let mut d = Session::new(shape(), MemoryBudget::new(1024));
        assert_eq!(
            d.submit(&pkt(0, 0, 0, 0)).unwrap_err().kind,
            ErrorKind::ResourceLimit
        );
    }
}
