//! Bounded CPU image carrier and shared native image codec wrapper.
use fm_core::{ErrorKind,MediaError,Result};
use fm_core::layout::PixelId;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct VideoShape { pub width:u32,pub height:u32,pub format:PixelId }
impl VideoShape {
    pub fn bytes(self)->Result<usize>{
        if self.width==0||self.height==0||self.width>4096||self.height>4096 {
            return Err(MediaError::new(ErrorKind::ResourceLimit,"video draft dimensions outside 1..4096"));
        }
        let bytes=self.format.tight_bytes(self.width as usize,self.height as usize)?;
        if bytes>crate::MAX_VIDEO_BYTES {return Err(MediaError::new(ErrorKind::ResourceLimit,"video payload limit"));}
        Ok(bytes)
    }
}

use fm_core::{Epoch,Frame,MemoryBudget,Packet,SharedBytes,StreamId,TimeBase,Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::frame::{ColorInfo,ColorRange,FrameAnnotations,Matrix,PlaneLayout,Primaries,Rect,Transfer,VideoDesc,VideoFrame};
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,EncodeFactory,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
fn invalid(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn resource(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
pub fn color_for(codec:&str)->ColorInfo {
    if codec=="utvideo" {return ColorInfo{matrix:Matrix::Bt601,range:ColorRange::Unspecified,primaries:Primaries::Unspecified,transfer:Transfer::Unspecified};}
    if codec=="av1" {return crate::av1_encode::color();}
    if matches!(codec,"h261"|"prores"|"dirac"|"vvc"|"hevc"|"mpeg1video"|"mpeg2video"|"mpeg4"|"h263") {return ColorInfo{matrix:Matrix::Unspecified,range:ColorRange::Limited,primaries:Primaries::Unspecified,transfer:Transfer::Unspecified};}
    if matches!(codec,"vp9"|"vp8") {return ColorInfo{matrix:Matrix::Bt601,range:ColorRange::Limited,primaries:Primaries::Unspecified,transfer:Transfer::Unspecified};}
    if matches!(codec,"mjpeg"|"roq") {ColorInfo{matrix:Matrix::Unspecified,range:ColorRange::Full,primaries:Primaries::Unspecified,transfer:Transfer::Unspecified}}
    else if codec=="qoi" {ColorInfo{matrix:Matrix::Rgb,range:ColorRange::Full,primaries:Primaries::Bt709,transfer:Transfer::Srgb}}
    else{ColorInfo{matrix:Matrix::Unspecified,range:ColorRange::Unspecified,primaries:Primaries::Unspecified,transfer:Transfer::Unspecified}}
}
fn image_color(codec:&str,format:PixelId)->ColorInfo {
    if codec=="fraps"&&format==PixelId::Yuv420p8{return ColorInfo{matrix:Matrix::Bt709,range:ColorRange::Full,primaries:Primaries::Unspecified,transfer:Transfer::Unspecified};}
    if codec=="utvideo"&&matches!(format,PixelId::Rgb24|PixelId::Rgba8){return ColorInfo{matrix:Matrix::Rgb,range:ColorRange::Full,primaries:Primaries::Unspecified,transfer:Transfer::Unspecified};}
    let c=color_for(codec);
    if codec=="webp"&&format==PixelId::Yuv420p8{return ColorInfo{matrix:Matrix::Bt601,range:ColorRange::Limited,primaries:Primaries::Unspecified,transfer:Transfer::Unspecified};}
    if codec=="mjpeg" && format!=PixelId::Gray8{ColorInfo{matrix:Matrix::Bt601,..c}}else{c}
}
pub fn canonical_frame(shape:VideoShape,codec:&str,stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,duration:Option<Timestamp>,payload:SharedBytes)->Result<Frame>{
    let bytes=shape.bytes()?;
    if payload.len()!=bytes{return Err(invalid("noncanonical video payload extent"));}
    let (w,h)=(shape.width as usize,shape.height as usize);
    let mut planes=Vec::new();planes.try_reserve_exact(shape.format.planes().len()).map_err(|_|resource("video plane allocation"))?;
    let mut offset=0;
    for i in 0..shape.format.planes().len(){
        let s=shape.format.plane_shape(i,w,h)?;
        planes.push(PlaneLayout{offset,stride:isize::try_from(s.row_bytes).map_err(|_|resource("row stride limit"))?,row_bytes:s.row_bytes,rows:s.rows});
        offset+=s.tight_bytes;
    }
    let desc=VideoDesc{width:w,height:h,visible:Rect{x:0,y:0,width:w,height:h},format:shape.format,color:image_color(codec,shape.format)};
    Ok(Frame::Video(VideoFrame::with_annotations(stream,epoch,pts,desc,planes,payload,FrameAnnotations::new(duration,Default::default())?)?))
}
pub fn copy_tight(frame:&VideoFrame,shape:VideoShape)->Result<Vec<u8>> {
    let n=shape.bytes()?;
    let d=frame.desc();
    let (w,h)=(shape.width as usize,shape.height as usize);
    if d.width!=w||d.height!=h||d.format!=shape.format||d.visible!= (Rect{x:0,y:0,width:w,height:h}) {
        return Err(invalid("video frame geometry differs from selected full coded shape"));
    }
    let mut bytes=Vec::new();bytes.try_reserve_exact(n).map_err(|_|resource("video scratch allocation"))?;
    for (plane,p) in frame.planes().iter().enumerate(){for row in 0..p.rows{bytes.extend_from_slice(frame.row(plane,row)?);}}
    if bytes.len()!=n{return Err(invalid("unexpected tight video extent"));}
    Ok(bytes)
}
#[derive(Clone,Copy)]
struct ImageCodec {name:&'static str,indexed_bmp:bool}
impl ImageCodec{
    fn shape(self,cfg:&OpenConfig,direction:Direction)->Option<VideoShape>{
        let s=cfg.stream();
        if s.kind()!=MediaKind::Video||s.codec_name()!=self.name||cfg.direction()!=direction||cfg.threads()!=1
            ||cfg.options().is_some()||(if self.name=="mszh"{crate::mszh51::mode(s.extradata()?.as_slice()).is_none()}else{s.extradata().is_some()&&!matches!(self.name,"flic"|"m101")})||s.codec_tag().is_some()
            ||!s.metadata().is_empty()||!s.side_data().is_empty(){return None;}
        let p=s.params()?;
        if self.indexed_bmp {
            if self.name!="bmp" || direction!=Direction::Encode || p.coding.level.is_some() ||
                p.coding.bitrate_bps.is_some() || !matches!(&p.coding.profile,Some(ProfileId::Named(name)) if name=="adaptive-lossless") {return None;}
        } else if self.name=="hap" && direction==Direction::Encode {
            if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,None|Some(ProfileId::Named(_))){return None;}
        } else if self.name=="msvideo1" {if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(name)) if name=="rgb555-intra"){return None;}} else if p.coding!=Default::default(){return None;}
        let MediaParams::Video(v)=&p.media else{return None;};
        let sz=v.coded?;let format=v.pixel_id?;
        let valid=match self.name{
            "pgm"=>matches!(format,PixelId::Gray8|PixelId::Gray16Le|PixelId::Gray16Be),
            "pam"=>crate::pam13::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "pbm"=>crate::pbm15::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "wbmp"=>crate::wbmp20::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "alias_pix"=>crate::alias_pix22::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "vbn"=>crate::vbn22::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "dpx"=>crate::dpx23::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "fits"=>crate::fits24::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "avui"=>crate::avui24::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "dirac"=>if direction==Direction::Decode{crate::vc2_hq65::supported(VideoShape{width:sz.width,height:sz.height,format})}else{s.time_base()==TimeBase::new(1,25).ok()&&(v.nominal_fps.is_none()||v.nominal_fps==fm_core::params::FrameRate::new(25,1).ok())&&crate::vc2_hq_encode66::supported(VideoShape{width:sz.width,height:sz.height,format})},
            "vble"=>crate::vble64::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "hap"=>if direction==Direction::Decode{crate::hap68::supported(VideoShape{width:sz.width,height:sz.height,format})}else{let shape=VideoShape{width:sz.width,height:sz.height,format};match &p.coding.profile{None=>crate::hap68::supported_encode(shape),Some(ProfileId::Named(name))=>crate::hap68::HapProfile::parse(name).is_some_and(|p|p.supports(shape)),_=>false}},
            "roq"=>if direction==Direction::Decode{crate::roqvideo80::supported(VideoShape{width:sz.width,height:sz.height,format})}else{crate::roqvideo80::supported_encode(VideoShape{width:sz.width,height:sz.height,format})},
            "qdraw"=>direction==Direction::Decode&&crate::qdraw79::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "vcr1"=>direction==Direction::Decode&&crate::vcr178::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "m101"=>direction==Direction::Decode&&crate::m10177::layout(VideoShape{width:sz.width,height:sz.height,format},s.extradata()?.as_slice()).is_some(),
            "cdxl"=>direction==Direction::Decode&&crate::cdxl76::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "flic"=>direction==Direction::Decode&&{let shape=VideoShape{width:sz.width,height:sz.height,format};crate::flic75::supported(shape)&&s.extradata().is_none_or(|b|crate::flic75::valid_header(shape,b.as_slice()))},
            "aasc"=>direction==Direction::Decode&&crate::aasc74::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "sgirle"=>direction==Direction::Decode&&crate::sgirle73::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "8bps"=>direction==Direction::Decode&&crate::qt8bps72::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "cscd"=>direction==Direction::Decode&&crate::cscd60::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "fraps"|"cyuv"=>direction==Direction::Decode&&crate::legacy_video56::supported(self.name,VideoShape{width:sz.width,height:sz.height,format}),
            "y41p"=>crate::y411_54::supported(self.name,VideoShape{width:sz.width,height:sz.height,format}),
            "cljr"=>if direction==Direction::Decode{crate::y411_54::supported(self.name,VideoShape{width:sz.width,height:sz.height,format})}else{crate::cljr_encode55::supported(VideoShape{width:sz.width,height:sz.height,format})},
            "avrp"=>crate::packed_more53::supported(self.name,VideoShape{width:sz.width,height:sz.height,format}),
            "012v"=>direction==Direction::Decode&&crate::packed_more53::supported(self.name,VideoShape{width:sz.width,height:sz.height,format}),
            "r210"|"r10k"=>crate::packed_rgb52::supported(self.name,VideoShape{width:sz.width,height:sz.height,format}),
            "mszh"=>direction==Direction::Decode&&v.nominal_fps.is_none()&&crate::mszh51::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "v210x"=>direction==Direction::Decode&&crate::v210x23::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "xbm"=>crate::xbm15::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "xpm"=>direction==Direction::Decode&&crate::xpm21::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "sunrast"=>crate::sunrast15::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "xwd"=>crate::xwd16::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "pgmyuv"=>crate::pgmyuv16::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "mjpeg"=>matches!(format,PixelId::Gray8|PixelId::Yuv444p8|PixelId::Yuv422p8|PixelId::Yuv420p8),
            "ppm"=>matches!(format,PixelId::Rgb24|PixelId::Rgb48Le|PixelId::Rgb48Be),
            "bmp"=>if self.indexed_bmp{format==PixelId::Bgr24}else{matches!(format,PixelId::Bgr24|PixelId::Gray8)},
            "qoi"|"qtrle"=>matches!(format,PixelId::Rgb24|PixelId::Rgba8),
            "v210"|"yuv4"|"bitpacked"=>crate::packed_video::supports(self.name,VideoShape{width:sz.width,height:sz.height,format}),
            "webp"=>crate::webp09::supported(VideoShape{width:sz.width,height:sz.height,format})||(direction==Direction::Decode&&crate::webp_lossy13::supported(VideoShape{width:sz.width,height:sz.height,format})),
            "ffv1"=>crate::ffv1_11::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "mpeg1video"|"mpeg2video"=>s.time_base()==TimeBase::new(1,25).ok()&&(v.nominal_fps.is_none()||v.nominal_fps==fm_core::params::FrameRate::new(25,1).ok())&&(if direction==Direction::Decode{crate::mpeg_intra_decode13::supported(VideoShape{width:sz.width,height:sz.height,format})}else{crate::mpeg1_encode12::supported(VideoShape{width:sz.width,height:sz.height,format})}),
            "mpeg4"|"h263"=>s.time_base()==TimeBase::new(1,25).ok()&&(v.nominal_fps.is_none()||v.nominal_fps==fm_core::params::FrameRate::new(25,1).ok())&&crate::mpeg4_h263_codec26::supported(self.name,VideoShape{width:sz.width,height:sz.height,format}),
            "h261"=>v.nominal_fps.is_none()&&crate::h26132::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "zmbv"=>v.nominal_fps.is_none()&&crate::zmbv46::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "rpza"=>v.nominal_fps.is_none()&&crate::rpza41::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "msvideo1"=>v.nominal_fps.is_none()&&crate::msvideo1_39::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "cinepak"=>v.nominal_fps.is_none()&&crate::cinepak38::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "jpeg2000"=>v.nominal_fps.is_none()&&crate::jpeg2000_32::supported(VideoShape{width:sz.width,height:sz.height,format}),
            "vvc"=>v.nominal_fps.is_none()&&(if direction==Direction::Decode{crate::vvc_decode30::supported(VideoShape{width:sz.width,height:sz.height,format})}else{crate::vvc_encode29::supported(VideoShape{width:sz.width,height:sz.height,format})}),
            "hevc"=>direction==Direction::Encode&&v.nominal_fps.is_none()&&(crate::hevc_encode27::supported(VideoShape{width:sz.width,height:sz.height,format})||crate::hevc_main10_encode29::supported(VideoShape{width:sz.width,height:sz.height,format})),
            "vp8"=>v.nominal_fps.is_none()&&(if direction==Direction::Decode{crate::vp8_decode11::supported(VideoShape{width:sz.width,height:sz.height,format})}else{crate::vp8_encode26::supported(VideoShape{width:sz.width,height:sz.height,format})}),
            "vp9"=>if direction==Direction::Decode {v.nominal_fps.is_none()&&crate::vp9_decode10::supported(VideoShape{width:sz.width,height:sz.height,format})}else{v.nominal_fps.is_none()&&crate::vp9_decode10::supports_encode(VideoShape{width:sz.width,height:sz.height,format})},
            "png"=>matches!(format,PixelId::Gray8|PixelId::Rgb24|PixelId::Rgba8|PixelId::Gray16Le|PixelId::Gray16Be|PixelId::Rgb48Le|PixelId::Rgb48Be|PixelId::Rgba64Le|PixelId::Rgba64Be),
            "targa"=>matches!(format,PixelId::Gray8|PixelId::Bgr24|PixelId::Bgra8),
            "gif"=>matches!(format,PixelId::Rgb24|PixelId::Rgba8),
            "tiff"=>matches!(format,PixelId::Gray8|PixelId::Rgb24|PixelId::Gray16Le|PixelId::Gray16Be|PixelId::Rgb48Le|PixelId::Rgb48Be|PixelId::Rgba8|PixelId::Rgba64Le|PixelId::Rgba64Be),
            "sgi"|"pcx"=>matches!(format,PixelId::Gray8|PixelId::Rgb24),
            _=>false
        };
        let shape=VideoShape{width:sz.width,height:sz.height,format};
        (valid&&shape.bytes().is_ok()).then_some(shape)
    }
    fn decode(self,shape:VideoShape,input:&[u8])->Result<Vec<u8>>{
        if input.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(resource("coded image limit"));}
        match self.name{"roq"=>crate::roqvideo80::decode(shape,input),"qdraw"=>crate::qdraw79::decode(shape,input),"vcr1"=>crate::vcr178::decode(shape,input),"cdxl"=>crate::cdxl76::decode(shape,input),"flic"=>crate::flic75::decode(shape,input),"aasc"=>crate::aasc74::decode(shape,input),"sgirle"=>crate::sgirle73::decode(shape,input),"8bps"=>crate::qt8bps72::decode(shape,input),"hap"=>crate::hap68::decode(shape,input),"dirac"=>crate::vc2_hq65::decode(shape,input),"vble"=>crate::vble64::decode(shape,input),"cscd"=>crate::cscd60::decode(shape,input),"fraps"|"cyuv"=>crate::legacy_video56::decode(self.name,shape,input),"y41p"|"cljr"=>crate::y411_54::decode(self.name,shape,input),"avrp"|"012v"=>crate::packed_more53::decode(self.name,shape,input),"r210"|"r10k"=>crate::packed_rgb52::decode(self.name,shape,input),"zmbv"=>crate::zmbv46::decode(input,shape),"rpza"=>crate::rpza41::decode(input,shape),"msvideo1"=>crate::msvideo1_39::decode(input,shape),"cinepak"=>crate::cinepak38::decode(input,shape),"h261"=>crate::h26132::decode(input,shape),"jpeg2000"=>crate::jpeg2000_32::decode(input,shape),"vvc"=>crate::vvc_decode30::decode(input,shape),"pgm"|"ppm"=>crate::pnm::decode(self.name,input,shape),"pam"=>crate::pam13::decode(input,shape),"pbm"=>crate::pbm15::decode(input,shape),"wbmp"=>crate::wbmp20::decode(input,shape),"alias_pix"=>crate::alias_pix22::decode(input,shape),"vbn"=>crate::vbn22::decode(input,shape),"dpx"=>crate::dpx23::decode(input,shape),"fits"=>crate::fits24::decode(input,shape),"avui"=>crate::avui24::decode(input,shape),"v210x"=>crate::v210x23::decode(input,shape),"xbm"=>crate::xbm15::decode(input,shape),"xpm"=>crate::xpm21::decode(input,shape),"sunrast"=>crate::sunrast15::decode(input,shape),"xwd"=>crate::xwd16::decode(input,shape),"pgmyuv"=>crate::pgmyuv16::decode(input,shape),"bmp"=>crate::bmp::decode(input,shape),"qoi"=>crate::qoi::decode(input,shape),"png"=>crate::png::decode(input,shape),"targa"=>crate::tga::decode(input,shape),"gif"=>crate::gif::decode(input,shape),"tiff"=>crate::tiff::decode(input,shape),"sgi"=>crate::sgi::decode(input,shape),"pcx"=>crate::pcx::decode(input,shape),"mjpeg"=>crate::jpeg_progressive13::decode_or_baseline(input,shape),"qtrle"=>crate::lossless_video08::decode(input,shape),"v210"|"yuv4"|"bitpacked"=>crate::packed_video::decode(self.name,input,shape),"webp"=>if shape.format==PixelId::Yuv420p8{crate::webp_lossy13::decode(input,shape)}else{crate::webp09::decode(input,shape)},"vp9"=>crate::vp9_decode10::decode(input,shape),"mpeg4"|"h263"=>crate::mpeg4_h263_codec26::decode(self.name,input,shape),"vp8"=>crate::vp8_decode11::decode(input,shape),"ffv1"=>crate::ffv1_11::decode(input,shape),"mpeg1video"|"mpeg2video"=>crate::mpeg_intra_decode13::decode(self.name,input,shape),_=>Err(unsupported("image provider unavailable"))}
    }
    fn encode(self,shape:VideoShape,input:&[u8])->Result<Vec<u8>>{
        let output=match self.name{"roq"=>crate::roqvideo80::encode(shape,input),"hap"=>crate::hap68::encode(shape,input),"dirac"=>crate::vc2_hq_encode66::encode(shape,input),"vble"=>crate::vble64::encode(shape,input),"cljr"=>crate::cljr_encode55::encode(shape,input),"y41p"=>crate::y411_54::encode(shape,input),"avrp"=>crate::packed_more53::encode(shape,input),"r210"|"r10k"=>crate::packed_rgb52::encode(self.name,shape,input),"zmbv"=>crate::zmbv46::encode(shape,input),"rpza"=>crate::rpza41::encode(shape,input),"msvideo1"=>crate::msvideo1_39::encode(shape,input),"cinepak"=>crate::cinepak38::encode(shape,input),"pgm"|"ppm"=>crate::pnm::encode(self.name,shape,input),"pam"=>crate::pam13::encode(shape,input),"pbm"=>crate::pbm15::encode(shape,input),"wbmp"=>crate::wbmp20::encode(shape,input),"alias_pix"=>crate::alias_pix22::encode(shape,input),"vbn"=>crate::vbn22::encode(shape,input),"dpx"=>crate::dpx23::encode(shape,input),"fits"=>crate::fits24::encode(shape,input),"avui"=>crate::avui24::encode(shape,input),"xbm"=>crate::xbm15::encode(shape,input),"sunrast"=>crate::sunrast15::encode(shape,input),"xwd"=>crate::xwd16::encode(shape,input),"pgmyuv"=>crate::pgmyuv16::encode(shape,input),"bmp"=>if self.indexed_bmp{crate::bmp::encode_indexed(shape,input)}else{crate::bmp::encode(shape,input)},"qoi"=>crate::qoi::encode(shape,input),"png"=>crate::png::encode(shape,input),"targa"=>crate::tga::encode(shape,input),"gif"=>crate::gif::encode(shape,input),"tiff"=>crate::tiff::encode(shape,input),"sgi"=>crate::sgi::encode(shape,input),"pcx"=>crate::pcx::encode(shape,input),"mjpeg"=>crate::jpeg_encode::encode(shape,input),"qtrle"=>crate::lossless_video08::encode(shape,input),"v210"|"yuv4"|"bitpacked"=>crate::packed_video::encode(self.name,shape,input),"webp"=>crate::webp09::encode(shape,input),"mpeg4"|"h263"=>crate::mpeg4_h263_codec26::encode(self.name,shape,input),"h261"=>crate::h26132::encode(shape,input),"jpeg2000"=>crate::jpeg2000_32::encode(shape,input),"vvc"=>crate::vvc_encode29::encode(shape,input),"hevc"=>if shape.format==PixelId::Yuv420p10Le{crate::hevc_main10_encode29::encode(shape,input)}else{crate::hevc_encode27::encode(shape,input)},"vp8"=>crate::vp8_encode26::encode(shape,input),"vp9"=>crate::vp9_decode10::encode(shape,input),"ffv1"=>crate::ffv1_11::encode(shape,input),"mpeg1video"=>crate::mpeg1_encode12::encode(shape,input),"mpeg2video"=>crate::mpeg1_encode12::encode_mpeg2(shape,input),_=>Err(unsupported("image provider unavailable"))}?;
        if output.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(resource("coded image limit"));}
        Ok(output)
    }
}
#[derive(Clone)]
struct ImageFactory {codec:ImageCodec,budget:MemoryBudget}
struct Slot<O,F>{pending:Option<O>,ended:bool,map:F}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F>{
    fn submit(&mut self, input:&I)->Result<SubmitStatus>{
        if self.ended{return Err(MediaError::new(ErrorKind::InvalidState,"closed image session"));}
        if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput);}
        self.pending=Some((self.map)(input)?);Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<O>>{Ok(match self.pending.take(){Some(o)=>PullOutcome::Item(o),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.ended=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.ended=false;self.pending=None;Ok(())}
}
fn timing(pts:Option<Timestamp>,duration:Option<Timestamp>,clock:Option<TimeBase>)->Result<()>{
    if [pts,duration].into_iter().flatten().any(|t|Some(t.base())!=clock){return Err(unsupported("image timing outside selected time base"));}
    Ok(())
}
impl DecodeFactory for ImageFactory{
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{Ok(if self.codec.shape(cfg,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,cfg:&OpenConfig)->Result<Box<DecodeBackend>>{
        let shape=self.codec.shape(cfg,Direction::Decode).ok_or_else(||unsupported("unsupported image decode shape"))?;
        let mszh_mode=if self.codec.name=="mszh"{cfg.stream().extradata().and_then(|x|crate::mszh51::mode(x.as_slice()))}else{None};
        let m101_layout=if self.codec.name=="m101"{Some(crate::m10177::layout(shape,cfg.stream().extradata().ok_or_else(||unsupported("M101 requires codec descriptor"))?.as_slice()).ok_or_else(||unsupported("unsupported M101 descriptor"))?)}else{None};
        let c=self.codec;let budget=self.budget.clone();let clock=cfg.stream().time_base();
        Ok(Box::new(Slot{pending:None,ended:false,map:move|packet:&Packet|{
            if packet.flags().corrupt||packet.flags().discard||!packet.metadata().is_empty()||!packet.side_data().is_empty(){return Err(unsupported("unsupported image packet flags or annotations"));}
            if packet.dts().is_some_and(|x|Some(x)!=packet.pts()){return Err(unsupported("image decode/presentation timestamps differ"));}
            timing(packet.pts(),packet.duration(),clock)?;
            // Scratch allocation is explicitly bounded by shape and codec limits.
            // Admission of immutable output backing is charged to shared core budget.
            if shape.bytes()?>budget.limit().saturating_sub(budget.used()){return Err(resource("decoded image exceeds remaining payload quota"));}
            let out=if let Some(l)=m101_layout{crate::m10177::decode(shape,l,packet.payload().as_slice())?}else if let Some(mode)=mszh_mode{crate::mszh51::decode(shape,mode,packet.payload().as_slice())?}else{c.decode(shape,packet.payload().as_slice())?};
            if out.len()!=shape.bytes()?{return Err(invalid("image decoder returned unexpected extent"));}
            canonical_frame(shape,c.name,packet.stream(),packet.epoch(),packet.pts(),packet.duration(),SharedBytes::copy_from_slice(&budget,&out)?)
        }}))
    }
}
impl EncodeFactory for ImageFactory{
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{Ok(if self.codec.shape(cfg,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,cfg:&OpenConfig)->Result<Box<EncodeBackend>>{
        let shape=self.codec.shape(cfg,Direction::Encode).ok_or_else(||unsupported("unsupported image encode shape"))?;
        let c=self.codec;let budget=self.budget.clone();let clock=cfg.stream().time_base();
        let hap_profile=if c.name=="hap"{cfg.stream().params().and_then(|p|match &p.coding.profile{Some(ProfileId::Named(n))=>crate::hap68::HapProfile::parse(n),_=>None})}else{None};
        Ok(Box::new(Slot{pending:None,ended:false,map:move|frame:&Frame|{
            let Frame::Video(video)=frame else{return Err(unsupported("image encoder requires CPU video"));};
            if video.presentation().is_some()||video.desc().color!=image_color(c.name,shape.format)||!frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(unsupported("image encoder cannot preserve presentation/color/metadata")); }
            timing(frame.pts(),frame.duration(),clock)?;
            if matches!(c.name,"mpeg1video"|"mpeg2video"|"dirac")&&frame.duration()!=Some(Timestamp::new(1,TimeBase::new(1,25)?)){
                return Err(unsupported("independent one-picture sequence requires 25fps duration"));
            }
            let raw=copy_tight(video,shape)?;
            let out=if let Some(profile)=hap_profile{crate::hap68::encode_profile(shape,&raw,profile)?}else{c.encode(shape,&raw)?};
            Packet::new(frame.stream(),frame.epoch(),SharedBytes::copy_from_slice(&budget,&out)?,
                PacketHeader{pts:frame.pts(),duration:frame.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())
        }}))
    }
}
/// Fixed native image profiles. No hardware/native OS wrapper.
pub fn register_images(builder:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    for name in ["roq","hap","dirac","vble","y41p","avrp","r210","r10k","pgm","ppm","pam","pbm","wbmp","alias_pix","vbn","dpx","fits","avui","xbm","sunrast","xwd","pgmyuv","bmp","qoi","png","targa","gif","tiff","sgi","pcx","mjpeg","qtrle","v210","yuv4","bitpacked","webp"]{
        let f=ImageFactory{codec:ImageCodec{name,indexed_bmp:false},budget:budget.clone()};
        for (op,label,factory) in [(Operation::Decode,"decode",Factory::Decode(Box::new(f.clone()))),(Operation::Encode,"encode",Factory::Encode(Box::new(f)))]{
            builder.register(Capability::new(if name=="webp"{format!("image-webp.{name}.{label}")}else{format!("native.{name}.{label}")},name.into(),vec![],MediaKind::Video,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,factory)?;
        }
    }
    let bmp=ImageFactory{codec:ImageCodec{name:"bmp",indexed_bmp:true},budget:budget.clone()};
    builder.register(Capability::new("native.bmp.adaptive-lossless.encode".into(),"bmp".into(),vec![],
        MediaKind::Video,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,
        Factory::Encode(Box::new(bmp)))?;
    for name in ["mpeg1video","mpeg2video"]{
        let f=ImageFactory{codec:ImageCodec{name,indexed_bmp:false},budget:budget.clone()};
        builder.register(Capability::new(format!("native.{name}.encode"),name.into(),vec![],
            MediaKind::Video,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,
            Factory::Encode(Box::new(f.clone())))?;
        builder.register(Capability::new(format!("native.{name}.decode"),name.into(),vec![],
            MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,
            Factory::Decode(Box::new(f)))?;
    }
    let mszh=ImageFactory{codec:ImageCodec{name:"mszh",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("native.mszh.decode".into(),"mszh".into(),vec![],
        MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,
        Factory::Decode(Box::new(mszh)))?;
    let v012=ImageFactory{codec:ImageCodec{name:"012v",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("native.012v.decode".into(),"012v".into(),vec![],
        MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,
        Factory::Decode(Box::new(v012)))?;
    let cljr=ImageFactory{codec:ImageCodec{name:"cljr",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("native.cljr.decode".into(),"cljr".into(),vec![],
        MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,
        Factory::Decode(Box::new(cljr)))?;
    for name in ["fraps","cyuv","cscd","8bps","sgirle","aasc","flic","cdxl","m101","vcr1","qdraw"] {
        let f=ImageFactory{codec:ImageCodec{name,indexed_bmp:false},budget:budget.clone()};
        builder.register(Capability::new(format!("native.{name}.decode"),name.into(),vec![],
            MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,
            Factory::Decode(Box::new(f)))?;
    }
    let v210x=ImageFactory{codec:ImageCodec{name:"v210x",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("native.v210x.decode".into(),"v210x".into(),vec![],
        MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,
        Factory::Decode(Box::new(v210x)))?;
    let cljr=ImageFactory{codec:ImageCodec{name:"cljr",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("native.cljr.encode".into(),"cljr".into(),vec![],
        MediaKind::Video,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,
        Factory::Encode(Box::new(cljr)))?;
    let xpm=ImageFactory{codec:ImageCodec{name:"xpm",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("native.xpm.decode".into(),"xpm".into(),vec![],
        MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,
        Factory::Decode(Box::new(xpm)))?;
    let f=ImageFactory{codec:ImageCodec{name:"ffv1",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("codec-ffv1.ffv1.decode".into(),"ffv1".into(),vec![],
        MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.1.0".into(),0,Availability::DeclaredAvailable)?,
        Factory::Decode(Box::new(f.clone())))?;
    builder.register(Capability::new("codec-ffv1.ffv1.encode".into(),"ffv1".into(),vec![],
        MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.1.0".into(),0,Availability::DeclaredAvailable)?,
        Factory::Encode(Box::new(f)))?;
    let f=ImageFactory{codec:ImageCodec{name:"vp8",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("image-webp.vp8.decode".into(),"vp8".into(),vec![],
        MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.2.4".into(),0,Availability::DeclaredAvailable)?,
        Factory::Decode(Box::new(f)))?;
    for (codec,provider,version) in [("mpeg4","oxideav-mpeg4video","0.1.8"),("h263","oxideav-h263","0.0.10")]{
        let f=ImageFactory{codec:ImageCodec{name:codec,indexed_bmp:false},budget:budget.clone()};
        builder.register(Capability::new(format!("{provider}.{codec}.intra.decode"),codec.into(),vec![],
            MediaKind::Video,Operation::Decode,Provider::NativeRust,version.into(),0,Availability::DeclaredAvailable)?,
            Factory::Decode(Box::new(f.clone())))?;
        builder.register(Capability::new(format!("{provider}.{codec}.intra.encode"),codec.into(),vec![],
            MediaKind::Video,Operation::Encode,Provider::NativeRust,version.into(),0,Availability::DeclaredAvailable)?,
            Factory::Encode(Box::new(f)))?;
    }
    let h261=ImageFactory{codec:ImageCodec{name:"h261",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("oxideav-h261.h261.intra.decode".into(),"h261".into(),vec![],
        MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.0.7".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(h261.clone())))?;
    builder.register(Capability::new("oxideav-h261.h261.intra.encode".into(),"h261".into(),vec![],
        MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.0.7".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(h261)))?;
    let zmbv=ImageFactory{codec:ImageCodec{name:"zmbv",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("native.zmbv.bgrx-keyframe.decode".into(),"zmbv".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(zmbv.clone())))?;
    builder.register(Capability::new("native.zmbv.bgrx-keyframe.encode".into(),"zmbv".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(zmbv)))?;
    let rpza=ImageFactory{codec:ImageCodec{name:"rpza",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("native.rpza.rgb555-intra.decode".into(),"rpza".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(rpza.clone())))?;
    builder.register(Capability::new("native.rpza.rgb555-intra.encode".into(),"rpza".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(rpza)))?;
    let msv=ImageFactory{codec:ImageCodec{name:"msvideo1",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("native.msvideo1.rgb555-intra.decode".into(),"msvideo1".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(msv.clone())))?;
    builder.register(Capability::new("native.msvideo1.rgb555-intra.encode".into(),"msvideo1".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(msv)))?;
    let cp=ImageFactory{codec:ImageCodec{name:"cinepak",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("oxideav-cinepak.cinepak.intra.decode".into(),"cinepak".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.0.3".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(cp.clone())))?;
    builder.register(Capability::new("oxideav-cinepak.cinepak.intra.encode".into(),"cinepak".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.0.3".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(cp)))?;
    let j2k=ImageFactory{codec:ImageCodec{name:"jpeg2000",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("oxideav-jpeg2000.jpeg2000.lossless.decode".into(),"jpeg2000".into(),vec![],
        MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.0.17".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(j2k.clone())))?;
    builder.register(Capability::new("oxideav-jpeg2000.jpeg2000.lossless.encode".into(),"jpeg2000".into(),vec![],
        MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.0.17".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(j2k)))?;
    let vvc_e=ImageFactory{codec:ImageCodec{name:"vvc",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("oxideav-h266.vvc.intra.encode".into(),"vvc".into(),vec![],
        MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.0.10".into(),0,Availability::DeclaredAvailable)?,
        Factory::Encode(Box::new(vvc_e.clone())))?;
    builder.register(Capability::new("oxideav-h266.vvc.intra.decode".into(),"vvc".into(),vec![],
        MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.0.10".into(),0,Availability::DeclaredAvailable)?,
        Factory::Decode(Box::new(vvc_e)))?;
    let hevc_e=ImageFactory{codec:ImageCodec{name:"hevc",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("oxideav-h265.hevc.intra.encode".into(),"hevc".into(),vec![],
        MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.0.15".into(),0,Availability::DeclaredAvailable)?,
        Factory::Encode(Box::new(hevc_e)))?;
    let vp8e=ImageFactory{codec:ImageCodec{name:"vp8",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("oxideav-vp8.vp8.intra.encode".into(),"vp8".into(),vec![],
        MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.2.7".into(),0,Availability::DeclaredAvailable)?,
        Factory::Encode(Box::new(vp8e)))?;
    let f=ImageFactory{codec:ImageCodec{name:"vp9",indexed_bmp:false},budget:budget.clone()};
    builder.register(Capability::new("rusty-vp9.vp9.decode".into(),"vp9".into(),vec![],
        MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.4.0".into(),0,Availability::DeclaredAvailable)?,
        Factory::Decode(Box::new(f.clone())))?;
    builder.register(Capability::new("rusty-vp9.vp9.encode".into(),"vp9".into(),vec![],
        MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.4.0".into(),0,Availability::DeclaredAvailable)?,
        Factory::Encode(Box::new(f)))?;
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::{codec::{Decoder,Encoder,PushOutcome},params::{CodecParams,CodedSize,VideoParams},provider::{BackendPolicy,Instance},stream::StreamOptions};
    fn cfg(codec:&str,shape:VideoShape,direction:Direction)->OpenConfig{
        OpenConfig::new(fm_core::StreamDesc::new(StreamId(3),Epoch(1),MediaKind::Video,codec,StreamOptions{
            time_base:Some(TimeBase::new(1,25).unwrap()),params:Some(CodecParams{
                media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:shape.width,height:shape.height}),pixel_id:Some(shape.format),nominal_fps:None}),
                coding:Default::default()}),..Default::default()}).unwrap(),direction,BackendPolicy::Exact(Provider::NativeRust),1).unwrap()
    }
    #[test]
    fn actual_image_catalog_all_nineteen_profiles_and_unknown_timestamps(){
        for (codec,format) in [("pgm",PixelId::Gray8),("ppm",PixelId::Rgb24),("bmp",PixelId::Bgr24),("qoi",PixelId::Rgb24),("qoi",PixelId::Rgba8),("png",PixelId::Gray8),("png",PixelId::Rgb24),("png",PixelId::Rgba8),("targa",PixelId::Gray8),("targa",PixelId::Bgr24),("targa",PixelId::Bgra8),("gif",PixelId::Rgb24),("gif",PixelId::Rgba8),("tiff",PixelId::Gray8),("tiff",PixelId::Rgb24),("sgi",PixelId::Gray8),("sgi",PixelId::Rgb24),("pcx",PixelId::Gray8),("pcx",PixelId::Rgb24)]{
            let shape=VideoShape{width:5,height:3,format};
            let mut raw:Vec<u8>=(0..shape.bytes().unwrap()).map(|i|(i*73+11) as u8).collect();
            if codec=="gif"&&format==PixelId::Rgba8 {for px in raw.chunks_exact_mut(4){px[3]=255;}}
            let budget=MemoryBudget::new(16384);
            let catalog=crate::catalog(&budget).unwrap();
            let ec=cfg(codec,shape,Direction::Encode);let dc=cfg(codec,shape,Direction::Decode);
            let Instance::Encode(mut enc)=catalog.select(&ec).unwrap().open().unwrap().instance else{panic!("encoder")};
            let Instance::Decode(mut dec)=catalog.select(&dc).unwrap().open().unwrap().instance else{panic!("decoder")};
            let f=canonical_frame(shape,codec,StreamId(3),Epoch(1),None,None,SharedBytes::copy_from_slice(&budget,&raw).unwrap()).unwrap();
            assert!(matches!(enc.push(f.clone()).unwrap(),PushOutcome::Accepted));
            assert!(matches!(enc.push(f).unwrap(),PushOutcome::NeedOutput(_)));
            let PullOutcome::Item(p)=enc.pull().unwrap() else{panic!("packet")};
            assert!(p.flags().key);assert_eq!((p.pts(),p.duration()),(None,None));
            enc.finish().unwrap();assert!(matches!(enc.pull().unwrap(),PullOutcome::Eof));
            assert!(matches!(dec.push(p).unwrap(),PushOutcome::Accepted));dec.finish().unwrap();
            let PullOutcome::Item(Frame::Video(v))=dec.pull().unwrap() else{panic!("frame")};
            assert_eq!(v.desc().color,color_for(codec));assert_eq!(copy_tight(&v,shape).unwrap(),raw);
            assert!(matches!(dec.pull().unwrap(),PullOutcome::Eof));drop(v);
            assert_eq!(budget.used(),0);
        }
    }
    #[test]
    fn bmp_adaptive_profile_is_explicit_and_default_unchanged(){
        use fm_core::params::{CodingHints,ProfileId};
        let shape=VideoShape{width:128,height:4,format:PixelId::Bgr24};
        let budget=MemoryBudget::new(32768);
        let cat=crate::catalog(&budget).unwrap();
        let explicit=|name:&str,direction:Direction|OpenConfig::new(fm_core::StreamDesc::new(
            StreamId(3),Epoch(1),MediaKind::Video,"bmp",StreamOptions{
                time_base:Some(TimeBase::new(1,25).unwrap()),params:Some(CodecParams{
                    media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:shape.width,height:shape.height}),pixel_id:Some(shape.format),nominal_fps:None}),
                    coding:CodingHints{profile:Some(ProfileId::Named(name.into())),..Default::default()}}),..Default::default()}).unwrap(),
            direction,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
        let legacy=cfg("bmp",shape,Direction::Encode);
        assert_eq!(cat.select(&legacy).unwrap().capability().id(),"native.bmp.encode");
        let selected=explicit("adaptive-lossless",Direction::Encode);
        assert_eq!(cat.select(&selected).unwrap().capability().id(),"native.bmp.adaptive-lossless.encode");
        assert!(cat.select(&explicit("adaptive-lossless",Direction::Decode)).is_err());
        assert!(cat.select(&explicit("unknown",Direction::Encode)).is_err());
        let raw=vec![7;shape.bytes().unwrap()];
        let frame=canonical_frame(shape,"bmp",StreamId(3),Epoch(1),None,None,SharedBytes::copy_from_slice(&budget,&raw).unwrap()).unwrap();
        let Instance::Encode(mut enc)=cat.select(&selected).unwrap().open().unwrap().instance else{panic!("encoder")};
        assert!(matches!(enc.push(frame.clone()).unwrap(),PushOutcome::Accepted));
        assert!(matches!(enc.push(frame).unwrap(),PushOutcome::NeedOutput(_)));
        let PullOutcome::Item(p)=enc.pull().unwrap() else{panic!("packet")};
        assert_eq!(crate::bmp::decode(p.payload().as_slice(),shape).unwrap(),raw);
        assert!(p.payload().len()<crate::bmp::encode(shape,&raw).unwrap().len());
        enc.finish().unwrap();assert!(matches!(enc.pull().unwrap(),PullOutcome::Eof));
    }
    #[test]
    fn qoi_srgb_metadata_is_explicit_and_unrepresentable_primaries_are_rejected(){
        let shape=VideoShape{width:1,height:1,format:PixelId::Rgb24};
        let raw=[7;3];let budget=MemoryBudget::new(1024);
        let c=color_for("qoi");
        assert_eq!((c.matrix,c.range,c.primaries,c.transfer),(Matrix::Rgb,ColorRange::Full,Primaries::Bt709,Transfer::Srgb));
        let bad=VideoDesc{width:1,height:1,visible:Rect{x:0,y:0,width:1,height:1},format:PixelId::Rgb24,color:ColorInfo{primaries:Primaries::Bt2020,..c}};
        let f=Frame::Video(VideoFrame::new(StreamId(3),Epoch(1),None,bad,vec![PlaneLayout{offset:0,stride:3,row_bytes:3,rows:1}],SharedBytes::copy_from_slice(&budget,&raw).unwrap()).unwrap());
        let registry=crate::catalog(&budget).unwrap();
        let ec=cfg("qoi",shape,Direction::Encode);
        let Instance::Encode(mut enc)=registry.select(&ec).unwrap().open().unwrap().instance else{panic!("encoder")};
        let rejected=enc.push(f).unwrap_err();assert_eq!(rejected.error.kind,ErrorKind::Unsupported);drop(rejected);
        assert_eq!(budget.used(),0);
    }
    #[test]
    fn image_provider_rejects_color_loss_and_insufficient_quota(){
        let shape=VideoShape{width:2,height:2,format:PixelId::Rgb24};
        let raw=[7;12];let budget=MemoryBudget::new(13);
        let catalog=crate::catalog(&budget).unwrap();
        let ec=cfg("qoi",shape,Direction::Encode);
        let Instance::Encode(mut enc)=catalog.select(&ec).unwrap().open().unwrap().instance else{panic!("encoder")};
        let wrong=canonical_frame(shape,"ppm",StreamId(3),Epoch(1),None,None,SharedBytes::copy_from_slice(&budget,&raw).unwrap()).unwrap();
        let error=enc.push(wrong).unwrap_err();assert_eq!(error.error.kind,ErrorKind::Unsupported);drop(error);
        assert_eq!(budget.used(),0);
        let mut enc=match catalog.select(&ec).unwrap().open().unwrap().instance{Instance::Encode(e)=>e,_=>panic!("encoder")};
        let f=canonical_frame(shape,"qoi",StreamId(3),Epoch(1),None,None,SharedBytes::copy_from_slice(&budget,&raw).unwrap()).unwrap();
        let error=enc.push(f).unwrap_err();assert_eq!(error.error.kind,ErrorKind::ResourceLimit);
        drop(error);assert_eq!(budget.used(),0);
    }
}
