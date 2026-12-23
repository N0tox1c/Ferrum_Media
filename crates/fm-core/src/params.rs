//! Typed stream/codec facts. None means unknown, not zero or a guessed default.
//! Limits are Ferrum draft intake policy, not normative codec maxima or support claims.
use crate::{ErrorKind, MediaError, Result, TimeBase};
use crate::layout::{PixelId, SampleId, SamplePacking};
use crate::registry::MediaKind;
fn invalid(s:&'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,s) }
fn limit(s:&'static str)->MediaError { MediaError::new(ErrorKind::ResourceLimit,s) }

pub const MAX_DIMENSION:u32=32_768;
pub const MAX_PIXELS:u64=1<<28;
pub const MAX_TIGHT_VIDEO_BYTES:u64=1<<29;
pub const MAX_SAMPLE_RATE:u32=3_072_000;
pub const MAX_CHANNELS:u16=256;
pub const MAX_FRAME_RATE:u32=1_000_000;
pub const MAX_BITRATE:u64=1_000_000_000_000;
pub const MAX_PROFILE_NAME:usize=64;

/// A nominal rate, not the stream time base or a claim that the stream is CFR.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct FrameRate { period:TimeBase }
impl FrameRate {
    pub fn new(frames:u32,seconds:u32)->Result<Self>{
        let period=TimeBase::new(seconds,frames)?;
        if u64::from(frames)>u64::from(seconds)*u64::from(MAX_FRAME_RATE) {return Err(limit("nominal frame rate limit"));}
        Ok(Self{period})
    }
    pub fn numerator(self)->u32{self.period.den()}
    pub fn denominator(self)->u32{self.period.num()}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct CodedSize{ pub width:u32,pub height:u32 }
#[derive(Clone,Debug,Eq,PartialEq)]
pub enum ProfileId { Numeric(u16), Named(String) }
#[derive(Clone,Debug,Default,Eq,PartialEq)]
pub struct CodingHints {
    pub profile:Option<ProfileId>, pub level:Option<u16>, pub bitrate_bps:Option<u64>,
}
impl CodingHints {
    pub fn level_from_i64(n:i64)->Result<u16>{ u16::try_from(n).map_err(|_|invalid("level outside u16 range")) }
    fn validate(&self)->Result<()>{
        if let Some(ProfileId::Named(s))=&self.profile {
            if s.len()>MAX_PROFILE_NAME {return Err(limit("profile name too long"));}
            if !s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric) || !s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b,b'_'|b'.'|b'-')) {return Err(invalid("invalid profile identifier"));}
        }
        if let Some(b)=self.bitrate_bps { if b==0{return Err(invalid("zero known bitrate"));} if b>MAX_BITRATE{return Err(limit("bitrate limit"));} }
        Ok(())
    }
}
#[derive(Clone,Copy,Debug,Default,Eq,PartialEq)]
pub struct VideoParams {pub coded:Option<CodedSize>,pub nominal_fps:Option<FrameRate>,pub pixel_id:Option<PixelId>}
#[derive(Clone,Copy,Debug,Default,Eq,PartialEq)]
pub struct AudioParams {
    pub sample_rate_hz:Option<u32>,pub channels:Option<u16>,pub sample_id:Option<SampleId>,pub packing:Option<SamplePacking>,
}
/// Count alone does not specify speaker order. Packing is not sample width.
#[derive(Clone,Debug,Eq,PartialEq)]
pub enum MediaParams {Audio(AudioParams),Video(VideoParams),Subtitle,Data}
#[derive(Clone,Debug,Eq,PartialEq)]
pub struct CodecParams {pub media:MediaParams,pub coding:CodingHints}
impl CodecParams {
    pub fn kind(&self)->MediaKind {match &self.media {MediaParams::Audio(_)=>MediaKind::Audio,MediaParams::Video(_)=>MediaKind::Video,MediaParams::Subtitle=>MediaKind::Subtitle,MediaParams::Data=>MediaKind::Data}}
    pub fn unspecified(kind:MediaKind)->Self {
        let media=match kind {MediaKind::Audio=>MediaParams::Audio(AudioParams::default()),MediaKind::Video=>MediaParams::Video(VideoParams::default()),MediaKind::Subtitle=>MediaParams::Subtitle,MediaKind::Data=>MediaParams::Data};
        Self{media,coding:CodingHints::default()}
    }
    pub fn validate_for(&self,kind:MediaKind)->Result<()> {
        if kind!=self.kind() {return Err(invalid("codec parameters have a different media kind"));}
        self.coding.validate()?;
        match &self.media {
            MediaParams::Audio(a)=>{
                if a.sample_rate_hz==Some(0) || a.channels==Some(0) {return Err(invalid("zero known audio rate/channel count"));}
                if a.sample_rate_hz.is_some_and(|x| x>MAX_SAMPLE_RATE) || a.channels.is_some_and(|x|x>MAX_CHANNELS) {return Err(limit("audio parameters limit"));}
            },
            MediaParams::Video(v)=>if let Some(CodedSize{width:w,height:h})=v.coded {
                if w==0 || h==0 {return Err(invalid("zero coded dimension"));}
                if w>MAX_DIMENSION || h>MAX_DIMENSION || u64::from(w)*u64::from(h)>MAX_PIXELS {return Err(limit("coded image limits"));}
                if let Some(f)=v.pixel_id {
                    let w=usize::try_from(w).map_err(|_|limit("host width limit"))?;
                    let h=usize::try_from(h).map_err(|_|limit("host height limit"))?;
                    if (f.tight_bytes(w,h)? as u128)>u128::from(MAX_TIGHT_VIDEO_BYTES) {return Err(limit("tight image byte limit"));}
                }
            },
            MediaParams::Subtitle|MediaParams::Data=>(),
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn video(w:u32,h:u32,p:Option<PixelId>)->CodecParams { CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:p,..Default::default()}),coding:Default::default()} }
    fn audio(rate:Option<u32>,channels:Option<u16>)->CodecParams { CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:rate,channels,sample_id:Some(SampleId::S24Le),packing:Some(SamplePacking::Planar)}),coding:Default::default()} }
    #[test]fn unknown_is_not_zero_or_a_default() {
        for k in [MediaKind::Audio,MediaKind::Video,MediaKind::Subtitle,MediaKind::Data]{let x=CodecParams::unspecified(k);assert_eq!(x.kind(),k);assert!(x.validate_for(k).is_ok());}
        let x=audio(None,Some(2));assert!(x.validate_for(MediaKind::Audio).is_ok());assert_eq!(x.validate_for(MediaKind::Video).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(audio(Some(0),None).validate_for(MediaKind::Audio).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(audio(None,Some(0)).validate_for(MediaKind::Audio).unwrap_err().kind,ErrorKind::InvalidData);
        assert!(audio(Some(MAX_SAMPLE_RATE),Some(MAX_CHANNELS)).validate_for(MediaKind::Audio).is_ok());
        assert_eq!(audio(Some(MAX_SAMPLE_RATE+1),None).validate_for(MediaKind::Audio).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!(audio(None,Some(MAX_CHANNELS+1)).validate_for(MediaKind::Audio).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
    #[test]fn geometry_is_atomic_and_storage_aware(){
        assert!(video(3,5,Some(PixelId::P010Le)).validate_for(MediaKind::Video).is_ok());
        assert_eq!(video(0,5,None).validate_for(MediaKind::Video).unwrap_err().kind,ErrorKind::InvalidData);
        for (w,h) in [(MAX_DIMENSION+1,1),(u32::MAX,u32::MAX),(MAX_DIMENSION,MAX_DIMENSION)] {assert_eq!(video(w,h,None).validate_for(MediaKind::Video).unwrap_err().kind,ErrorKind::ResourceLimit);}
        assert_eq!(video(16_384,16_384,Some(PixelId::Rgba8)).validate_for(MediaKind::Video).is_ok(),(4u64*16_384*16_384)<=MAX_TIGHT_VIDEO_BYTES);
    }
    #[test]fn rational_fps_preserves_ntsc_not_rounded_or_inverted(){
        let f=FrameRate::new(60_000,2_002).unwrap();assert_eq!((f.numerator(),f.denominator()),(30_000,1_001));
        for (n,d) in [(0,1),(1,0)] {assert_eq!(FrameRate::new(n,d).unwrap_err().kind,ErrorKind::InvalidData);}
        assert_eq!(FrameRate::new(MAX_FRAME_RATE+1,1).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert!(FrameRate::new(u32::MAX,u32::MAX).is_ok());
    }
    #[test]fn profile_level_and_rate_validation(){
        let mut x=CodecParams::unspecified(MediaKind::Video);
        assert_eq!(CodingHints::level_from_i64(0),Ok(0));assert!(CodingHints::level_from_i64(-1).is_err());assert!(CodingHints::level_from_i64(65536).is_err());
        x.coding=CodingHints{profile:Some(ProfileId::Numeric(0)),level:Some(0),bitrate_bps:Some(MAX_BITRATE)};assert!(x.validate_for(MediaKind::Video).is_ok());
        for bad in ["", "../main", "high 10", "x\0"] {x.coding.profile=Some(ProfileId::Named(bad.into()));assert_eq!(x.validate_for(MediaKind::Video).unwrap_err().kind,ErrorKind::InvalidData);}
        x.coding.profile=Some(ProfileId::Named("x".repeat(MAX_PROFILE_NAME+1)));assert_eq!(x.validate_for(MediaKind::Video).unwrap_err().kind,ErrorKind::ResourceLimit);
        x.coding.profile=Some(ProfileId::Named("high-10".into()));x.coding.bitrate_bps=Some(0);assert_eq!(x.validate_for(MediaKind::Video).unwrap_err().kind,ErrorKind::InvalidData);
        x.coding.bitrate_bps=Some(MAX_BITRATE+1);assert_eq!(x.validate_for(MediaKind::Video).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
}
