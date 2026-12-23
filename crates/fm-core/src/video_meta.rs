//! Presentation intent for host video. Units and unknown fields are explicit. No transforms, tone mapping, or wire/container mapping.
use crate::{ErrorKind,MediaError,Result};
use crate::layout::{Components,Grid,PixelId};
fn invalid(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
/// Ratio of sample width to sample height, not coded frame dimensions or a time base.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct SampleAspectRatio { width:u32,height:u32 }
impl SampleAspectRatio {
    pub fn new(width:u32,height:u32)->Result<Self>{
        if width==0||height==0{return Err(invalid("sample aspect ratio must be positive"))}
        let(mut a,mut b)=(width,height);while b!=0{(a,b)=(b,a%b);}
        Ok(Self{width:width/a,height:height/a})
    }
    pub const fn terms(self)->(u32,u32){(self.width,self.height)}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum FieldOrder { TopFirst, BottomFirst }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Scan { Progressive, Interlaced(Option<FieldOrder>) }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum QuarterTurn { R0, R90, R180, R270 }
impl QuarterTurn {
    pub fn clockwise(degrees:i32)->Result<Self>{match degrees.rem_euclid(360){0=>Ok(Self::R0),90=>Ok(Self::R90),180=>Ok(Self::R180),270=>Ok(Self::R270),_=>Err(MediaError::new(ErrorKind::Unsupported,"orientation is not a quarter turn"))}}
}
/// From coded to displayed image: mirror about the coded image's vertical axis first, then rotate clockwise.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Orientation { pub mirror_left_right:bool, pub clockwise:QuarterTurn }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum ChromaSiting { Left, Center, TopLeft, Top, BottomLeft, Bottom }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum AlphaMode { Opaque, Straight, Premultiplied }
/// Normalized CIE x and y in units of 1/50000, in the nonnegative XYZ simplex.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Chromaticity { x:u16,y:u16 }
impl Chromaticity {
    pub const SCALE:u32=50_000;
    pub fn new(x:u32,y:u32)->Result<Self>{
        if u64::from(x)+u64::from(y)>u64::from(Self::SCALE){return Err(invalid("chromaticity outside normalized xy simplex"))}
        Ok(Self{x:x as u16,y:y as u16})
    }
    pub const fn units(self)->(u16,u16){(self.x,self.y)}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct MasteringPrimaries { rgb:[Chromaticity;3],white:Chromaticity }
impl MasteringPrimaries {
    pub fn new(red:Chromaticity,green:Chromaticity,blue:Chromaticity,white:Chromaticity)->Result<Self>{
        let dx=|p:Chromaticity|i64::from(p.x)-i64::from(red.x);let dy=|p:Chromaticity|i64::from(p.y)-i64::from(red.y);
        if dx(green)*dy(blue)==dy(green)*dx(blue){return Err(invalid("mastering RGB primaries form a degenerate triangle"))}
        Ok(Self{rgb:[red,green,blue],white})
    }
    pub const fn rgb(self)->[Chromaticity;3]{self.rgb}
    pub const fn white(self)->Chromaticity{self.white}
}
/// Internal unsigned 32-bit units of 1/10000 cd/m² for BOTH limits.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct MasteringLuminance { min:u32,max:u32 }
impl MasteringLuminance {
    pub const SCALE:u32=10_000;
    pub fn new(min:u64,max:u64)->Result<Self>{
        if min>max || max>u64::from(u32::MAX){return Err(invalid("invalid mastering luminance range"))}
        Ok(Self{min:min as u32,max:max as u32})
    }
    pub const fn units(self)->(u32,u32){(self.min,self.max)}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct MasteringDisplay { primaries:Option<MasteringPrimaries>,luminance:Option<MasteringLuminance> }
impl MasteringDisplay {
    pub fn new(primaries:Option<MasteringPrimaries>,luminance:Option<MasteringLuminance>)->Result<Self>{
        if primaries.is_none()&&luminance.is_none(){return Err(invalid("empty mastering metadata; omit the record"))}
        Ok(Self{primaries,luminance})
    }
    pub const fn primaries(self)->Option<MasteringPrimaries>{self.primaries}
    pub const fn luminance(self)->Option<MasteringLuminance>{self.luminance}
}
/// Whole cd/m²; missing is None rather than a zero sentinel.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct ContentLight { max_cll:Option<u16>,max_fall:Option<u16> }
impl ContentLight {
    pub fn new(max_cll:Option<u32>,max_fall:Option<u32>)->Result<Self>{
        if max_cll.is_none()&&max_fall.is_none(){return Err(invalid("empty content light record"))}
        if let (Some(peak),Some(avg))=(max_cll,max_fall){if avg>peak{return Err(invalid("MaxFALL exceeds MaxCLL"))}}
        let cv=|v:u32|u16::try_from(v).map_err(|_|invalid("content light outside 16-bit range"));
        Ok(Self{max_cll:max_cll.map(cv).transpose()?,max_fall:max_fall.map(cv).transpose()?})
    }
    pub const fn cd_m2(self)->(Option<u16>,Option<u16>){(self.max_cll,self.max_fall)}
}
#[derive(Clone,Copy,Debug,Default,Eq,PartialEq)]
pub struct VideoPresentation {
    pub sample_aspect:Option<SampleAspectRatio>,pub scan:Option<Scan>,pub orientation:Option<Orientation>,
    pub chroma_siting:Option<ChromaSiting>,pub alpha:Option<AlphaMode>,
    pub mastering:Option<MasteringDisplay>,pub content_light:Option<ContentLight>,
}
impl VideoPresentation {
    pub fn validate_for(&self,format:PixelId)->Result<()> {
        let planes=format.planes();
        if self.chroma_siting.is_some() && !planes.iter().any(|p|p.grid()!=Grid::Full && matches!(p.components(),Components::Cb|Components::Cr|Components::CbCr|Components::CrCb)){
            return Err(invalid("chroma siting requires subsampled chroma planes"))
        }
        if matches!(self.alpha,Some(AlphaMode::Straight|AlphaMode::Premultiplied)) && !planes.iter().any(|p|matches!(p.components(),Components::Rgba|Components::Bgra|Components::Alpha)){
            return Err(invalid("alpha association requires an alpha lane"))
        } Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn xy(x:u32,y:u32)->Chromaticity{Chromaticity::new(x,y).unwrap()}
    #[test] fn aspect_scan_and_orientation_preserve_unknown(){
        assert_eq!(SampleAspectRatio::new(32,18).unwrap().terms(),(16,9));assert_eq!(SampleAspectRatio::new(u32::MAX,u32::MAX).unwrap().terms(),(1,1));assert!(SampleAspectRatio::new(0,1).is_err());assert!(SampleAspectRatio::new(1,0).is_err());
        assert_eq!(QuarterTurn::clockwise(-90).unwrap(),QuarterTurn::R270);assert_eq!(QuarterTurn::clockwise(450).unwrap(),QuarterTurn::R90);assert_eq!(QuarterTurn::clockwise(45).unwrap_err().kind,ErrorKind::Unsupported);
        let unknown=VideoPresentation::default();assert_eq!(unknown.sample_aspect,None);assert_eq!(unknown.scan,None);assert_eq!(unknown.orientation,None);
        let identity=Orientation{mirror_left_right:false,clockwise:QuarterTurn::R0};let specified=VideoPresentation{scan:Some(Scan::Interlaced(None)),orientation:Some(identity),..unknown};assert_ne!(specified,unknown);assert_ne!(specified.scan,Some(Scan::Progressive));
    }
    #[test] fn chromaticity_triangle_and_luminance_limits(){
        assert_eq!(xy(50_000,0).units(),(50_000,0));assert!(Chromaticity::new(40_000,10_001).is_err());assert!(Chromaticity::new(u32::MAX,u32::MAX).is_err());
        let w=xy(15635,16450);let (r,g,b)=(xy(34000,16000),xy(13250,34500),xy(7500,3000));let prim=MasteringPrimaries::new(r,g,b,w).unwrap();assert_eq!(prim.rgb(),[r,g,b]);assert_eq!(prim.white(),w);
        assert!(MasteringPrimaries::new(xy(10,10),xy(20,20),xy(30,30),w).is_err());assert!(MasteringLuminance::new(11,10).is_err());assert!(MasteringLuminance::new(0,u64::from(u32::MAX)+1).is_err());
        let lum=MasteringLuminance::new(0,10_000_000).unwrap();assert_eq!(lum.units(),(0,10_000_000));assert_eq!(MasteringDisplay::new(None,Some(lum)).unwrap().primaries(),None);assert_eq!(MasteringDisplay::new(Some(prim),None).unwrap().luminance(),None);assert!(MasteringDisplay::new(None,None).is_err());
    }
    #[test] fn light_fields_do_not_treat_measured_zero_as_absent(){
        assert_eq!(ContentLight::new(None,Some(0)).unwrap().cd_m2(),(None,Some(0)));assert_eq!(ContentLight::new(Some(0),None).unwrap().cd_m2(),(Some(0),None));assert_eq!(ContentLight::new(Some(65535),Some(65535)).unwrap().cd_m2(),(Some(65535),Some(65535)));
        assert!(ContentLight::new(None,None).is_err());assert!(ContentLight::new(Some(65536),None).is_err());assert!(ContentLight::new(Some(100),Some(101)).is_err());
    }
    #[test] fn alpha_and_chroma_are_validated_against_actual_storage(){
        let p=VideoPresentation{alpha:Some(AlphaMode::Premultiplied),..Default::default()};assert!(p.validate_for(PixelId::Rgba8).is_ok());assert!(p.validate_for(PixelId::Bgra8).is_ok());assert!(p.validate_for(PixelId::Rgb24).is_err());assert!(p.validate_for(PixelId::Yuv420p8).is_err());
        let q=VideoPresentation{alpha:Some(AlphaMode::Opaque),chroma_siting:Some(ChromaSiting::Left),..Default::default()};assert!(q.validate_for(PixelId::Nv21).is_ok());assert!(q.validate_for(PixelId::P010Le).is_ok());assert!(q.validate_for(PixelId::Yuv444p8).is_err());assert!(q.validate_for(PixelId::Gray8).is_err());
        for f in PixelId::ALL {assert!(VideoPresentation::default().validate_for(f).is_ok());}
    }
}
