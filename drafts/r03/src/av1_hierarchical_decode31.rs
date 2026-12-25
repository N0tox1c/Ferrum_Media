//! Bounded AV1 Main hierarchical GOP8 temporal unit decoding (hidden references and show-existing).
use crate::video::{copy_tight, VideoShape};
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags, PacketHeader};
use fm_core::params::{FrameRate, MediaParams,ProfileId};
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
const GOP:usize=8;
use crate::av1_hierarchical30::{GOP16,GOP32,GOP32_FORMATS,gop16_profile,gop32_profile,frame_cap};
fn gop32_id(pixel:PixelId)->Option<&'static str>{match pixel{PixelId::Yuv420p8=>Some("rust.fabric_av1.av1.hierarchical-gop32-4208.decode"),PixelId::Yuv420p10Le=>Some("rust.fabric_av1.av1.hierarchical-gop32-42010.decode"),PixelId::Yuv420p12Le=>Some("rust.fabric_av1.av1.hierarchical-gop32-42012.decode"),PixelId::Yuv422p10Le=>Some("rust.fabric_av1.av1.hierarchical-gop32-42210.decode"),PixelId::Yuv444p8=>Some("rust.fabric_av1.av1.hierarchical-gop32-4448.decode"),PixelId::Yuv444p12Le=>Some("rust.fabric_av1.av1.hierarchical-gop32-44412.decode"),PixelId::Gray8=>Some("rust.fabric_av1.av1.hierarchical-gop32-gray8.decode"),PixelId::Gray10Le=>Some("rust.fabric_av1.av1.hierarchical-gop32-gray10.decode"),PixelId::Gray12Le=>Some("rust.fabric_av1.av1.hierarchical-gop32-gray12.decode"),_=>None}}

fn gop16_id(pixel:PixelId)->Option<&'static str>{match pixel{PixelId::Yuv420p10Le=>Some("rust.fabric_av1.av1.hierarchical-gop16-10bit.decode"),PixelId::Yuv420p12Le=>Some("rust.fabric_av1.av1.hierarchical-gop16-42012.decode"),PixelId::Yuv444p12Le=>Some("rust.fabric_av1.av1.hierarchical-gop16-44412.decode"),PixelId::Yuv420p8=>Some("rust.fabric_av1.av1.hierarchical-gop16-4208.decode"),PixelId::Yuv444p8=>Some("rust.fabric_av1.av1.hierarchical-gop16-4448.decode"),PixelId::Yuv422p10Le=>Some("rust.fabric_av1.av1.hierarchical-gop16-42210.decode"),PixelId::Gray8=>Some("rust.fabric_av1.av1.hierarchical-gop16-gray8.decode"),PixelId::Gray10Le=>Some("rust.fabric_av1.av1.hierarchical-gop16-gray10.decode"),PixelId::Gray12Le=>Some("rust.fabric_av1.av1.hierarchical-gop16-gray12.decode"),_=>None}}
const PROFILE:&str="hierarchical-gop8";
const PROFILE10:&str="hierarchical-gop8-10bit";
const DEC10:&str="rust.fabric_av1.av1.hierarchical10.decode";
const DEC444:&str="rust.fabric_av1.av1.hierarchical444.decode";
const PROFILE444:&str="hierarchical-gop8-444";
const DEC42210:&str="rust.fabric_av1.av1.hierarchical42210.decode";
const PROFILE42210:&str="hierarchical-gop8-42210";
const DECGRAY12:&str="rust.fabric_av1.av1.hierarchicalgray12.decode";
const PROFILEGRAY12:&str="hierarchical-gop8-gray12";
const DECGRAY10:&str="rust.fabric_av1.av1.hierarchicalgray10.decode";
const PROFILEGRAY10:&str="hierarchical-gop8-gray10";
const DECGRAY8:&str="rust.fabric_av1.av1.hierarchicalgray8.decode";
const PROFILEGRAY8:&str="hierarchical-gop8-gray8";
const DEC44412:&str="rust.fabric_av1.av1.hierarchical44412.decode";
const PROFILE44412:&str="hierarchical-gop8-44412";
const DEC42012:&str="rust.fabric_av1.av1.hierarchical42012.decode";
const PROFILE42012:&str="hierarchical-gop8-42012";
const DEC:&str="rust.fabric_av1.av1.hierarchical.decode";
fn profile(s:VideoShape)->bool{matches!(s.format,PixelId::Yuv420p8|PixelId::Yuv420p10Le|PixelId::Yuv444p8|PixelId::Yuv422p10Le|PixelId::Yuv420p12Le|PixelId::Gray8|PixelId::Gray10Le|PixelId::Gray12Le|PixelId::Yuv444p12Le)&&(16..=160).contains(&s.width)&&(16..=128).contains(&s.height)&&s.width%2==0&&s.height%2==0}
#[cfg(test)]fn shape_for(c:&OpenConfig)->Option<VideoShape>{shape_for_gop(c,GOP)}
fn shape_for_gop(c: &OpenConfig,gop:usize) -> Option<VideoShape> {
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
    if p.coding.level.is_some()||p.coding.bitrate_bps.is_some() {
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
    (profile(shape)&&matches!(&p.coding.profile,Some(ProfileId::Named(x)) if Some(x.as_str())==if gop==GOP32{gop32_profile(shape.format)}else if gop==GOP16{gop16_profile(shape.format)}else{Some(match shape.format{PixelId::Yuv420p10Le=>PROFILE10,PixelId::Yuv444p8=>PROFILE444,PixelId::Yuv422p10Le=>PROFILE42210,PixelId::Gray12Le=>PROFILEGRAY12,PixelId::Gray10Le=>PROFILEGRAY10,PixelId::Gray8=>PROFILEGRAY8,PixelId::Yuv444p12Le=>PROFILE44412,PixelId::Yuv420p12Le=>PROFILE42012,_=>PROFILE})})).then_some(shape)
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
fn header(shape: VideoShape, bytes: &[u8],gop:usize) -> Result<Previous> {
    let mut b = Bits::new(bytes);
    if b.f(5)? != crate::av1_decode11::sequence_profile(shape)<<2 {
        return Err(unsupported("AV1 selected Main/High sequence required"));
    }
    if b.f(1)? != 1 {return Err(unsupported("AV1 hierarchical timing info required"))} else {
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
    if order_bits<gop.trailing_zeros() as usize{return Err(unsupported("AV1 hierarchical order hints required"))}
    if b.f(1)? != 0 {
        return Err(unsupported("AV1 superres"));
    }
    b.f(2)?;
    crate::av1_decode11::color_header(shape,|n|b.f(n))?;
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

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Slot{hint:u32,hidden:bool}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct RefState{sequence:Previous,slots:[Option<Slot>;8]}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Tu{key:bool,hidden:usize,existing:bool}
/// Preflight every coded frame's allocation-controlling fields before the native decoder.
/// Only fixed-size explicit references, complete frame OBUs and show-existing headers.
#[cfg(test)]fn inspect(shape:VideoShape,input:&[u8],prev:Option<RefState>,expected:usize)->Result<(Tu,RefState)>{inspect_gop(shape,input,prev,expected,GOP)}
fn inspect_gop(shape:VideoShape,mut input:&[u8],prev:Option<RefState>,expected:usize,gop:usize)->Result<(Tu,RefState)>{
 if input.is_empty()||input.len()>MAX_PACKET{return Err(bad("AV1 TU extent"))}
 let mut s=prev;let mut td=false;let mut seq=false;let mut shown=false;let mut obus=0;
 let mut got=Tu{key:false,hidden:0,existing:false};let want=(expected%gop)as u32;
 while let Some((&h,rest))=input.split_first(){
  input=rest;obus+=1;if h&0x87!=2||obus>16||shown{return Err(unsupported("AV1 TU OBU framing/order"))}
  let mut n=0usize;for i in 0..4{let (&b,r)=input.split_first().ok_or_else(||bad("AV1 OBU length"))?;input=r;n|=usize::from(b&127)<<(7*i);if b&128==0{break}if i==3{return Err(bad("AV1 OBU length cap"))}}
  let (p,r)=input.split_at_checked(n).ok_or_else(||bad("AV1 truncated OBU"))?;input=r;
  match(h>>3)&15{
   2 if obus==1&&p.is_empty()=>td=true,
   1 if td&&obus==2&&!seq&&want==0=>{seq=true;s=Some(RefState{sequence:header(shape,p,gop)?,slots:[None;8]});}
   3 if td&&!seq&&want!=0=>{
    let st=s.as_mut().ok_or_else(||bad("AV1 show-existing requires reference state"))?;
    let mut b=Bits::new(p);if b.f(1)?!=1{return Err(unsupported("AV1 only show-existing standalone frame header"))}
    let i=b.f(3)? as usize;let slot=st.slots[i].ok_or_else(||bad("AV1 show-existing references absent slot"))?;
    if !slot.hidden||slot.hint!=want{return Err(bad("AV1 show-existing display order or slot mismatch"))}
    if b.f(1)?!=1||p.len()*8-b.pos>=8{return Err(bad("AV1 show-existing trailing bits"))}
    while b.pos<p.len()*8{if b.f(1)?!=0{return Err(bad("AV1 show-existing padding"))}}
    for slot in st.slots.iter_mut().flatten(){if slot.hint==want{slot.hidden=false}}
    shown=true;got.existing=true;
   }
   6 if td=>{
    let st=s.as_mut().ok_or_else(||bad("AV1 coded picture needs sequence state"))?;
    let mut b=Bits::new(p);if b.f(1)?!=0{return Err(unsupported("AV1 frame OBU cannot show existing"))}
    let ft=b.f(2)?;let show=b.f(1)?!=0;let key=ft==0;
    if ft>1||key&&(!seq||!show||want!=0||got.hidden!=0)||!key&&(seq||want==0){return Err(unsupported("AV1 hierarchical key/inter placement"))}
    if !show&&b.f(1)?!=1{return Err(unsupported("AV1 hidden reference not showable"))}
    let resilient=key||b.f(1)?!=0;
    b.f(1)?; // disable_cdf_update
    let screen=if st.sequence.screen==2{b.f(1)?}else{st.sequence.screen};
    if screen!=0&&st.sequence.integer==2{b.f(1)?;}
    if b.f(1)?!=0{return Err(unsupported("AV1 frame size override"))}
    let order=b.f(st.sequence.order_bits)?;
    if show&&order!=want||!show&&(order<=want||order>=gop as u32){return Err(bad("AV1 hierarchical order hint mismatch"))}
    let mut refresh=255u32;
    if !key{
      let primary=if !resilient{b.f(3)?}else{7};
      refresh=b.f(8)?;
      if !show&&refresh==0{return Err(bad("AV1 hidden picture must refresh reference"))}
      if resilient{
        for i in 0..8{let hint=b.f(st.sequence.order_bits)?;if st.slots[i].is_some_and(|x|x.hint!=hint){st.slots[i]=None;}}
      }
      if b.f(1)?!=0{return Err(unsupported("AV1 hierarchical short reference signaling"))}
      let mut refs=[0usize;7];for i in &mut refs{*i=b.f(3)? as usize;if st.slots[*i].is_none(){return Err(bad("AV1 inter picture refers to absent slot"))}}
      if primary<7&&st.slots[refs[primary as usize]].is_none(){return Err(bad("AV1 primary reference missing"))}
    }
    if b.f(1)?!=0{return Err(unsupported("AV1 explicit render dimensions"))}
    for i in 0..8{if refresh&(1<<i)!=0{st.slots[i]=Some(Slot{hint:order,hidden:!show});}}
    if show{got.key=key;shown=true;}else{got.hidden+=1;if got.hidden>4{return Err(limit("AV1 hidden reference cap"))}}
   },
   _=>return Err(unsupported("AV1 hierarchical unexpected OBU")),
  }
 }
 if !td||!shown||seq!=got.key||got.key!=(want==0){return Err(bad("AV1 hierarchical temporal unit missing display or key"))}
 Ok((got,s.ok_or_else(||bad("AV1 missing sequence state"))?))
}
struct FactoryImpl(MemoryBudget, PixelId,usize);
struct Session {
    shape: VideoShape,
    gop:usize,
    budget: MemoryBudget,
    decoder: fabric_av1::Decoder,
    prev: Option<RefState>,
    origin: Option<(StreamId, Epoch, i64)>,
    sent: usize,
    pending: Option<Frame>,
    end: bool,
    failed: bool,
}
impl Session {
    #[cfg(test)]fn new(shape:VideoShape,budget:MemoryBudget)->Self{Self::new_gop(shape,budget,GOP)}
    fn new_gop(shape: VideoShape, budget: MemoryBudget,gop:usize) -> Self {
        Self {
            shape,
            gop,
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
        Ok(if shape_for_gop(c,self.2).is_some_and(|s|s.format==self.1) {
            Support::Supported
        } else {
            Support::Unsupported
        })
    }
    fn open(&self, c: &OpenConfig) -> Result<Box<DecodeBackend>> {
        Ok(Box::new(Session::new_gop(
            shape_for_gop(c,self.2).filter(|s|s.format==self.1).ok_or_else(|| unsupported("unsupported AV1 sequence config"))?,
            self.0.clone(),self.2,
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
        if self.sent >= frame_cap(self.gop) {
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
        let need = 2 * input.len().min(MAX_PACKET) + 24 * shape.bytes()? + 65536;
        if need > self.budget.limit().saturating_sub(self.budget.used()) {
            return Err(limit("AV1 decoder scratch/output budget"));
        }
        let (tu, next) = inspect_gop(shape, input, self.prev,self.sent,self.gop)?;let key=tu.key;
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
        let out=crate::av1_decode11::picture_bytes(shape,f)?;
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
        *self = Session::new_gop(self.shape, self.budget.clone(),self.gop);
        Ok(())
    }
}
pub fn register(b: &mut CatalogBuilder, budget: &MemoryBudget) -> Result<()> {
    for (id,fmt) in [(DEC,PixelId::Yuv420p8),(DEC10,PixelId::Yuv420p10Le),(DEC444,PixelId::Yuv444p8),(DEC42210,PixelId::Yuv422p10Le),(DECGRAY12,PixelId::Gray12Le),(DECGRAY10,PixelId::Gray10Le),(DECGRAY8,PixelId::Gray8),(DEC44412,PixelId::Yuv444p12Le),(DEC42012,PixelId::Yuv420p12Le)] { b.register(
        Capability::new(
            id.into(),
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
        Factory::Decode(Box::new(FactoryImpl(budget.clone(),fmt,GOP))),
    )?; }
    for fmt in [PixelId::Yuv420p10Le,PixelId::Yuv420p12Le,PixelId::Yuv444p12Le,PixelId::Yuv420p8,PixelId::Yuv444p8,PixelId::Yuv422p10Le,PixelId::Gray8,PixelId::Gray10Le,PixelId::Gray12Le]{b.register(Capability::new(gop16_id(fmt).unwrap().into(),"av1".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.1.1".into(),1,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(FactoryImpl(budget.clone(),fmt,GOP16))))?;}
    for fmt in GOP32_FORMATS{b.register(Capability::new(gop32_id(fmt).unwrap().into(),"av1".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.1.1".into(),1,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(FactoryImpl(budget.clone(),fmt,GOP32))))?;}
    Ok(())
}

#[cfg(test)]fn fixture_config(s:VideoShape,rate:Option<FrameRate>)->Result<OpenConfig>{fixture_config_gop(s,rate,GOP)}
fn fixture_config_gop(s: VideoShape, rate: Option<FrameRate>,gop:usize) -> Result<OpenConfig> {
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
                    coding: fm_core::params::CodingHints{profile:Some(ProfileId::Named((if gop==GOP32{gop32_profile(s.format).ok_or_else(||unsupported("AV1 GOP32 profile"))?}else if gop==GOP16{gop16_profile(s.format).ok_or_else(||unsupported("AV1 GOP16 profile"))?}else{match s.format{PixelId::Yuv420p10Le=>PROFILE10,PixelId::Yuv444p8=>PROFILE444,PixelId::Yuv422p10Le=>PROFILE42210,PixelId::Gray12Le=>PROFILEGRAY12,PixelId::Gray10Le=>PROFILEGRAY10,PixelId::Gray8=>PROFILEGRAY8,PixelId::Yuv444p12Le=>PROFILE44412,PixelId::Yuv420p12Le=>PROFILE42012,_=>PROFILE}}).into())),..Default::default()},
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
pub fn fixture_decode(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>> {
    fixture(w,h,count,input,PixelId::Yuv420p8,DEC)
}
pub fn fixture_decode10(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>> {
    fixture(w,h,count,input,PixelId::Yuv420p10Le,DEC10)
}
pub fn fixture_decode444(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Yuv444p8,DEC444)}
pub fn fixture_decode42210(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Yuv422p10Le,DEC42210)}
pub fn fixture_decode42012(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Yuv420p12Le,DEC42012)}
pub fn fixture_decode44412(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Yuv444p12Le,DEC44412)}
pub fn fixture_decodegray8(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Gray8,DECGRAY8)}
pub fn fixture_decodegray10(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Gray10Le,DECGRAY10)}
pub fn fixture_decodegray12(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Gray12Le,DECGRAY12)}
pub fn fixture_decode_gop32(w:u32,h:u32,count:usize,input:&[u8],format:PixelId)->Result<Vec<u8>>{fixture_gop(w,h,count,input,format,gop32_id(format).ok_or_else(||unsupported("AV1 GOP32 profile"))?,GOP32)}
pub fn fixture_decode_gop16(w:u32,h:u32,count:usize,input:&[u8],format:PixelId)->Result<Vec<u8>>{fixture_gop(w,h,count,input,format,gop16_id(format).ok_or_else(||unsupported("AV1 GOP16 profile"))?,GOP16)}
fn fixture(w:u32,h:u32,count:usize,input:&[u8],format:PixelId,id:&str)->Result<Vec<u8>>{fixture_gop(w,h,count,input,format,id,GOP)}
fn fixture_gop(w:u32,h:u32,count:usize,mut input:&[u8],format:PixelId,id:&str,gop:usize)->Result<Vec<u8>> {
    use fm_core::codec::{Decoder as _, PushOutcome};
    use fm_core::provider::Instance;
    let s = VideoShape {
        width: w,
        height: h,
        format,
    };
    if !profile(s) || !(1..=frame_cap(gop)).contains(&count) {
        return Err(unsupported("AV1 fixture shape/count"));
    }
    let budget = MemoryBudget::new(16 * 1024 * 1024);
    let cat = crate::catalog(&budget)?;
    let c = fixture_config_gop(s, FrameRate::new(25, 1).ok(),gop)?;
    let selected = cat.select(&c)?;
    if selected.capability().id() != id {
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
        let (tu, next) = inspect_gop(s, au, prev,i,gop)?;let key=tu.key;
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
mod tests{
 use super::*;
 #[test]fn gop32_exact_provider_and_reset(){
  for format in GOP32_FORMATS{
   let shape=VideoShape{width:32,height:32,format};let b=MemoryBudget::new(16<<20);
   let c=fixture_config_gop(shape,FrameRate::new(25,1).ok(),GOP32).unwrap();
   assert_eq!(shape_for_gop(&c,GOP32),Some(shape));assert!(shape_for_gop(&c,GOP16).is_none());assert!(shape_for(&c).is_none());
   assert_eq!(crate::catalog(&b).unwrap().select(&c).unwrap().capability().id(),gop32_id(format).unwrap());
   let mut d=Session::new_gop(shape,b,GOP32);d.discard(Epoch(3)).unwrap();assert_eq!(d.gop,GOP32);assert_eq!(d.sent,0);
  }
 }
 #[test]fn gop16_exact_provider_and_reset(){
  for format in [PixelId::Yuv420p10Le,PixelId::Yuv420p12Le,PixelId::Yuv444p12Le,PixelId::Yuv420p8,PixelId::Yuv444p8,PixelId::Yuv422p10Le,PixelId::Gray8,PixelId::Gray10Le,PixelId::Gray12Le]{
   let shape=VideoShape{width:32,height:32,format};let b=MemoryBudget::new(16<<20);
   let c=fixture_config_gop(shape,FrameRate::new(25,1).ok(),GOP16).unwrap();
   assert_eq!(shape_for_gop(&c,GOP16),Some(shape));assert!(shape_for(&c).is_none());
   assert_eq!(crate::catalog(&b).unwrap().select(&c).unwrap().capability().id(),gop16_id(format).unwrap());
   let mut d=Session::new_gop(shape,b,GOP16);d.discard(Epoch(3)).unwrap();assert_eq!(d.gop,GOP16);assert_eq!(d.sent,0);
  }
 }

 fn shape()->VideoShape{VideoShape{width:32,height:32,format:PixelId::Yuv420p8}}
 fn clip()->Vec<Vec<u8>>{
  let s=shape();let n=s.bytes().unwrap();let raw=(0..9*n).map(|i|(16+(i+(i/n)*3)%200)as u8).collect::<Vec<_>>();
  let packed=crate::av1_hierarchical30::fixture_encode(s.width,s.height,9,&raw).unwrap();
  let mut tail=&packed[..];let mut out=vec![];while !tail.is_empty(){let n=u32::from_be_bytes(tail[..4].try_into().unwrap())as usize;out.push(tail[4..4+n].to_vec());tail=&tail[4+n..];}out
 }
 fn packet(b:&MemoryBudget,au:&[u8],i:i64,key:bool,ep:u64)->Packet{
  let t=Timestamp::new(i,clock());Packet::new(StreamId(0),Epoch(ep),SharedBytes::copy_from_slice(b,au).unwrap(),PacketHeader{pts:Some(t),dts:Some(t),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default()).unwrap()
 }
 #[test]fn reference_preflight_and_display_order(){
  let s=shape();let c=fixture_config(s,FrameRate::new(25,1).ok()).unwrap();assert_eq!(shape_for(&c),Some(s));let c=fixture_config(s,None).unwrap();assert!(shape_for(&c).is_none());
  let ps=clip();let mut st=None;let mut hidden=0;let mut existing=0;for (i,p)in ps.iter().enumerate(){let (t,s2)=inspect(s,p,st,i).unwrap();assert_eq!(t.key,i%GOP==0);hidden+=t.hidden;existing+=usize::from(t.existing);st=Some(s2);}
  assert!(hidden>0&&existing>0);let (_,first)=inspect(s,&ps[0],None,0).unwrap();
  assert!(inspect(s,&ps[1],None,0).is_err());assert!(inspect(s,&ps[1],Some(first),2).is_err());
  // The first inter TU contains a hidden frame. Mutate its own
  // frame-size override flag, not the sequence header: reject preflight.
  let mut changed=ps[1].clone();assert_eq!(&changed[..2],&[0x12,0]);
  assert_eq!(changed[2]>>3&15,6);let mut pos=3;loop{let v=changed[pos];pos+=1;if v&128==0{break}}
  let mut bits=Bits::new(&changed[pos..]);assert_eq!(bits.f(1).unwrap(),0);assert_eq!(bits.f(2).unwrap(),1);assert_eq!(bits.f(1).unwrap(),0);assert_eq!(bits.f(1).unwrap(),1);
  bits.f(1).unwrap();bits.f(1).unwrap();let sc=if first.sequence.screen==2{bits.f(1).unwrap()}else{first.sequence.screen};if sc!=0&&first.sequence.integer==2{bits.f(1).unwrap();}
  let n=bits.pos;assert_eq!(bits.f(1).unwrap(),0);changed[pos+n/8]|=1<<(7-n%8);
  assert_eq!(inspect(s,&changed,Some(first),1).unwrap_err().kind,ErrorKind::Unsupported);

  let mut extra=ps[0].clone();extra.extend([0x12,0]);assert!(inspect(s,&extra,None,0).is_err());
  let bad_show=[0x12,0,0x1a,1,0x88];assert!(inspect(s,&bad_show,Some(first),1).is_err());assert!(inspect(VideoShape{width:34,..s},&ps[0],None,0).is_err());
 }
 #[test]fn main10_temporal_decode_and_wrong_depth_preflight(){
  let shape10=VideoShape{format:PixelId::Yuv420p10Le,..shape()};
  let raw=(0..9*shape10.bytes().unwrap()/2).flat_map(|i| (64+(i%801)as u16).to_le_bytes()).collect::<Vec<_>>();
  let packed=crate::av1_hierarchical30::fixture_encode10(32,32,9,&raw).unwrap();
  assert!(fixture_decode(32,32,9,&packed).is_err());
  let got=fixture_decode10(32,32,9,&packed).unwrap();
  assert_eq!(got.len(),raw.len());
  assert!(got.chunks_exact(2).any(|p|p[1]>0));
  let n=u32::from_be_bytes(packed[..4].try_into().unwrap())as usize;
  assert!(inspect(shape(),&packed[4..4+n],None,0).is_err());
  let first8=clip().remove(0);assert!(inspect(shape10,&first8,None,0).is_err());
  let cfg10=fixture_config(shape10,FrameRate::new(25,1).ok()).unwrap();assert_eq!(shape_for(&cfg10),Some(shape10));
 }
 #[test]fn decode_transaction_backpressure_and_reset(){
  let ps=clip();let b=MemoryBudget::new(16*1024*1024);let mut d=Session::new(shape(),b.clone());
  let p=packet(&b,&ps[0],-2,true,0);assert!(matches!(d.submit(&p).unwrap(),SubmitStatus::Accepted));
  assert!(matches!(d.submit(&packet(&b,&ps[1],-1,false,0)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(f)=d.receive().unwrap()else{panic!()};assert_eq!(f.pts(),p.pts());
  assert!(d.submit(&packet(&b,&ps[1],0,false,0)).is_err());assert!(d.submit(&packet(&b,&ps[2],-1,false,0)).is_err());assert!(!d.failed);
  for(i,au)in ps.iter().enumerate().skip(1){let p=packet(&b,au,i as i64-2,i%8==0,0);assert!(matches!(d.submit(&p).unwrap(),SubmitStatus::Accepted));let PullOutcome::Item(f)=d.receive().unwrap()else{panic!()};assert_eq!(f.pts(),p.pts());assert_eq!(f.duration(),p.duration());}
  d.finish().unwrap();assert!(matches!(d.receive().unwrap(),PullOutcome::Eof));d.discard(Epoch(1)).unwrap();assert!(d.submit(&packet(&b,&ps[1],0,false,1)).is_err());assert!(matches!(d.submit(&packet(&b,&ps[8],0,true,1)).unwrap(),SubmitStatus::Accepted));let PullOutcome::Item(f)=d.receive().unwrap()else{panic!()};assert_eq!(f.epoch(),Epoch(1));
 }
}
