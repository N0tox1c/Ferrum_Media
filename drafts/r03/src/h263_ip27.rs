//! Baseline H.263 I/P sequence with explicit 25fps packet clock.
use crate::video::{canonical_frame, copy_tight, VideoShape};
use oxideav_h263::YuvFrame;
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
const ID: &str = "oxideav-h263.h263.ip.decode";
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
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&matches!((s.width,s.height),(128,96)|(176,144)|(352,288))}
fn shape_for(c: &OpenConfig) -> Option<VideoShape> {
    let s = c.stream();
    if c.direction() != Direction::Decode
        || c.threads() != 1
        || c.options().is_some()
        || s.kind() != MediaKind::Video
        || s.codec_name() != "h263"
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
pub struct Sequence{w:u16,h:u16,last:Option<i64>,reference:Option<YuvFrame>}
impl Sequence{
 pub fn new(w:u16,h:u16)->Result<Self>{if !matches!((w,h),(128,96)|(176,144)|(352,288)){return Err(bad("baseline geometry"));}Ok(Self{w,h,last:None,reference:None})}
 pub fn reset(&mut self){self.last=None;self.reference=None;}
 pub fn decode(&mut self,pts:i64,data:&[u8])->Result<Vec<u8>>{
 if data.len()>512*1024{return Err(bad("picture cap"));}
 let(w,h,i)=crate::h263_parser25::ip_picture27(data)?;
 if (w,h)!=(self.w,self.h)||(!i&&self.reference.is_none())||self.last.is_some_and(|p|p.checked_add(1)!=Some(pts)){return Err(bad("reference geometry or clock mismatch"));}
 let prev=if i{None}else{self.reference.as_ref()};
 let f=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||oxideav_h263::decode_picture_no_gob0_header(data,prev,Default::default()))).map_err(|_|bad("backend panic"))?.map_err(|_|bad("invalid H263 picture"))?;
 let n=usize::from(w)*usize::from(h);
 if f.y.len()!=n||f.cb.len()!=n/4||f.cr.len()!=n/4{return Err(bad("reconstructed extent"));}
 let out=[&f.y[..],&f.cb[..],&f.cr[..]].concat();self.reference=Some(f);self.last=Some(pts);Ok(out)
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
            dec: Sequence::new(shape.width as u16,shape.height as u16).unwrap(),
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
            shape_for(c).ok_or_else(|| unsupported("H263 sequence configuration"))?,
            self.0.clone(),
        )))
    }
}
impl CodecBackend<Packet, Frame> for Session {
    fn submit(&mut self, p: &Packet) -> Result<SubmitStatus> {
        if self.failed || self.ended {
            return Err(state("H263 sequence sealed or failed"));
        }
        if self.pending.is_some() {
            return Ok(SubmitStatus::NeedOutput);
        }
        if self.sent >= MAX_FRAMES {
            return Err(limit("H263 sequence frame cap"));
        }
        if p.flags().discard
            || p.flags().corrupt
            || !p.metadata().is_empty()
            || !p.side_data().is_empty()
        {
            return Err(unsupported("H263 unexpected flags/annotations"));
        }
        let pts = p.pts().ok_or_else(|| unsupported("H263 requires PTS"))?;
        if p.dts() != Some(pts)
            || pts.base() != clock()
            || p.duration() != Some(Timestamp::new(1, clock()))
        {
            return Err(unsupported("H263 requires contiguous 25 fps PTS/DTS"));
        }
        let id = self.origin.unwrap_or((p.stream(), p.epoch(), pts.ticks()));
        if (id.0, id.1) != (p.stream(), p.epoch())
            || id.2.checked_add(self.sent as i64) != Some(pts.ticks())
        {
            return Err(unsupported("H263 discontinuity requires reset"));
        }
        pts.ticks()
            .checked_add(1)
            .ok_or_else(|| limit("H263 endpoint overflow"))?;
        let bytes = p.payload().as_slice();
        if bytes.len()>MAX_PACKET{return Err(limit("H263 packet cap"));}
        let (_,_,key)=crate::h263_parser25::ip_picture27(bytes)?;
        if key != p.flags().key {
            return Err(bad("H263 key flag disagrees with bitstream"));
        }
        // Actual output charged to shared budget. Backend scratch is bounded by
        // coded size, packet cap and fixed number of reference slots, not charged.
        if self.shape.bytes()? > self.budget.limit().saturating_sub(self.budget.used()) {
            return Err(limit("H263 output budget"));
        }
        self.failed = true;
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.dec.decode(pts.ticks(),bytes)
        }))
        .map_err(|_| bad("H263 backend failed"))??;
        self.pending = Some(canonical_frame(
            self.shape,
            "h263",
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
            return Err(state("H263 failed; reset required"));
        }
        Ok(match self.pending.take() {
            Some(f) => PullOutcome::Item(f),
            None if self.ended => PullOutcome::Eof,
            None => PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self) -> Result<()> {
        if self.ended || self.failed {
            return Err(state("H263 sealed or failed"));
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
            "h263".into(),
            vec![],
            MediaKind::Video,
            Operation::Decode,
            Provider::NativeRust,
            "0.0.10".into(),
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
            "h263",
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
        return Err(unsupported("H263 fixture shape/count"));
    }
    let budget = MemoryBudget::new(16 * 1024 * 1024);
    let cat = crate::catalog(&budget)?;
    let c = fixture_config(s, FrameRate::new(25, 1).ok())?;
    let selected = cat.select(&c)?;
    if selected.capability().id() != ID {
        return Err(state("wrong H263 sequence provider"));
    }
    let Instance::Decode(mut dec) = selected.open()?.instance else {
        return Err(state("H263 decoder missing"));
    };
    let mut out = Vec::new();
    out.try_reserve_exact(s.bytes()?)
        .map_err(|_| limit("H263 fixture allocation"))?;
    let mut count=0;while !input.is_empty(){count+=1;if count>MAX_FRAMES||input.len()<12{return Err(bad("record count/extent"));}
        let pts=Timestamp::new(i64::from_le_bytes(input[..8].try_into().unwrap()),clock());
        let sz=u32::from_le_bytes(input[8..12].try_into().unwrap())as usize;
        if sz>MAX_PACKET||sz>input.len()-12{return Err(bad("packet extent"));}
        let data=&input[12..12+sz];input=&input[12+sz..];
        let dur = Timestamp::new(1, clock());
        let key = crate::h263_parser25::ip_picture27(data)?.2;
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
            return Err(state("H263 unexpectedly blocked"));
        }
        let PullOutcome::Item(Frame::Video(v)) = dec.pull()? else {
            return Err(bad("H263 missing shown frame"));
        };
        let f = Frame::Video(v);
        if f.pts() != Some(pts)
            || f.duration() != Some(dur)
            || f.stream() != StreamId(0)
            || f.epoch() != Epoch(0)
        {
            return Err(bad("H263 output identity/timing"));
        }
        if let Frame::Video(v) = f {
            out.extend_from_slice(&copy_tight(&v, s)?);
        }
        if !matches!(dec.pull()?, PullOutcome::NeedInput) {
            return Err(bad("H263 unexpected output count"));
        }
    }
    if !input.is_empty() {
        return Err(bad("H263 trailing packet"));
    }
    dec.finish()?;
    if !matches!(dec.pull()?, PullOutcome::Eof) {
        return Err(bad("H263 unexpected flush output"));
    }
    Ok(out)
}

#[cfg(test)]mod tests{use super::*;#[test]fn reset_clock_and_reference(){let mut d=Sequence::new(128,96).unwrap();let f=YuvFrame{y:vec![96;128*96],cb:vec![128;64*48],cr:vec![128;64*48],luma_width:128,luma_height:96};let i=oxideav_h263::encode_intra_picture(&f,5,0).unwrap();assert!(d.decode(-3,&i).is_ok());assert!(d.decode(0,&i).is_err());assert!(d.decode(-2,&i).is_ok());d.reset();assert!(d.decode(0,&i).is_ok());}}
#[cfg(test)]
mod spi_tests {
 use super::*;
 #[test]fn pressure_and_terminal_reset(){
 let shape=VideoShape{width:128,height:96,format:PixelId::Yuv420p8};
 let budget=MemoryBudget::new(1<<20);let mut s=Session::new(shape,budget.clone());
 let f=YuvFrame{y:vec![96;128*96],cb:vec![128;64*48],cr:vec![128;64*48],luma_width:128,luma_height:96};
 let i=oxideav_h263::encode_intra_picture(&f,5,0).unwrap();
 let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&i).unwrap(),PacketHeader{pts:Some(Timestamp::new(-1,clock())),dts:Some(Timestamp::new(-1,clock())),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default()).unwrap();
 assert!(matches!(s.submit(&p).unwrap(),SubmitStatus::Accepted));assert!(matches!(s.submit(&p).unwrap(),SubmitStatus::NeedOutput));
 s.finish().unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::Item(_)));assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));s.discard(Epoch(1)).unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::NeedInput));
 }
}
