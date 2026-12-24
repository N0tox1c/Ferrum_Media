//! Bounded Annex-B Constrained Baseline/Main/High low-delay I/P decoding (Main/High right/bottom crop).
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
    s.format == PixelId::Yuv420p8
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
        || s.codec_name() != "h264"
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
struct Bits {
    raw: Vec<u8>,
    n: usize,
}
impl Bits {
    fn new(nal: &[u8]) -> Result<Self> {
        let mut raw = Vec::new();
        let mut zeros = 0;
        for (i, &v) in nal.iter().enumerate() {
            if zeros == 2 {
                if v <= 2 {
                    return Err(bad("unescaped AVC delimiter"));
                }
                if v == 3 {
                    if nal.get(i + 1).is_none_or(|&b| b > 3) {
                        return Err(bad("invalid AVC emulation prevention"));
                    }
                    zeros = 0;
                    continue;
                }
            }
            zeros = if v == 0 { zeros + 1 } else { 0 };
            raw.push(v);
        }
        Ok(Self { raw, n: 0 })
    }
    fn read(&mut self, n: usize) -> Result<u32> {
        if n > 32 || self.n + n > self.raw.len() * 8 {
            return Err(bad("truncated AVC syntax"));
        }
        let v = (self.n..self.n + n).fold(0, |v, i| {
            v << 1 | u32::from((self.raw[i / 8] >> (7 - i % 8)) & 1)
        });
        self.n += n;
        Ok(v)
    }
    fn ue(&mut self) -> Result<u32> {
        let mut z = 0;
        while self.read(1)? == 0 {
            z += 1;
            if z > 20 {
                return Err(unsupported("AVC syntax prefix exceeds limit"));
            }
        }
        Ok((1 << z) - 1 + self.read(z)?)
    }
}
impl Bits {
    fn se(&mut self) -> Result<i32> {
        let v = self.ue()? as i32;
        Ok(if v % 2 == 1 { (v + 1) / 2 } else { -v / 2 })
    }
    fn trailing(&mut self) -> Result<()> {
        if self.read(1)? != 1
            || self.read((8 - self.n % 8) % 8)? != 0
            || self.n != self.raw.len() * 8
        {
            return Err(bad("PPS trailing syntax"));
        }
        Ok(())
    }
}
#[derive(Copy, Clone, PartialEq, Eq)]
struct Params {
    sps: u32,
    pps: u32,
    fb: usize,
    pb: usize,
    qp: i32,
    filter: bool,
    cabac: bool,
    weighted: bool,
    max_refs: u32,
    default_refs: u32,
}
fn sps(b: &mut Bits, shape: VideoShape) -> Result<(u32, usize, usize, u32, u32)> {
    let profile = b.read(8)?;
    let constraints = b.read(8)?;
    let level = b.read(8)?;
    if !matches!(profile,66|77|100) || constraints & 3 != 0 || (profile==66 && constraints&0x40==0) || level == 0 || level > 31 {
        return Err(unsupported("AVC profile/level unsupported"));
    }
    let id = b.ue()?;
    if profile==100 && (b.ue()?!=1 || b.ue()?!=0 || b.ue()?!=0 || b.read(1)?!=0 || b.read(1)?!=0){return Err(unsupported("High requires 8-bit 4:2:0 and no custom scaling matrices"));}
    let log_frame = b.ue()?;
    let poc = b.ue()?;
    if id > 31 || log_frame > 12 {
        return Err(bad("AVC SPS id/frame bits"));
    }
    let pb = if poc == 0 {
        let n = b.ue()?;
        if n > 12 {
            return Err(bad("AVC POC bits"));
        }
        (n + 4) as usize
    } else if poc == 2 {
        0
    } else {
        return Err(unsupported("AVC POC type"));
    };
    let refs=b.ue()?;
    let max_refs = if profile == 66 { 1 } else { 2 };
    if !(1..=max_refs).contains(&refs) || b.read(1)? != 0 {
        return Err(unsupported("AVC reference profile"));
    }
    let w = b.ue()? + 1;
    let h = b.ue()? + 1;
    if w * 16 != shape.width.next_multiple_of(16) || h * 16 != shape.height.next_multiple_of(16) || b.read(1)? != 1 {
        return Err(unsupported("AVC coded geometry or field picture"));
    }
    b.read(1)?;
    let actual=if b.read(1)?!=0 {
        if profile==66{return Err(unsupported("AVC Baseline crop"));}
        let (left,right,top,bottom)=(b.ue()?,b.ue()?,b.ue()?,b.ue()?);
        if left!=0||top!=0||right>=8||bottom>=8{return Err(unsupported("AVC crop window"));}
        (w*16-right*2,h*16-bottom*2)
    }else{(w*16,h*16)};
    if actual!=(shape.width,shape.height){return Err(unsupported("AVC display geometry mismatch"));}
    // Reject display/colour changes; timing remains caller-owned.
    if b.read(1)? != 0 {
        if b.read(1)? != 0 && b.read(8)? != 1 {
            return Err(unsupported("AVC non-square SAR"));
        }
        if b.read(1)? != 0 {
            return Err(unsupported("AVC overscan"));
        }
        if b.read(1)? != 0 {
            return Err(unsupported("AVC explicit signal/color metadata"));
        }
        if b.read(1)? != 0 {
            return Err(unsupported("AVC explicit chroma locations"));
        }
        // VUI clock is not used to invent packet timestamps.
        if b.read(1)? != 0 {
            let units = b.read(32)?;
            let scale = b.read(32)?;
            if units == 0 || u64::from(units) * 50 != u64::from(scale) {
                return Err(unsupported("VUI clock not 25fps"));
            }
            b.read(1)?;
        }
        if b.read(1)? != 0 || b.read(1)? != 0 {
            return Err(unsupported("AVC HRD timing"));
        }
        if b.read(1)? != 0 {
            return Err(unsupported("AVC picture structure timing"));
        }
        if b.read(1)? != 0 {
            b.read(1)?;
            for _ in 0..4 {
                if b.ue()? > 16 {
                    return Err(unsupported("AVC bitstream restriction"));
                }
            }
            if b.ue()? != 0 || b.ue()? != refs {
                return Err(unsupported("AVC reorder or DPB restriction"));
            }
        }
    }
    // Validate SPS trailing bits, to avoid silently admitting another syntax.
    if b.read(1)? != 1 || b.read((8 - b.n % 8) % 8)? != 0 || b.n != b.raw.len() * 8 {
        return Err(bad("AVC SPS trailing bits"));
    }
    Ok((id, (log_frame + 4) as usize, pb, profile, refs))
}
fn pps(b: &mut Bits, s: (u32, usize, usize, u32, u32)) -> Result<Params> {
    let id = b.ue()?;
    if id > 255
        || b.ue()? != s.0
        || b.read(1)? != u32::from(s.3!=66)
        || b.read(1)? != 0
        || b.ue()? != 0
    {
        return Err(unsupported("AVC entropy mode, parameter set or FMO"));
    }
    let default_minus1 = b.ue()?;
    if default_minus1 >= s.4 || b.ue()? != 0 {
        return Err(unsupported("AVC default references"));
    }
    let weighted=b.read(1)?!=0;
    if (weighted&&s.3==66)||b.read(2)?!=0{return Err(unsupported("AVC weighted prediction requires Main/High P-only profile"));}
    let qp = 26 + b.se()?;
    if !(0..=51).contains(&qp) || b.se()? != 0 || !(-12..=12).contains(&b.se()?) {
        return Err(bad("PPS initial QP"));
    }
    let filter = b.read(1)? != 0;
    b.read(1)?;
    if b.read(1)? != 0 {
        return Err(unsupported("redundant slices"));
    }
    if s.3==100 {
        let remain=b.raw.len()*8-b.n;
        if !(remain<=8 && (b.n..b.raw.len()*8).all(|i| ((b.raw[i/8]>>(7-i%8))&1)==u8::from(i==b.n))){
            b.read(1)?;
            if b.read(1)?!=0 || !(-12..=12).contains(&b.se()?){return Err(unsupported("High PPS scaling list or offset"));}
        }
    }
    b.trailing()?;
    Ok(Params {
        sps: s.0,
        pps: id,
        fb: s.1,
        pb: s.2,
        qp,
        filter,
        cabac:s.3!=66,
        weighted,
        max_refs: s.4,
        default_refs: 1 + default_minus1,
    })
}
fn pred_weight_table(b: &mut Bits, active: u32) -> Result<()> {
    if !(1..=4).contains(&active) { return Err(unsupported("AVC weighted reference count")); }
    if b.ue()?>7||b.ue()?>7{return Err(bad("AVC prediction weight denominator"));}
    let pair=|b:&mut Bits|->Result<()>{
        if !(-128..=127).contains(&b.se()?)||!(-128..=127).contains(&b.se()?){
            return Err(bad("AVC prediction weight or offset range"));
        }
        Ok(())
    };
    for index in 0..active {
        // x264 smart weighted prediction can duplicate the newest picture
        // in L0 with distinct luma weights. Chroma weights for later
        // entries and explicit weights beyond the first two remain blocked.
        if b.read(1)? != 0 {
            if index != 0 && !(index == 1 && active == 4) { return Err(unsupported("AVC explicit luma weight outside qualified list entries")); }
            pair(b)?;
        }
        if b.read(1)? != 0 {
            if index != 0 { return Err(unsupported("AVC non-default second reference chroma weights")); }
            pair(b)?;
            pair(b)?;
        }
    }
    Ok(())
}
#[derive(Copy, Clone)]
struct Previous {
    params: Params,
    frame: u32,
    poc: u32,
    retained: u32,
}
// Only sliding-window short-term references are supported. After an IDR or
// reset, validate the active count against pictures actually retained, not
// merely the count advertised by the SPS/PPS.
fn active_l0(b: &mut Bits, default: u32, cap: u32) -> Result<u32> {
    let count = if b.read(1)? == 0 {
        default
    } else {
        b.ue()?.checked_add(1).ok_or_else(|| bad("reference count overflow"))?
    };
    if count > cap {
        return Err(unsupported("active references exceed available pictures"));
    }
    Ok(count)
}
// Validate bounded short-term list modification against the exact
// sliding-window DPB. Duplicate entries are legal (smart weighted x264),
// but every target must name a currently retained picture.
fn list_l0(b: &mut Bits, frame: u32, frame_bits: usize, retained: u32, active: u32, smart: bool) -> Result<()> {
    if b.read(1)? == 0 {
        return if active <= retained { Ok(()) } else { Err(unsupported("active references exceed available pictures")) };
    }
    if !smart || active != 4 || retained != 2 { return Err(unsupported("AVC reordering requires bounded smart-weighted list")); }
    let modulus = 1u32 << frame_bits;
    let original: Vec<u32> = (1..=retained).map(|d| (frame + modulus - d) % modulus).collect();
    let mut list = original.clone();
    let mut predictor = frame;
    let mut index = 0usize;
    loop {
        let idc = b.ue()?;
        if idc == 3 { break; }
        if idc != 0 || index >= active as usize || index > list.len() {
            return Err(unsupported("AVC short-term list modification command"));
        }
        let diff = b.ue()?.checked_add(1).ok_or_else(||bad("reference difference overflow"))?;
        if diff > modulus { return Err(bad("reference difference exceeds frame number modulus")); }
        predictor = (predictor + modulus - diff) % modulus;
        if !original.contains(&predictor) { return Err(bad("reference picture not retained")); }
        list.insert(index, predictor);
        if let Some(pos) = list.iter().enumerate().skip(index + 1).find_map(|(i,&r)| (r == predictor).then_some(i)) {
            list.remove(pos);
        }
        index += 1;
    }
    if index != 4 || list.as_slice() != [original[0], original[0], original[0], original[1]] { return Err(unsupported("AVC reference list is not the qualified smart-weight pattern")); }
    Ok(())
}
fn inspect(shape: VideoShape, bytes: &[u8], prev: Option<Previous>) -> Result<(bool, Previous)> {
    if bytes.is_empty() || bytes.len() > MAX_PACKET {
        return Err(limit("AVC AU size"));
    }
    let (mut at, mut s, mut p, mut sei) = (0, None, None, false);
    let mut result=None;
    let mut first_mb=None;
    let mut slice_identity=None;
    let mut slices=0;
    let total_mb=shape.width.div_ceil(16)*shape.height.div_ceil(16);
    while at < bytes.len() {
        let n = if bytes[at..].starts_with(&[0, 0, 0, 1]) {
            4
        } else if bytes[at..].starts_with(&[0, 0, 1]) {
            3
        } else {
            return Err(bad("AVC NAL alignment"));
        };
        let off = at + n;
        let hdr = *bytes.get(off).ok_or_else(|| bad("empty AVC NAL"))?;
        let tail = &bytes[off + 1..];
        let mut end = tail
            .windows(3)
            .position(|w| w == [0, 0, 1])
            .map_or(bytes.len(), |i| off + 1 + i);
        if end < bytes.len() && end > off + 1 && bytes[end - 1] == 0 {
            end -= 1
        }
        if end <= off + 1 || hdr & 128 != 0 {
            return Err(bad("illegal AVC NAL"));
        }
        let mut b = Bits::new(&bytes[off + 1..end])?;
        at = end;
        match hdr & 31 {
            7 if slices==0 && s.is_none() && p.is_none() && hdr & 96 != 0 => {
                s = Some(sps(&mut b, shape)?);
            }
            8 if slices==0 && s.is_some() && p.is_none() && hdr & 96 != 0 => {
                p = Some(pps(&mut b, s.unwrap())?);
            }
            6 if slices==0 && p.is_some() && !sei && hdr & 96 == 0 => {
                if b.raw.first() != Some(&5) {
                    return Err(unsupported("unexpected SEI"));
                }
                let mut pos = 1;
                let mut size = 0;
                loop {
                    let v = *b.raw.get(pos).ok_or_else(|| bad("SEI extent"))?;
                    pos += 1;
                    size += v as usize;
                    if v != 255 {
                        break;
                    }
                }
                if size < 16 || b.raw.get(pos + size..) != Some(&[128][..]) {
                    return Err(bad("SEI payload"));
                }
                sei = true;
            }
            k @ (1 | 5) if hdr & 96 != 0 => {
                let key = k == 5;
                let params = if key {
                    p.ok_or_else(|| unsupported("IDR requires SPS/PPS"))?
                } else {
                    if s.is_some() {
                        return Err(unsupported("in-band change outside IDR"));
                    }
                    prev.ok_or_else(|| bad("no active reference"))?.params
                };
                let ty = if key { 2 } else { 0 };
                let mb=b.ue()?;
                slices+=1;
                if slices>16||mb>=total_mb||first_mb.map_or(mb!=0,|prev|mb<=prev)||(!params.cabac&&slices!=1)||
                    !matches!(b.ue()?,v if v==ty||v==ty+5)||b.ue()?!=params.pps {
                    return Err(unsupported("bounded ordered I/P slices; multi-slice requires Main/High CABAC"));
                }
                first_mb=Some(mb);
                let frame = b.read(params.fb)?;
                if frame
                    != if key {
                        0
                    } else {
                        (prev.unwrap().frame + 1) % (1 << params.fb)
                    }
                {
                    return Err(bad("AVC frame_num discontinuity"));
                }
                let idr_id=if key{let id=b.ue()?;if id>65535{return Err(bad("IDR id"));}Some(id)}else{None};
                let poc = if params.pb == 0 {
                    0
                } else {
                    b.read(params.pb)?
                };
                if params.pb != 0
                    && poc
                        != if key {
                            0
                        } else {
                            (prev.unwrap().poc + 2) % (1 << params.pb)
                        }
                {
                    return Err(unsupported("nonsequential POC"));
                }
                if key {
                    if b.read(1)? != 0 || b.read(1)? != 0 {
                        return Err(unsupported("IDR reference marking"));
                    }
                } else {
                    let cap = if params.cabac && params.weighted { 4 } else { prev.unwrap().retained };
                    let active = active_l0(&mut b, params.default_refs, cap)?;
                    list_l0(&mut b, frame, params.fb, prev.unwrap().retained, active, params.cabac && params.weighted)?;
                    if params.weighted { pred_weight_table(&mut b, active)?; }
                    if b.read(1)?!=0{return Err(unsupported("adaptive reference marking"));}
                }
                if params.cabac && !key && b.ue()?>2{return Err(bad("CABAC init idc"));}
                if !(0..=51).contains(&(params.qp + b.se()?)) {
                    return Err(bad("slice QP"));
                }
                let deblock=if params.filter {
                    let d=b.ue()?;if d>2{return Err(bad("deblock idc"));}
                    let (a,c)=if d!=1{(b.se()?,b.se()?)}else{(0,0)};
                    if !(-6..=6).contains(&a)||!(-6..=6).contains(&c){return Err(bad("deblock offsets"));}
                    (d,a,c)
                }else{(0,0,0)};
                let identity=(key,hdr&96,params,frame,poc,idr_id,deblock);
                if slice_identity.is_some_and(|id|id!=identity){return Err(unsupported("AVC slices differ in picture identity or deblock parameters"));}
                slice_identity=Some(identity);
                let retained = if key { 1 } else { (prev.unwrap().retained + 1).min(params.max_refs) };
                result = Some((key, Previous { params, frame, poc, retained }));
            }
            _ => return Err(unsupported("unexpected AVC NAL/order")),
        }
    }
    result.ok_or_else(||bad("missing VCL"))
}
struct FactoryImpl(MemoryBudget);
struct Session {
    shape: VideoShape,
    budget: MemoryBudget,
    decoder: rusty_h264::Decoder,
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
            decoder: rusty_h264::Decoder::new(),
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
            shape_for(c).ok_or_else(|| unsupported("unsupported AVC sequence config"))?,
            self.0.clone(),
        )))
    }
}
impl CodecBackend<Packet, Frame> for Session {
    fn submit(&mut self, p: &Packet) -> Result<SubmitStatus> {
        if self.end || self.failed {
            return Err(state("closed or failed AVC decoder"));
        }
        if self.pending.is_some() {
            return Ok(SubmitStatus::NeedOutput);
        }
        if self.sent >= MAX_FRAMES {
            return Err(limit("AVC frame cap"));
        }
        let pts = p.pts().ok_or_else(|| unsupported("AVC requires PTS"))?;
        if p.flags().discard
            || p.flags().corrupt
            || !p.metadata().is_empty()
            || !p.side_data().is_empty()
            || p.dts() != Some(pts)
            || pts.base() != clock()
            || p.duration() != Some(Timestamp::new(1, clock()))
        {
            return Err(unsupported("AVC packet timing/metadata"));
        }
        let origin = self.origin.unwrap_or((p.stream(), p.epoch(), pts.ticks()));
        if origin.0 != p.stream()
            || origin.1 != p.epoch()
            || origin.2.checked_add(self.sent as i64) != Some(pts.ticks())
            || pts.ticks() == i64::MAX
        {
            return Err(unsupported("AVC discontinuity requires reset"));
        }
        let shape = self.shape;
        let input = p.payload().as_slice();
        let coded=VideoShape{width:shape.width.next_multiple_of(16),height:shape.height.next_multiple_of(16),..shape};
        let need = 2 * input.len().min(MAX_PACKET) + 16 * coded.bytes()? + 65536;
        if need > self.budget.limit().saturating_sub(self.budget.used()) {
            return Err(limit("AVC decoder scratch/output budget"));
        }
        let (key, next) = inspect(shape, input, self.prev)?;
        if key != p.flags().key {
            return Err(bad("AVC key flag inconsistent"));
        }
        self.failed = true;
        if key {
            self.decoder = rusty_h264::Decoder::new()
        }
        let f =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.decoder.decode(input)))
                .map_err(|_| bad("AVC decoder panic"))?
                .map_err(|_| bad("AVC reconstruction failed"))?
                .ok_or_else(|| bad("AVC incomplete picture"))?;
        if f.width as u32 != shape.width || f.height as u32 != shape.height {
            return Err(bad("AVC reconstructed geometry mismatch"));
        }
        let y_size = shape.width as usize * shape.height as usize;
        if f.y.len() != y_size || f.u.len() != y_size / 4 || f.v.len() != y_size / 4 {
            return Err(bad("AVC noncanonical plane geometry"));
        }
        let mut out = Vec::with_capacity(shape.bytes()?);
        out.extend_from_slice(&f.y);
        out.extend_from_slice(&f.u);
        out.extend_from_slice(&f.v);
        if out.len() != shape.bytes()? {
            return Err(bad("AVC reconstructed plane extent mismatch"));
        }

        self.pending = Some(crate::video::canonical_frame(
            shape,
            "h264",
            p.stream(),
            p.epoch(),
            Some(pts),
            p.duration(),
            SharedBytes::copy_from_slice(&self.budget, &out)?,
        )?);
        self.decoder.recycle_frame(f);
        self.prev = Some(next);
        self.origin = Some(origin);
        self.sent += 1;
        self.failed = false;
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Frame>> {
        if self.failed {
            return Err(state("AVC decoder failed"));
        }
        Ok(match self.pending.take() {
            Some(f) => PullOutcome::Item(f),
            None if self.end => PullOutcome::Eof,
            None => PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self) -> Result<()> {
        if self.end || self.failed {
            return Err(state("AVC decoder closed or failed"));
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
            "rusty_h264.h264.sequence.decode".into(),
            "h264".into(),
            vec![],
            MediaKind::Video,
            Operation::Decode,
            Provider::NativeRust,
            "0.17.4".into(),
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
            "h264",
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
pub fn fixture_decode(w: u32, h: u32, count: usize, mut input: &[u8]) -> Result<Vec<u8>> {
    use fm_core::codec::{Decoder as _, PushOutcome};
    use fm_core::provider::Instance;
    let s = VideoShape {
        width: w,
        height: h,
        format: PixelId::Yuv420p8,
    };
    if !profile(s) || !(1..=MAX_FRAMES).contains(&count) {
        return Err(unsupported("AVC fixture shape/count"));
    }
    let budget = MemoryBudget::new(16 * 1024 * 1024);
    let cat = crate::catalog(&budget)?;
    let c = fixture_config(s, FrameRate::new(25, 1).ok())?;
    let selected = cat.select(&c)?;
    if selected.capability().id() != "rusty_h264.h264.sequence.decode" {
        return Err(internal("wrong AVC provider"));
    }
    let Instance::Decode(mut dec) = selected.open()?.instance else {
        return Err(internal("AVC decoder missing"));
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
            return Err(internal("AVC output timing mismatch"));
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
        return Err(internal("AVC drain mismatch"));
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    #[test]
    fn active_l0_override_and_idr_warmup() {
        let read = |byte, retained| active_l0(&mut Bits { raw: vec![byte], n: 0 }, 2, retained);
        assert!(read(0, 1).is_err());          // default 2, just one retained
        assert_eq!(read(0xc0, 1).unwrap(), 1); // override, ue(0)
        assert_eq!(read(0, 2).unwrap(), 2);
        assert_eq!(read(0xa0, 2).unwrap(), 2); // override, ue(1)
        assert!(read(0xb0, 2).is_err());       // override, ue(2)
    }
    #[test]
    fn short_term_l0_modification_checks_actual_dpb_and_command_extent() {
        fn bits(s: &str) -> Bits {
            let mut raw = vec![0; s.len().div_ceil(8)];
            for (i,c) in s.bytes().enumerate() { if c == b'1' { raw[i/8] |= 1 << (7-i%8); } }
            Bits{raw, n:0}
        }
        // flag=1, newest, duplicate twice (diff=16), older,
        // terminator=3. Four entries from two retained pictures.
        let smart = ["1", "11", "1000010000", "1000010000", "11", "00100"].concat();
        assert!(list_l0(&mut bits(&smart),2,4,2,4,true).is_ok());
        // no commands cannot create extra list entries.
        assert!(list_l0(&mut bits("0"),2,4,2,3,true).is_err());
        // absent third-past picture, long-term idc 2, empty modifications.
        assert!(list_l0(&mut bits("1101100100"),2,4,2,4,true).is_err());
        assert!(list_l0(&mut bits("101100100"),2,4,2,4,true).is_err());
        assert!(list_l0(&mut bits("100100"),2,4,2,4,true).is_err());
        assert!(list_l0(&mut bits(&smart),2,4,2,4,false).is_err());
        assert!(list_l0(&mut bits(&smart),0,4,2,4,true).is_ok()); // frame-number wrap
    }
    #[test]
    fn bounded_prediction_weight_syntax(){
        fn ue(bits:&mut Vec<u8>,n:u32){
            let k=n+1;let width=32-k.leading_zeros();
            bits.extend(std::iter::repeat(0).take((width-1)as usize));
            for i in (0..width).rev(){bits.push(((k>>i)&1)as u8);}
        }
        fn table(denom:u32,luma:u32,chroma:u32)->Bits{
            let mut bits=Vec::new();ue(&mut bits,denom);ue(&mut bits,0);
            bits.push(1);ue(&mut bits,luma);ue(&mut bits,0);
            bits.push(1);ue(&mut bits,chroma);ue(&mut bits,0);ue(&mut bits,0);ue(&mut bits,0);
            let mut raw=vec![0;bits.len().div_ceil(8)];
            for (i,&bit) in bits.iter().enumerate(){raw[i/8]|=bit<<(7-i%8);}
            Bits{raw,n:0}
        }
        assert!(pred_weight_table(&mut table(7,254,256),1).is_ok()); // -127/ -128
        assert!(pred_weight_table(&mut table(8,0,0),1).is_err());
        assert!(pred_weight_table(&mut table(0,255,0),1).is_err()); // +128
        assert!(pred_weight_table(&mut table(0,0,258),1).is_err()); // -129
        assert!(pred_weight_table(&mut Bits{raw:vec![],n:0},1).is_err());
        let parse = |raw: Vec<u8>, count| {
            let mut b = Bits { raw, n: 0 };
            pred_weight_table(&mut b, count).map(|_| b.n)
        };
        // Two zero-denominator default entries are consumed in full.
        assert_eq!(parse(vec![0xc0], 1).unwrap(), 4);
        assert_eq!(parse(vec![0xc0], 2).unwrap(), 6);
        assert!(parse(vec![0xc0], 5).is_err());
        // Explicit second-entry luma is admitted only in the four-entry
        // smart-weight list; chroma stays rejected.
        assert!(parse(vec![0xce, 0x00], 2).is_err());
        assert_eq!(parse(vec![0xce, 0x00], 4).unwrap(), 12);
        assert!(parse(vec![0xc4, 0xff], 4).is_err());
    }

    use super::*;
    fn shape() -> VideoShape {
        VideoShape {
            width: 32,
            height: 32,
            format: PixelId::Yuv420p8,
        }
    }
    fn aus() -> Vec<Vec<u8>> {
        let bytes =
            crate::h264_sequence11::fixture_encode(32, 32, 3, &vec![128; 32 * 32 * 3 / 2 * 3])
                .unwrap();
        let mut cuts = vec![0];
        let mut i = 0;
        while i < bytes.len() {
            let n = if bytes[i..].starts_with(&[0, 0, 0, 1]) {
                4
            } else if bytes[i..].starts_with(&[0, 0, 1]) {
                3
            } else {
                i += 1;
                continue;
            };
            if bytes[i + n] & 31 == 1 {
                cuts.push(i)
            }
            i += n + 1;
        }
        cuts.push(bytes.len());
        cuts.windows(2)
            .map(|p| bytes[p[0]..p[1]].to_vec())
            .collect()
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
    fn persistent_main_high_cabac_profile_and_timing(){
        // x264 black 32x32 @25fps, reference=1, no B, SEI removed.
        for (idr,pred) in [("00000001674d401fda25b011000003000100000300320f1832a00000000168ee0f2c80000000016588840bfffef6aefccb2b747e952cd5854f81","00000001419a2215fffe56"),("000000016764001facb44b6022000003000200000300641e3065400000000168ee0f2c8b000000016588840bfffef6aefccb2b747e952cd5854f81","00000001419a2215fffe56")]{
            let hex=|s:&str| s.as_bytes().chunks_exact(2).map(|p|u8::from_str_radix(std::str::from_utf8(p).unwrap(),16).unwrap()).collect::<Vec<_>>();
            let a=hex(idr);let p=hex(pred);
            let (_,prev)=inspect(shape(),&a,None).unwrap();
            assert!(prev.params.cabac);
            assert!(inspect(shape(),&p,None).is_err());
            let mut input=vec![];
            for au in [a,p]{input.extend_from_slice(&(au.len() as u32).to_be_bytes());input.extend_from_slice(&au);}
            let raw=fixture_decode(32,32,2,&input).unwrap();
            assert_eq!(raw.len(),3072);
            for f in raw.chunks_exact(1536){assert!(f[..1024].iter().all(|&x|x==16));assert!(f[1024..].iter().all(|&x|x==128));}
        }
    }
    #[test]
    fn persistent_backpressure_retry_drain_reset() {
        let a = aus();
        assert_eq!(a.len(), 3);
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
            pkt(&b, &a[2], -1, false, 0),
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
    fn profile_and_record_extent_fail_closed() {
        let a = aus();
        assert!(inspect(
            VideoShape {
                width: 16,
                ..shape()
            },
            &a[0],
            None
        )
        .is_err());
        let mut extra = a[0].clone();
        extra.extend_from_slice(&a[1]);
        assert!(inspect(shape(), &extra, None).is_err());
        let mut unexpected = a[1].clone();
        let first = unexpected.iter().position(|&x| x == 1).unwrap() + 1;
        unexpected[first] &= 31;
        let (_, prev) = inspect(shape(), &a[0], None).unwrap();
        assert!(inspect(shape(), &unexpected, Some(prev)).is_err());
        assert!(fixture_decode(32, 32, 1, &u32::MAX.to_be_bytes()).is_err());
    }
}
