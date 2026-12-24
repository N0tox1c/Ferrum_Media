//! Bounded rav1e AV1 still-picture encoder. Each packet contains an independent
//! low-overhead AV1 temporal unit with its own sequence header and key picture.
//! This is not a general inter-frame, rate-control or AV1 decoder profile.
use crate::video::{copy_tight, VideoShape};
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{ColorInfo, ColorRange, Matrix, Primaries, Transfer};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags, PacketHeader};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, Direction, EncodeFactory, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, EncodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase};
use rav1e::prelude::{ChromaSampling, Config, Context, EncoderConfig, EncoderStatus, FrameType, PixelRange};

// One pending output; bounded CPU geometry, one rav1e context and one
// picture in flight. rav1e's internal scratch is NOT charged to MemoryBudget.
const MAX_PACKET: usize = 2 * 1024 * 1024;
const DRAIN_LIMIT: usize = 8;
fn unsupported(s: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported,s) }
fn internal(s: &'static str) -> MediaError { MediaError::new(ErrorKind::Internal,s) }
pub(crate) fn monochrome(shape: VideoShape) -> bool {
    matches!(shape.format, PixelId::Gray8|PixelId::Gray10Le|PixelId::Gray12Le)
}

fn profile(shape: VideoShape) -> bool {
    matches!(shape.format, PixelId::Yuv420p8|PixelId::Yuv420p10Le|PixelId::Yuv444p8|PixelId::Gray8|PixelId::Gray10Le|PixelId::Gray12Le|PixelId::Yuv422p10Le|PixelId::Yuv420p12Le|PixelId::Yuv444p12Le)
        && (16..=640).contains(&shape.width) && (16..=480).contains(&shape.height)
}

pub(crate) fn color() -> ColorInfo {
    ColorInfo { matrix: Matrix::Unspecified, range: ColorRange::Limited,
        primaries: Primaries::Unspecified, transfer: Transfer::Unspecified }
}

pub(crate) fn bit_depth(shape:VideoShape)->usize{
    match shape.format{PixelId::Yuv420p10Le|PixelId::Yuv422p10Le|PixelId::Gray10Le=>10,
        PixelId::Yuv420p12Le|PixelId::Yuv444p12Le|PixelId::Gray12Le=>12,_=>8}
}
pub(crate) fn sampling(shape:VideoShape)->ChromaSampling{
    match shape.format{PixelId::Gray8|PixelId::Gray10Le|PixelId::Gray12Le=>ChromaSampling::Cs400,PixelId::Yuv422p10Le=>ChromaSampling::Cs422,
        PixelId::Yuv444p8|PixelId::Yuv444p12Le=>ChromaSampling::Cs444,_=>ChromaSampling::Cs420}
}
/// The coded frame may have odd dimensions. Chroma uses ceiling division,
/// matching the core logical layout, AV1's cropped output and rav1e input.
pub(crate) fn chroma_extent(shape:VideoShape)->(usize,usize){
    let (w,h)=(shape.width as usize,shape.height as usize);
    match sampling(shape){ChromaSampling::Cs420=>(w.div_ceil(2),h.div_ceil(2)),ChromaSampling::Cs422=>(w.div_ceil(2),h),
        ChromaSampling::Cs444=>(w,h),ChromaSampling::Cs400=>(0,0)}
}
pub(crate) fn component_bytes(shape:VideoShape, bytes:&[u8])->Result<usize>{
    let depth=bit_depth(shape);
    if depth>8{
        if bytes.chunks_exact(2).any(|p|u16::from_le_bytes([p[0],p[1]])>=1<<depth){
            return Err(MediaError::new(ErrorKind::InvalidData,"AV1 component exceeds bit depth"));
        }
        Ok(2)
    }else{Ok(1)}
}
fn encode_picture(shape: VideoShape, bytes: &[u8]) -> Result<Vec<u8>> {
    if bit_depth(shape)>8{encode_typed::<u16>(shape,bytes)}else{encode_typed::<u8>(shape,bytes)}
}
fn encode_typed<T:rav1e::Pixel>(shape:VideoShape,bytes:&[u8])->Result<Vec<u8>>{
    if !profile(shape) { return Err(unsupported("AV1 still picture shape outside profile")); }
    if bytes.len() != shape.bytes()? { return Err(MediaError::new(ErrorKind::InvalidData,"AV1 raw extent mismatch")); }
    let lane=component_bytes(shape,bytes)?;
    let (w,h) = (shape.width as usize,shape.height as usize);
    let mut enc = EncoderConfig::with_speed_preset(10);
    enc.width = w;
    enc.height = h;
    enc.bit_depth = bit_depth(shape);
    enc.chroma_sampling = sampling(shape);
    enc.pixel_range = PixelRange::Limited;
    enc.still_picture = true;
    enc.enable_timing_info = false;
    enc.low_latency = true;
    enc.quantizer = 48;
    enc.bitrate = 0;
    let cfg = Config::new().with_encoder_config(enc).with_threads(1);
    let mut ctx: Context<T> = cfg.new_context().map_err(|_| internal("rav1e rejected fixed still-picture configuration"))?;
    let mut f = ctx.new_frame();
    if monochrome(shape){
        f.planes[0].copy_from_raw_u8(bytes,w*lane,lane);
    }else{
    let (y, uv) = bytes.split_at(w*h*lane);
    let (cw,ch)=chroma_extent(shape);
    let (u, v) = uv.split_at(cw*ch*lane);
    for (plane,(src,stride)) in f.planes.iter_mut().zip([(y,w),(u,cw),(v,cw)]) {
        plane.copy_from_raw_u8(src,stride*lane,lane);
    }
    }
    ctx.send_frame(f).map_err(|_| internal("rav1e rejected still picture"))?;
    ctx.send_frame(None).map_err(|_| internal("rav1e did not flush still picture"))?;
    let mut result = None;
    for _ in 0..DRAIN_LIMIT {
        match ctx.receive_packet() {
            Ok(p) => {
                if p.input_frameno != 0 || p.frame_type != FrameType::KEY || result.is_some() || p.data.is_empty() {
                    return Err(internal("rav1e returned unexpected still-picture packet"));
                }
                if p.data.len() > MAX_PACKET {
                    return Err(MediaError::new(ErrorKind::ResourceLimit,"AV1 coded picture exceeds limit"));
                }
                result = Some(p.data);
            }
            Err(EncoderStatus::Encoded) => (),
            Err(EncoderStatus::LimitReached) => return result.ok_or_else(|| internal("rav1e produced no still picture")),
            Err(_) => return Err(internal("rav1e could not drain still picture")),
        }
    }
    Err(internal("rav1e still-picture drain exceeded iteration bound"))
}

fn shape_for(cfg: &OpenConfig) -> Option<VideoShape> {
    let stream = cfg.stream();
    if cfg.direction() != Direction::Encode || cfg.threads()!=1 || cfg.options().is_some()
        || stream.kind()!=MediaKind::Video || stream.codec_name()!="av1"
        || stream.extradata().is_some() || stream.codec_tag().is_some()
        || !stream.metadata().is_empty() || !stream.side_data().is_empty() { return None; }
    let params=stream.params()?;
    if params.coding != Default::default() {return None;}
    let MediaParams::Video(v)=&params.media else {return None};
    if v.nominal_fps.is_some() {return None;}
    let s=v.coded?;
    let shape=VideoShape {width:s.width,height:s.height,format:v.pixel_id?};
    profile(shape).then_some(shape)
}
struct Av1Factory(MemoryBudget);
struct StillEncoder {
    shape: VideoShape,
    budget: MemoryBudget,
    clock: Option<TimeBase>,
    pending: Option<Packet>,
    draining: bool,
}
impl EncodeFactory for Av1Factory {
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{
        Ok(if shape_for(cfg).is_some(){Support::Supported}else{Support::Unsupported})
    }
    fn open(&self,cfg:&OpenConfig)->Result<Box<EncodeBackend>> {
        Ok(Box::new(StillEncoder{shape:shape_for(cfg).ok_or_else(||unsupported("unsupported AV1 still-picture configuration"))?,
            budget:self.0.clone(),clock:cfg.stream().time_base(),pending:None,draining:false}))
    }
}
impl CodecBackend<Frame,Packet> for StillEncoder {
    fn submit(&mut self,frame:&Frame)->Result<SubmitStatus> {
        if self.draining {return Err(MediaError::new(ErrorKind::InvalidState,"closed AV1 still-picture encoder"));}
        if self.pending.is_some() {return Ok(SubmitStatus::NeedOutput);}
        let Frame::Video(video)=frame else{return Err(unsupported("AV1 encoder requires CPU video"))};
        if video.presentation().is_some() || video.desc().color!=color()
            || !frame.annotations().metadata().is_empty() || !frame.annotations().side_data().is_empty() {
            return Err(unsupported("AV1 still-picture profile cannot signal these frame attributes"));
        }
        if [frame.pts(),frame.duration()].into_iter().flatten().any(|t|Some(t.base())!=self.clock){
            return Err(unsupported("AV1 frame time base differs from stream"));
        }
        if self.budget.used()>=self.budget.limit() {
            return Err(MediaError::new(ErrorKind::ResourceLimit,"AV1 output budget exhausted"));
        }
        let raw=copy_tight(video,self.shape)?;
        let coded=encode_picture(self.shape,&raw)?;
        self.pending=Some(Packet::new(frame.stream(),frame.epoch(),SharedBytes::copy_from_slice(&self.budget,&coded)?,
            PacketHeader{pts:frame.pts(),duration:frame.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},
            Default::default())?);
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>> {
        Ok(match self.pending.take() {Some(p)=>PullOutcome::Item(p),None if self.draining=>PullOutcome::Eof,None=>PullOutcome::NeedInput})
    }
    fn finish(&mut self)->Result<()> {self.draining=true;Ok(())}
    fn discard(&mut self,_next:Epoch)->Result<()> {self.pending=None;self.draining=false;Ok(())}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()> {
    b.register(Capability::new("rav1e.av1.encode".into(),"av1".into(),vec![],MediaKind::Video,Operation::Encode,
        Provider::NativeRust,"0.8.1".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Av1Factory(budget.clone()))))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::{StreamId,Timestamp};
    fn shape()->VideoShape {VideoShape{width:32,height:18,format:PixelId::Yuv420p8}}
    fn frame(b:&MemoryBudget,e:Epoch,t:Option<Timestamp>,codec:&str)->Frame{
        let s=shape();
        let data:Vec<_>=(0..s.bytes().unwrap()).map(|i|(16+(i*7%210)) as u8).collect();
        crate::video::canonical_frame(s,codec,StreamId(2),e,t,t.map(|x|Timestamp::new(1,x.base())),SharedBytes::copy_from_slice(b,&data).unwrap()).unwrap()
    }
    fn session(b:&MemoryBudget)->StillEncoder {StillEncoder{shape:shape(),budget:b.clone(),clock:Some(TimeBase::new(1,25).unwrap()),pending:None,draining:false}}
    #[test] fn factory_only_admits_explicit_still_profile() {
        use fm_core::params::{CodecParams,CodedSize,FrameRate,VideoParams};
        use fm_core::provider::BackendPolicy;
        use fm_core::stream::StreamOptions;
        let s=shape();
        let mk=|direction,threads,rate,pix,extra| {
            let b=MemoryBudget::new(1);
            let d=fm_core::StreamDesc::new(StreamId(2),Epoch(1),MediaKind::Video,"av1",
                StreamOptions{params:Some(CodecParams{
                    media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),
                    nominal_fps:rate,pixel_id:pix}),coding:Default::default()}),
                    extradata:if extra { Some(SharedBytes::copy_from_slice(&b,&[0]).unwrap()) } else {None},
                    ..Default::default()}).unwrap();
            OpenConfig::new(d,direction,BackendPolicy::Exact(Provider::NativeRust),threads).unwrap()
        };
        let ok=mk(Direction::Encode,1,None,Some(PixelId::Yuv420p8),false);
        assert!(shape_for(&ok).is_some());
        for invalid in [mk(Direction::Decode,1,None,Some(PixelId::Yuv420p8),false),
            mk(Direction::Encode,2,None,Some(PixelId::Yuv420p8),false),
            mk(Direction::Encode,1,Some(FrameRate::new(25,1).unwrap()),Some(PixelId::Yuv420p8),false),
            mk(Direction::Encode,1,None,None,false),mk(Direction::Encode,1,None,Some(PixelId::Yuv420p8),true)] {
            assert!(shape_for(&invalid).is_none());
        }
    }
    #[test] fn bounded_shape_and_exact_planes() {
        let s=shape();
        for bad in [VideoShape{width:15,..s},VideoShape{height:481,..s},VideoShape{width:641,..s},
                    VideoShape{format:PixelId::Yuv422p8,..s}] {
            assert_eq!(encode_picture(bad,&[]).unwrap_err().kind,ErrorKind::Unsupported);
        }
        assert_eq!(encode_picture(s,&[0;32]).unwrap_err().kind,ErrorKind::InvalidData);
        assert!(profile(VideoShape{width:640,height:480,..s}));
    }
    #[test] fn odd_gray_preserves_tight_extent_and_caps() {
        let gray = VideoShape { width: 17, height: 19, format: PixelId::Gray8 };
        assert_eq!(gray.bytes().unwrap(), 323);
        assert!(profile(gray));
        assert!(!profile(VideoShape { width: 641, ..gray }));
        assert!(!profile(VideoShape { width: 15, ..gray }));
        assert!(profile(VideoShape { format: PixelId::Yuv444p8, ..gray }));
        assert_eq!(encode_picture(gray, &[0; 322]).unwrap_err().kind, ErrorKind::InvalidData);
        assert!(!encode_picture(gray, &[32; 323]).unwrap().is_empty());
    }
    #[test] fn odd_chroma_extent_matches_typed_planes_and_rejects_short_input() {
        for (format,cw,ch) in [(PixelId::Yuv420p8,9,10),(PixelId::Yuv420p10Le,9,10),
            (PixelId::Yuv420p12Le,9,10),(PixelId::Yuv422p10Le,9,19),
            (PixelId::Yuv444p8,17,19),(PixelId::Yuv444p12Le,17,19)] {
            let shape = VideoShape { width:17,height:19,format };
            assert_eq!(chroma_extent(shape),(cw,ch));
            let lane=bit_depth(shape).div_ceil(8);
            let bytes=shape.bytes().unwrap();
            assert_eq!(bytes,(17*19+2*cw*ch)*lane);
            let raw=vec![16;bytes];
            let mut raw = raw;
            if lane==2{for p in raw.chunks_exact_mut(2){p[1]=0;}}
            assert_eq!(encode_picture(shape,&raw[..bytes-1]).unwrap_err().kind,ErrorKind::InvalidData);
            assert!(!encode_picture(shape,&raw).unwrap().is_empty());
        }
    }
    #[test] fn gray_high_depth_rejects_out_of_range_and_wrong_extent() {
        for (format,depth) in [(PixelId::Gray10Le,10),(PixelId::Gray12Le,12)] {
            let shape = VideoShape { width:17,height:19,format };
            assert_eq!(shape.bytes().unwrap(),646);
            assert!(profile(shape));
            let mut raw = vec![0;shape.bytes().unwrap()];
            raw[..2].copy_from_slice(&(1u16<<depth).to_le_bytes());
            assert_eq!(encode_picture(shape,&raw).unwrap_err().kind,ErrorKind::InvalidData);
            raw[..2].copy_from_slice(&((1u16<<depth)-1).to_le_bytes());
            assert_eq!(encode_picture(shape,&raw[..645]).unwrap_err().kind,ErrorKind::InvalidData);
            assert!(!encode_picture(shape,&raw).unwrap().is_empty());
        }
    }
    #[test] fn high_depth_extent_and_lane_validation(){
        let s=VideoShape{format:PixelId::Yuv420p10Le,..shape()};
        let mut raw=vec![0u8;s.bytes().unwrap()];
        raw[1]=4;
        assert_eq!(encode_picture(s,&raw).unwrap_err().kind,ErrorKind::InvalidData);
        raw[1]=3;
        assert!(!encode_picture(s,&raw).unwrap().is_empty());
    }
    #[test] fn independent_key_packet_backpressure_timing_reset_and_drain() {
        let b=MemoryBudget::new(8192); let mut enc=session(&b);
        let pts=Timestamp::new(-7,TimeBase::new(1,25).unwrap());
        let f=frame(&b,Epoch(1),Some(pts),"av1");
        assert!(matches!(enc.submit(&f).unwrap(),SubmitStatus::Accepted));
        assert!(matches!(enc.submit(&f).unwrap(),SubmitStatus::NeedOutput));
        enc.finish().unwrap();
        let PullOutcome::Item(p)=enc.receive().unwrap() else {panic!("missing packet")};
        assert_eq!((p.pts(),p.duration(),p.epoch()),(f.pts(),f.duration(),Epoch(1)));
        assert!(p.flags().key && !p.payload().is_empty());
        assert!(matches!(enc.receive().unwrap(),PullOutcome::Eof));
        assert!(enc.submit(&f).is_err());
        enc.discard(Epoch(2)).unwrap();
        let f2=frame(&b,Epoch(2),None,"av1");
        enc.submit(&f2).unwrap();
        let PullOutcome::Item(p2)=enc.receive().unwrap() else {panic!("missing reset packet")};
        assert_eq!((p2.epoch(),p2.pts(),p2.duration()),(Epoch(2),None,None));
        assert_eq!(p.payload().as_slice(),p2.payload().as_slice());
        enc.submit(&f2).unwrap();
        enc.discard(Epoch(3)).unwrap();
        assert!(matches!(enc.receive().unwrap(),PullOutcome::NeedInput));
    }
    #[test] fn rejects_unrepresentable_frame_color_clock_and_quota() {
        let b=MemoryBudget::new(8192); let mut enc=session(&b);
        assert_eq!(enc.submit(&frame(&b,Epoch(1),None,"png")).unwrap_err().kind,ErrorKind::Unsupported);
        assert_eq!(enc.submit(&frame(&b,Epoch(1),Some(Timestamp::new(0,TimeBase::new(1,30).unwrap())),"av1")).unwrap_err().kind,ErrorKind::Unsupported);
        let tiny=MemoryBudget::new(1); let mut enc=session(&tiny);
        assert_eq!(enc.submit(&frame(&b,Epoch(1),None,"av1")).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert!(matches!(enc.receive().unwrap(),PullOutcome::NeedInput));
    }
}
