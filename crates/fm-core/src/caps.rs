//! Static codec intake constraints, not proof of implementation or availability.
//! Each alternative describes a conjunction. Alternatives are never combined.
use crate::{ErrorKind, MediaError, Result};
use crate::layout::{PixelId, SampleId, SamplePacking};
use crate::params::{CodecParams, FrameRate, MediaParams, MAX_CHANNELS, MAX_DIMENSION, MAX_SAMPLE_RATE};
use crate::registry::MediaKind;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Assessment { Contradicted, Incomplete, WithinDeclaration }
impl Assessment {
    fn and(self, other: Self) -> Self {
        use Assessment::*;
        match (self,other) { (Contradicted,_)|(_,Contradicted)=>Contradicted,
            (Incomplete,_)|(_,Incomplete)=>Incomplete, _=>WithinDeclaration }
    }
}
const MAX_ALTERNATIVES:usize=32;
const MAX_VALUES:usize=64;
fn bad(msg:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,msg)}
fn limit(msg:&'static str)->MediaError {MediaError::new(ErrorKind::ResourceLimit,msg)}

#[derive(Clone, Copy, Debug)]
pub enum Numbers { Range{first:u32,last:u32}, OneOf(&'static [u32]) }
impl Numbers {
    fn validate(self,max:u32)->Result<()> {
        match self {
            Self::Range{first,last} if first>0 && first<=last && last<=max=>Ok(()),
            Self::Range{..}=>Err(bad("invalid capability range")),
            Self::OneOf(s)=>{check_set(Some(s))?; if s.iter().all(|n|*n>0 && *n<=max){Ok(())}else{Err(bad("capability value outside intake limits"))}}
        }
    }
    fn contains(self,v:u32)->bool {match self{Self::Range{first,last}=>(first..=last).contains(&v),Self::OneOf(s)=>s.contains(&v)}}
}
fn check_set<T:Eq>(values:Option<&[T]>)->Result<()> {
    if let Some(s)=values {
        if s.len()>MAX_VALUES{return Err(limit("too many listed capability values"));}
        if s.is_empty() || s.iter().enumerate().any(|(i,v)|s[..i].contains(v)){return Err(bad("empty or duplicate capability values"));}
    } Ok(())
}
fn check<R,V>(rule:Option<R>,fact:Option<V>,accept:impl FnOnce(R,V)->bool)->Assessment {
    use Assessment::*;
    match (rule,fact){(None,_)=>WithinDeclaration,(Some(_),None)=>Incomplete,
        (Some(r),Some(v))=>if accept(r,v){WithinDeclaration}else{Contradicted}}
}
fn fps_leq(a:FrameRate,b:FrameRate)->bool {
    u64::from(a.numerator())*u64::from(b.denominator()) <= u64::from(b.numerator())*u64::from(a.denominator())
}
#[derive(Clone,Copy,Debug,Default)]
pub struct VideoRule {
    pub pixels:Option<&'static [PixelId]>,pub widths:Option<Numbers>,pub heights:Option<Numbers>,
    pub max_fps:Option<FrameRate>,
}
#[derive(Clone,Copy,Debug,Default)]
pub struct AudioRule {
    pub samples:Option<&'static [SampleId]>,pub packing:Option<&'static [SamplePacking]>,
    pub channels:Option<Numbers>,pub rates_hz:Option<Numbers>,
}
#[derive(Clone,Copy,Debug)]
pub enum Alternative {Video(VideoRule),Audio(AudioRule)}
impl Alternative {
    fn kind(self)->MediaKind {match self{Self::Video(_)=>MediaKind::Video,Self::Audio(_)=>MediaKind::Audio}}
    fn validate(self)->Result<()> {
        match self {
            Self::Video(r)=>{check_set(r.pixels)?;for n in [r.widths,r.heights].into_iter().flatten(){n.validate(MAX_DIMENSION)?;}}
            Self::Audio(r)=>{check_set(r.samples)?;check_set(r.packing)?;if let Some(n)=r.channels{n.validate(u32::from(MAX_CHANNELS))?;}if let Some(n)=r.rates_hz{n.validate(MAX_SAMPLE_RATE)?;}}
        }Ok(())
    }
    fn assess(self,facts:&MediaParams)->Assessment {match(self,facts){
        (Self::Video(r),MediaParams::Video(v))=>check(r.pixels,v.pixel_id,|s,v|s.contains(&v))
            .and(check(r.widths,v.coded.map(|s|s.width),Numbers::contains))
            .and(check(r.heights,v.coded.map(|s|s.height),Numbers::contains))
            .and(check(r.max_fps,v.nominal_fps,|max,rate|fps_leq(rate,max))),
        (Self::Audio(r),MediaParams::Audio(a))=>check(r.samples,a.sample_id,|s,v|s.contains(&v))
            .and(check(r.packing,a.packing,|s,v|s.contains(&v)))
            .and(check(r.channels,a.channels.map(u32::from),Numbers::contains))
            .and(check(r.rates_hz,a.sample_rate_hz,Numbers::contains)),
        _=>Assessment::Contradicted,
    }}
}
#[derive(Debug)]
pub struct CodecProfile {kind:MediaKind,alternatives:Vec<Alternative>}
impl CodecProfile {
    pub fn new(kind:MediaKind,rules:&[Alternative])->Result<Self>{
        if rules.is_empty(){return Err(bad("empty capability profile"));}
        if rules.len()>MAX_ALTERNATIVES{return Err(limit("too many capability alternatives"));}
        for r in rules{if r.kind()!=kind{return Err(bad("mixed capability media kinds"));}r.validate()?;}
        let mut alternatives=Vec::new();alternatives.try_reserve_exact(rules.len()).map_err(|_|limit("profile allocation"))?;
        alternatives.extend_from_slice(rules);Ok(Self{kind,alternatives})
    }
    pub fn kind(&self)->MediaKind{self.kind}
    pub fn alternatives(&self)->&[Alternative]{&self.alternatives}
    pub fn assess(&self,kind:MediaKind,params:Option<&CodecParams>)->Result<Assessment>{
        use Assessment::*;
        if let Some(p)=params{p.validate_for(kind)?;}
        if kind!=self.kind{return Ok(Contradicted);}
        let unknown=CodecParams::unspecified(kind);
        let facts=&params.unwrap_or(&unknown).media;
        let mut result=Contradicted;
        for r in &self.alternatives {match r.assess(facts){WithinDeclaration=>return Ok(WithinDeclaration),Incomplete=>result=Incomplete,Contradicted=>()}}
        Ok(result)
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use crate::params::{AudioParams,VideoParams,CodedSize};
    use Assessment::*;
    fn audio(rate:Option<u32>,channels:Option<u16>)->CodecParams {CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:rate,channels,..Default::default()}),coding:Default::default()}}
    fn ar(rate:u32,ch:u32)->Alternative{Alternative::Audio(AudioRule{rates_hz:Some(Numbers::Range{first:rate,last:rate}),channels:Some(Numbers::Range{first:ch,last:ch}),..Default::default()})}
    #[test]fn alternatives_not_cross_product(){
        let p=CodecProfile::new(MediaKind::Audio,&[ar(44100,1),ar(48000,2)]).unwrap();
        for (rate,ch,v) in [(Some(44100),Some(2),Contradicted),(Some(44100),Some(1),WithinDeclaration),(None,Some(2),Incomplete),(None,Some(3),Contradicted)]{
            assert_eq!(p.assess(MediaKind::Audio,Some(&audio(rate,ch))).unwrap(),v);
        }
        assert_eq!(p.assess(MediaKind::Audio,None).unwrap(),Incomplete);
        assert!(p.assess(MediaKind::Audio,Some(&audio(Some(0),None))).is_err());
    }
    #[test]fn video_exact_rate_and_known_mismatch_beats_missing(){
        let max=FrameRate::new(30_000,1001).unwrap();
        let p=CodecProfile::new(MediaKind::Video,&[Alternative::Video(VideoRule{pixels:Some(&[PixelId::Nv12]),widths:Some(Numbers::Range{first:1,last:1920}),max_fps:Some(max),..Default::default()})]).unwrap();
        let video=|fps,pixel|CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:1920,height:1080}),nominal_fps:Some(fps),pixel_id:pixel}),coding:Default::default()};
        assert_eq!(p.assess(MediaKind::Video,Some(&video(max,Some(PixelId::Nv12)))).unwrap(),WithinDeclaration);
        assert_eq!(p.assess(MediaKind::Video,Some(&video(FrameRate::new(30,1).unwrap(),None))).unwrap(),Contradicted);
        assert_eq!(p.assess(MediaKind::Video,Some(&video(max,None))).unwrap(),Incomplete);
        assert_eq!(p.assess(MediaKind::Audio,None).unwrap(),Contradicted);
    }
    #[test]fn scope_and_declared_sets_validated(){
        assert!(CodecProfile::new(MediaKind::Audio,&[]).is_err());
        assert!(CodecProfile::new(MediaKind::Video,&[ar(1,1)]).is_err());
        for v in [Numbers::OneOf(&[]),Numbers::OneOf(&[2,2]),Numbers::Range{first:3,last:2},Numbers::Range{first:1,last:257}]{
            assert!(CodecProfile::new(MediaKind::Audio,&[Alternative::Audio(AudioRule{channels:Some(v),..Default::default()})]).is_err());
        }
        assert!(CodecProfile::new(MediaKind::Audio,&[ar(1,1);33]).is_err());
    }
    #[test]fn sample_and_packing_are_separate_constraints(){
        let rule=Alternative::Audio(AudioRule{rates_hz:Some(Numbers::OneOf(&[44100,48000])),samples:Some(&[SampleId::S24Le]),packing:Some(&[SamplePacking::Planar]),..Default::default()});
        let p=CodecProfile::new(MediaKind::Audio,&[rule]).unwrap();
        for (packing,expected) in [(None,Incomplete),(Some(SamplePacking::Interleaved),Contradicted),(Some(SamplePacking::Planar),WithinDeclaration)]{
            let mut s=audio(Some(48000),None); if let MediaParams::Audio(ref mut a)=s.media{a.sample_id=Some(SampleId::S24Le);a.packing=packing;}
            assert_eq!(p.assess(MediaKind::Audio,Some(&s)).unwrap(),expected);
        }
    }
}
