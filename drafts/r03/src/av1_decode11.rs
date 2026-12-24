//! AV1 reduced-still-picture decoder (low-overhead OBU).
//! Self-contained single frame in the negotiated bounded format, limited range, no
//! display rescale, explicit chroma positioning, metadata, or film grain.
//! Actual reconstruction is provided by the audited Fabric AV1 Rust crate.
use crate::video::{canonical_frame, VideoShape};
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend};
use fm_core::{
    Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase,
};

const MAX_PACKET: usize = 512 * 1024;
fn bad(s: &'static str) -> MediaError {
    MediaError::new(ErrorKind::InvalidData, s)
}
fn unsupported(s: &'static str) -> MediaError {
    MediaError::new(ErrorKind::Unsupported, s)
}
fn profile(s: VideoShape) -> bool {
    matches!(s.format, PixelId::Yuv420p8 | PixelId::Yuv420p10Le | PixelId::Yuv444p8 | PixelId::Gray8 | PixelId::Gray10Le | PixelId::Gray12Le | PixelId::Yuv422p10Le | PixelId::Yuv420p12Le | PixelId::Yuv444p12Le)
        && (16..=640).contains(&s.width)
        && (16..=480).contains(&s.height)
        && crate::av1_encode::geometry_aligned(s)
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
pub(crate) fn sequence_profile(shape:VideoShape)->u32{
    match shape.format{PixelId::Yuv444p8=>1,PixelId::Yuv422p10Le|PixelId::Yuv420p12Le|PixelId::Yuv444p12Le|PixelId::Gray12Le=>2,_=>0}
}
fn subsampling(shape:VideoShape)->(bool,bool){
    match shape.format{PixelId::Yuv422p10Le=>(true,false),PixelId::Yuv444p8|PixelId::Yuv444p12Le=>(false,false),_=>(true,true)}
}
/// Shared color_config preflight for still and persistent decode. Reject all
/// unnegotiated bit depth/chroma, color signalling and noncanonical layouts.
pub(crate) fn color_header(shape:VideoShape,mut f:impl FnMut(usize)->Result<u32>)->Result<()>{
    let p=sequence_profile(shape);let depth=crate::av1_encode::bit_depth(shape);let mono=crate::av1_encode::monochrome(shape);
    if f(1)?!=u32::from(depth>8)||(p==2&&f(1)?!=u32::from(depth==12))||
        (p!=1&&f(1)?!=u32::from(mono)){return Err(unsupported("AV1 negotiated bit depth/monochrome mismatch"))}
    if f(1)?!=0&&f(24)?!=0x020202{return Err(unsupported("AV1 explicit color metadata"))}
    if f(1)?!=0{return Err(unsupported("AV1 requires limited range"))}
    if mono{return Ok(())}
    let (sx,sy)=subsampling(shape);
    if p==2&&depth==12{
        if f(1)?!=u32::from(sx)||(sx&&f(1)?!=u32::from(sy)){return Err(unsupported("AV1 negotiated chroma mismatch"))}
    }
    if sx&&sy&&f(2)?!=0{return Err(unsupported("AV1 requires unspecified chroma location"))}
    f(1)?; // separate_uv_delta_q
    Ok(())
}
/// Convert native output without any scaling, color transform or depth change.
pub(crate) fn picture_bytes(shape:VideoShape,f:fabric_av1::Picture)->Result<Vec<u8>>{
    let (w,h)=(shape.width as usize,shape.height as usize);let depth=crate::av1_encode::bit_depth(shape);
    let mono=crate::av1_encode::monochrome(shape);let (sx,sy)=subsampling(shape);
    if f.width!=w||f.height!=h||usize::from(f.bit_depth)!=depth||f.monochrome!=mono||
        f.subsampling_x!=sx||f.subsampling_y!=sy||f.full_range||f.matrix_coefficients!=2{return Err(bad("AV1 output geometry/color mismatch"))}
    let (cw,ch)=crate::av1_encode::chroma_extent(shape);
    let mut out=Vec::new();out.try_reserve_exact(shape.bytes()?).map_err(|_|bad("AV1 output allocation"))?;
    for (i,(plane,stride,pw,ph)) in [(f.y,f.y_stride,w,h),(f.u,f.uv_stride,cw,ch),(f.v,f.uv_stride,cw,ch)].into_iter().enumerate(){
        if mono&&i>0 {if plane.len()!=0{return Err(bad("AV1 monochrome carries chroma bytes"))}continue}
        if stride<pw||plane.len()!=stride.checked_mul(ph).ok_or_else(||bad("AV1 plane extent overflow"))?{return Err(bad("AV1 plane shape"))}
        match (depth,plane){
            (8,fabric_av1::Samples::Eight(v))=>for row in v.chunks_exact(stride){out.extend_from_slice(&row[..pw]);},
            (10|12,fabric_av1::Samples::High(v))=>for row in v.chunks_exact(stride){for &x in &row[..pw]{
                if usize::from(x)>=1<<depth{return Err(bad("AV1 invalid high-depth sample"))}
                out.extend_from_slice(&x.to_le_bytes());}},
            _=>return Err(bad("AV1 output storage depth"))
        }
    }
    if out.len()!=shape.bytes()?{return Err(bad("AV1 output extent"))}
    Ok(out)
}

/// AV1 §5.5 reduced still header: the frame uses sequence maximum size and no
/// inter references. Validate size before delegating any reconstruction allocation.
fn sequence(payload: &[u8], shape: VideoShape) -> Result<bool> {
    let mut b = Bits::new(payload);
    if b.f(3)? != sequence_profile(shape) || b.f(1)? != 1 || b.f(1)? != 1 {
        return Err(unsupported("AV1 selected Main/High reduced-still header required"));
    }
    b.f(5)?; // level_idx
    let wb = b.f(4)? + 1;
    let hb = b.f(4)? + 1;
    if b.f(wb as usize)? + 1 != shape.width || b.f(hb as usize)? + 1 != shape.height {
        return Err(unsupported("AV1 sequence dimensions"));
    }
    b.f(3)?; // SB size, filter intra, intra edge filter
    let superres = b.f(1)? != 0;
    b.f(2)?; // CDEF, restoration
    color_header(shape,|n|b.f(n))?;
    if b.f(1)? != 0 {
        return Err(unsupported("AV1 film grain"));
    }
    if b.f(1)? != 1 {
        return Err(bad("AV1 sequence trailing one"));
    }
    while b.pos < payload.len() * 8 {
        if b.f(1)? != 0 {
            return Err(bad("AV1 sequence padding"));
        }
    }
    Ok(superres)
}
fn frame_prefix(payload: &[u8], superres: bool) -> Result<()> {
    let mut b = Bits::new(payload);
    b.f(1)?; // disable_cdf_update
    if b.f(1)? != 0 {
        b.f(1)?;
    } // allow_screen_content_tools, force_integer_mv
    if superres && b.f(1)? != 0 {
        return Err(unsupported("AV1 superres scaling"));
    }
    if b.f(1)? != 0 {
        return Err(unsupported("AV1 noncanonical render size"));
    }
    Ok(())
}
fn validate(shape: VideoShape, input: &[u8]) -> Result<()> {
    if !profile(shape) {
        return Err(unsupported("AV1 geometry outside still profile"));
    }
    if input.is_empty() || input.len() > MAX_PACKET {
        return Err(bad("AV1 packet extent"));
    }
    let mut at = 0;
    let (mut td, mut seq, mut frame) = (false, None, false);
    while at < input.len() {
        let h = input[at];
        at += 1;
        if h & 0x87 != 2 || frame {
            return Err(unsupported("AV1 OBU must be base layer, sized and ordered"));
        }
        let mut size = 0usize;
        let mut ended = false;
        for i in 0..4 {
            let v = *input
                .get(at)
                .ok_or_else(|| bad("AV1 truncated OBU length"))?;
            at += 1;
            size |= usize::from(v & 127) << (7 * i);
            if v & 128 == 0 {
                ended = true;
                break;
            }
        }
        if !ended {
            return Err(bad("AV1 OBU size limit"));
        }
        let end = at
            .checked_add(size)
            .ok_or_else(|| bad("AV1 OBU extent overflow"))?;
        let data = input
            .get(at..end)
            .ok_or_else(|| bad("AV1 truncated OBU body"))?;
        match (h >> 3) & 15 {
            2 if !td && seq.is_none() && data.is_empty() => td = true,
            1 if seq.is_none() => seq = Some(sequence(data, shape)?),
            6 if seq.is_some() => {
                frame_prefix(data, seq.unwrap())?;
                frame = true;
            }
            _ => {
                return Err(unsupported(
                    "AV1 requires sequence+single frame OBU (optional delimiter)",
                ))
            }
        }
        at = end;
    }
    if !frame {
        return Err(bad("AV1 missing complete frame"));
    }
    Ok(())
}
fn decode_picture(shape: VideoShape, input: &[u8]) -> Result<Vec<u8>> {
    validate(shape, input)?;
    let mut d = fabric_av1::Decoder::new();
    let mut frames = d
        .decode(input)
        .map_err(|_| bad("AV1 reconstruction failed"))?;
    if frames.len() != 1 {
        return Err(bad("AV1 expected exactly one output"));
    }
    let f = frames.pop().ok_or_else(|| bad("AV1 missing picture"))?;
    picture_bytes(shape,f)
}
fn shape_for(cfg: &OpenConfig) -> Option<VideoShape> {
    let s = cfg.stream();
    if cfg.direction() != Direction::Decode
        || cfg.threads() != 1
        || cfg.options().is_some()
        || s.kind() != MediaKind::Video
        || s.codec_name() != "av1"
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
    let sz = v.coded?;
    let sh = VideoShape {
        width: sz.width,
        height: sz.height,
        format: v.pixel_id?,
    };
    profile(sh).then_some(sh)
}
struct FactoryImpl(MemoryBudget);
struct Session {
    shape: VideoShape,
    budget: MemoryBudget,
    clock: Option<TimeBase>,
    pending: Option<Frame>,
    end: bool,
}
impl DecodeFactory for FactoryImpl {
    fn probe(&self, cfg: &OpenConfig) -> Result<Support> {
        Ok(if shape_for(cfg).is_some() {
            Support::Supported
        } else {
            Support::Unsupported
        })
    }
    fn open(&self, cfg: &OpenConfig) -> Result<Box<DecodeBackend>> {
        Ok(Box::new(Session {
            shape: shape_for(cfg).ok_or_else(|| unsupported("unsupported AV1 shape"))?,
            budget: self.0.clone(),
            clock: cfg.stream().time_base(),
            pending: None,
            end: false,
        }))
    }
}
impl CodecBackend<Packet, Frame> for Session {
    fn submit(&mut self, p: &Packet) -> Result<SubmitStatus> {
        if self.end {
            return Err(MediaError::new(
                ErrorKind::InvalidState,
                "closed AV1 decoder",
            ));
        }
        if self.pending.is_some() {
            return Ok(SubmitStatus::NeedOutput);
        }
        if p.flags().corrupt
            || p.flags().discard
            || !p.metadata().is_empty()
            || !p.side_data().is_empty()
            || p.dts().is_some_and(|x| Some(x) != p.pts())
            || [p.pts(), p.duration()]
                .into_iter()
                .flatten()
                .any(|t| Some(t.base()) != self.clock)
        {
            return Err(unsupported("AV1 packet metadata/timing"));
        }
        if self.shape.bytes()? > self.budget.limit().saturating_sub(self.budget.used()) {
            return Err(MediaError::new(
                ErrorKind::ResourceLimit,
                "AV1 output quota",
            ));
        }
        let raw = decode_picture(self.shape, p.payload().as_slice())?;
        self.pending = Some(canonical_frame(
            self.shape,
            "av1",
            p.stream(),
            p.epoch(),
            p.pts(),
            p.duration(),
            SharedBytes::copy_from_slice(&self.budget, &raw)?,
        )?);
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Frame>> {
        Ok(match self.pending.take() {
            Some(f) => PullOutcome::Item(f),
            None if self.end => PullOutcome::Eof,
            None => PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self) -> Result<()> {
        self.end = true;
        Ok(())
    }
    fn discard(&mut self, _: Epoch) -> Result<()> {
        self.end = false;
        self.pending = None;
        Ok(())
    }
}
pub fn register(b: &mut CatalogBuilder, budget: &MemoryBudget) -> Result<()> {
    b.register(
        Capability::new(
            "rust.fabric_av1.av1.decode".into(),
            "av1".into(),
            vec![],
            MediaKind::Video,
            Operation::Decode,
            Provider::NativeRust,
            "0.1.1".into(),
            0,
            Availability::DeclaredAvailable,
        )?,
        Factory::Decode(Box::new(FactoryImpl(budget.clone()))),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::{packet::PacketHeader, StreamId, Timestamp};
    fn shape() -> VideoShape {
        VideoShape {
            width: 16,
            height: 16,
            format: PixelId::Yuv420p8,
        }
    }
    // libaom-generated 16x16 black, reduced-still-picture Main.
    fn au() -> Vec<u8> {
        let s = "12000a06180cffdb0080320d180000005000000000a98e58d4";
        s.as_bytes()
            .chunks_exact(2)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect()
    }
    #[test]
    fn ordinary_still_reconstruction_and_strict_extent() {
        let raw = decode_picture(shape(), &au()).unwrap();
        assert_eq!(raw.len(), 384);
        assert!(raw[..256].iter().all(|&x| x == 16));
        assert!(raw[256..].iter().all(|&x| x == 128));
        assert!(decode_picture(
            VideoShape {
                width: 32,
                ..shape()
            },
            &au()
        )
        .is_err());
        assert!(decode_picture(shape(), &[]).is_err());
        assert!(decode_picture(shape(), &au()[..10]).is_err());
        assert!(decode_picture(shape(), &[au(), au()].concat()).is_err());
    }
    #[test]
    fn submit_backpressure_drain_reset_timing_and_budget() {
        let clock = TimeBase::new(1, 25).unwrap();
        let pts = Some(Timestamp::new(-4, clock));
        let duration = Some(Timestamp::new(1, clock));
        let p = Packet::new(
            StreamId(3),
            Epoch(1),
            SharedBytes::copy_from_slice(&MemoryBudget::new(512), &au()).unwrap(),
            PacketHeader {
                pts,
                dts: pts,
                duration,
                ..Default::default()
            },
            Default::default(),
        )
        .unwrap();
        let mut s = Session {
            shape: shape(),
            budget: MemoryBudget::new(384),
            clock: Some(clock),
            pending: None,
            end: false,
        };
        assert_eq!(s.submit(&p).unwrap(), SubmitStatus::Accepted);
        assert_eq!(s.submit(&p).unwrap(), SubmitStatus::NeedOutput);
        s.finish().unwrap();
        let PullOutcome::Item(frame) = s.receive().unwrap() else {
            panic!("missing frame")
        };
        assert_eq!(frame.pts(), pts);
        assert_eq!(frame.duration(), duration);
        assert!(matches!(s.receive().unwrap(), PullOutcome::Eof));
        assert!(s.submit(&p).is_err());
        s.discard(Epoch(2)).unwrap();
        assert_eq!(s.submit(&p).unwrap_err().kind, ErrorKind::ResourceLimit);
        drop(frame);
        assert_eq!(s.submit(&p).unwrap(), SubmitStatus::Accepted);
    }

    #[test]
    fn ten_bit_main_still_and_depth_mismatch() {
        let s = "12000a06180cffdb8080320d180000005000000000a98e58d4";
        let data: Vec<u8> = s
            .as_bytes()
            .chunks_exact(2)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect();
        let sh = VideoShape {
            format: PixelId::Yuv420p10Le,
            ..shape()
        };
        let raw = decode_picture(sh, &data).unwrap();
        assert_eq!(raw.len(), 768);
        assert!(raw[..512]
            .chunks_exact(2)
            .all(|p| u16::from_le_bytes([p[0], p[1]]) == 67));
        assert!(raw[512..]
            .chunks_exact(2)
            .all(|p| u16::from_le_bytes([p[0], p[1]]) == 512));
        assert!(decode_picture(shape(), &data).is_err());
        assert!(decode_picture(sh, &au()).is_err());
    }
}
