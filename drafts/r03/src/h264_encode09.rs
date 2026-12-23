//! Bounded rusty_h264 H.264 independent IDR encoder. Each packet contains an independent
//! Annex-B access unit with its own SPS/PPS and IDR picture.
//! This is not a general inter-frame, rate-control or H.264 decoder profile.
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
use rusty_h264::{EncodeError, Encoder, EncoderConfig, YuvPlanes};

// One pending output; bounded CPU geometry, one rusty_h264 context and one
// picture in flight. rusty_h264's internal scratch is NOT charged to MemoryBudget.
const MAX_PACKET: usize = 2 * 1024 * 1024;
fn unsupported(s: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported,s) }
fn internal(s: &'static str) -> MediaError { MediaError::new(ErrorKind::Internal,s) }
fn profile(shape: VideoShape) -> bool {
    shape.format == PixelId::Yuv420p8
        && (16..=640).contains(&shape.width) && (16..=480).contains(&shape.height)
        && shape.width % 2 == 0 && shape.height % 2 == 0
}

// Pinned backend emits no VUI, so no explicit range/primaries/transfer/matrix
// may be advertised or accepted. Color conversion is never implicit.
pub(crate) fn color() -> ColorInfo {
    ColorInfo { matrix: Matrix::Unspecified, range: ColorRange::Unspecified,
        primaries: Primaries::Unspecified, transfer: Transfer::Unspecified }
}

fn fixed_config(w:usize,h:usize)->EncoderConfig {
    // Constructor pins 8-bit 4:2:0 Constrained Baseline, CAVLC, Fast,
    // one reference, B=0 and no lookahead, scene cut or mbtree.
    let mut enc = EncoderConfig::baseline(w,h);
    enc.qp=18;
    enc.bitrate=0;
    enc.gop_size=1;
    enc.min_keyint=1;
    enc.aq_strength=0.0;
    enc
}
fn packet_capacity(shape:VideoShape)->Result<usize>{
    // Bound the caller-owned output allocation before invoking the encoder.
    // Includes margin for coded edge macroblocks and escaped RBSP bytes.
    Ok((shape.bytes()?*2+4096).min(MAX_PACKET))
}

fn encode_picture(shape: VideoShape, bytes: &[u8]) -> Result<Vec<u8>> {
    if !profile(shape) { return Err(unsupported("H.264 independent IDR picture shape outside profile")); }
    if bytes.len() != shape.bytes()? { return Err(MediaError::new(ErrorKind::InvalidData,"H.264 raw extent mismatch")); }
    let (w,h) = (shape.width as usize,shape.height as usize);
    let enc = fixed_config(w,h);
    let mut ctx = Encoder::new(enc).map_err(|_| internal("rusty_h264 rejected fixed IDR configuration"))?;
    let (y, uv) = bytes.split_at(w*h);
    let (u, v) = uv.split_at(w*h/4);
    let f = YuvPlanes::tight(w,h,y,u,v).ok_or_else(||internal("rusty_h264 rejected tight planes"))?;
    let capacity = packet_capacity(shape)?;
    let mut result = Vec::new();
    result.try_reserve_exact(capacity).map_err(|_| MediaError::new(ErrorKind::ResourceLimit,"H.264 coded scratch allocation"))?;
    result.resize(capacity,0);
    let len = ctx.encode_into(&f,&mut result).map_err(|e|match e {
        EncodeError::BufferTooSmall{..} => MediaError::new(ErrorKind::ResourceLimit,"H.264 coded output exceeds fixed caller bound"),
        _ => internal("rusty_h264 independent IDR encode failed"),
    })?;
    if len==0 || len>capacity {return Err(internal("rusty_h264 returned invalid access unit size"));}
    result.truncate(len);
    if !ctx.try_flush().map_err(|_|internal("rusty_h264 failed to drain independent IDR"))?.is_empty() {
        return Err(internal("rusty_h264 returned unexpected delayed data"));
    }
    validate_access_unit(&result)?;
    Ok(result)
}

// Annex-B scanning is bounded by the fixed packet limit and requires one
// set of parameter sets and only IDR VCL. Reject unexpected backend output.
fn validate_access_unit(bytes:&[u8])->Result<()> {
    let mut sps=0;
    let mut pps=0;
    let mut idr=0;
    let mut i=0;
    while i+3<=bytes.len() {
        let start = if bytes[i..].starts_with(&[0,0,0,1]) { 4 }
                    else if bytes[i..].starts_with(&[0,0,1]) { 3 }
                    else { i+=1; continue; };
        let header=*bytes.get(i+start).ok_or_else(||internal("empty H.264 NAL unit"))?;
        if header&0x80!=0 {return Err(internal("forbidden bit set in H.264 NAL"));}
        match header&31 {
            7 if sps==0 && pps==0 && idr==0=>{
                let fields=bytes.get(i+start+1..i+start+3).ok_or_else(||internal("short H.264 SPS"))?;
                if fields[0]!=66 || fields[1]&0x40==0 {return Err(internal("H.264 output not Constrained Baseline"));}
                sps+=1;
            },
            8 if sps==1 && pps==0 && idr==0=>pps+=1,
            5 if sps==1 && pps==1 && idr==0=>idr+=1,
            6|9|10|11|12=>(),
            _=>return Err(internal("unexpected H.264 NAL type in independent IDR")),
        }
        i+=start+1;
    }
    if sps!=1||pps!=1||idr!=1 || !bytes.starts_with(&[0,0,1]) && !bytes.starts_with(&[0,0,0,1]) {
        return Err(internal("H.264 output is not exactly one self-contained IDR access unit"));
    }
    Ok(())
}

fn shape_for(cfg: &OpenConfig) -> Option<VideoShape> {
    let stream = cfg.stream();
    if cfg.direction() != Direction::Encode || cfg.threads()!=1 || cfg.options().is_some()
        || stream.kind()!=MediaKind::Video || stream.codec_name()!="h264"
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
struct H264Factory(MemoryBudget);
struct IdrEncoder {
    shape: VideoShape,
    budget: MemoryBudget,
    clock: Option<TimeBase>,
    pending: Option<Packet>,
    draining: bool,
}
impl EncodeFactory for H264Factory {
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{
        Ok(if shape_for(cfg).is_some(){Support::Supported}else{Support::Unsupported})
    }
    fn open(&self,cfg:&OpenConfig)->Result<Box<EncodeBackend>> {
        Ok(Box::new(IdrEncoder{shape:shape_for(cfg).ok_or_else(||unsupported("unsupported H.264 independent IDR configuration"))?,
            budget:self.0.clone(),clock:cfg.stream().time_base(),pending:None,draining:false}))
    }
}
impl CodecBackend<Frame,Packet> for IdrEncoder {
    fn submit(&mut self,frame:&Frame)->Result<SubmitStatus> {
        if self.draining {return Err(MediaError::new(ErrorKind::InvalidState,"closed H.264 independent IDR encoder"));}
        if self.pending.is_some() {return Ok(SubmitStatus::NeedOutput);}
        let Frame::Video(video)=frame else{return Err(unsupported("H.264 encoder requires CPU video"))};
        if video.presentation().is_some() || video.desc().color!=color()
            || !frame.annotations().metadata().is_empty() || !frame.annotations().side_data().is_empty() {
            return Err(unsupported("H.264 independent IDR profile cannot signal these frame attributes"));
        }
        if [frame.pts(),frame.duration()].into_iter().flatten().any(|t|Some(t.base())!=self.clock){
            return Err(unsupported("H.264 frame time base differs from stream"));
        }
        // Preflight logical quota before entering the codec. The upstream
        // memory estimate is advisory, not a counted allocator reservation.
        let model=fixed_config(self.shape.width as usize,self.shape.height as usize).memory_estimate().total;
        let raw_capacity=self.shape.bytes()?;
        let coded_capacity=packet_capacity(self.shape)?;
        let need=model.checked_mul(2).and_then(|n|n.checked_add(raw_capacity))
            .and_then(|n|n.checked_add(coded_capacity.checked_mul(2)?))
            .ok_or_else(||MediaError::new(ErrorKind::ResourceLimit,"H.264 scratch estimate overflow"))?;
        if need>self.budget.limit().saturating_sub(self.budget.used()) {
            return Err(MediaError::new(ErrorKind::ResourceLimit,"H.264 preflight scratch/output budget exhausted"));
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
    b.register(Capability::new("rusty_h264.h264.encode".into(),"h264".into(),vec![],MediaKind::Video,Operation::Encode,
        Provider::NativeRust,"0.17.4".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(H264Factory(budget.clone()))))?;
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
    fn session(b:&MemoryBudget)->IdrEncoder {IdrEncoder{shape:shape(),budget:b.clone(),clock:Some(TimeBase::new(1,25).unwrap()),pending:None,draining:false}}
    #[test] fn factory_only_admits_explicit_idr_profile() {
        use fm_core::params::{CodecParams,CodedSize,FrameRate,VideoParams};
        use fm_core::provider::BackendPolicy;
        use fm_core::stream::StreamOptions;
        let s=shape();
        let mk=|direction,threads,rate,pix,extra| {
            let b=MemoryBudget::new(1);
            let d=fm_core::StreamDesc::new(StreamId(2),Epoch(1),MediaKind::Video,"h264",
                StreamOptions{params:Some(CodecParams{
                    media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),
                    nominal_fps:rate,pixel_id:pix}),coding:Default::default()}),
                    extradata:if extra { Some(SharedBytes::copy_from_slice(&b,&[0]).unwrap()) } else {None},
                    ..Default::default()}).unwrap();
            OpenConfig::new(d,direction,BackendPolicy::Exact(Provider::NativeRust),threads).unwrap()
        };
        let ok=mk(Direction::Encode,1,None,Some(PixelId::Yuv420p8),false);
        assert!(shape_for(&ok).is_some());
        let opts=fm_core::options::Schema::new("rusty_h264.h264.encode",1,&[]).unwrap().resolve(&[]).unwrap();
        assert!(shape_for(&ok.with_options(opts)).is_none());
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
                    VideoShape{width:17,..s},VideoShape{format:PixelId::Yuv444p8,..s}] {
            assert_eq!(encode_picture(bad,&[]).unwrap_err().kind,ErrorKind::Unsupported);
        }
        assert_eq!(encode_picture(s,&[0;32]).unwrap_err().kind,ErrorKind::InvalidData);
        assert!(profile(VideoShape{width:640,height:480,..s}));
    }
    #[test] fn independent_key_packet_backpressure_timing_reset_and_drain() {
        let b=MemoryBudget::new(8*1024*1024); let mut enc=session(&b);
        let pts=Timestamp::new(-7,TimeBase::new(1,25).unwrap());
        let f=frame(&b,Epoch(1),Some(pts),"h264");
        assert!(matches!(enc.submit(&f).unwrap(),SubmitStatus::Accepted));
        assert!(matches!(enc.submit(&f).unwrap(),SubmitStatus::NeedOutput));
        enc.finish().unwrap();
        let PullOutcome::Item(p)=enc.receive().unwrap() else {panic!("missing packet")};
        assert_eq!((p.pts(),p.duration(),p.epoch()),(f.pts(),f.duration(),Epoch(1)));
        assert!(p.flags().key && !p.payload().is_empty());
        assert!(matches!(enc.receive().unwrap(),PullOutcome::Eof));
        assert!(enc.submit(&f).is_err());
        enc.discard(Epoch(2)).unwrap();
        let f2=frame(&b,Epoch(2),None,"h264");
        enc.submit(&f2).unwrap();
        let PullOutcome::Item(p2)=enc.receive().unwrap() else {panic!("missing reset packet")};
        assert_eq!((p2.epoch(),p2.pts(),p2.duration()),(Epoch(2),None,None));
        assert_eq!(p.payload().as_slice(),p2.payload().as_slice());
        enc.submit(&f2).unwrap();
        enc.discard(Epoch(3)).unwrap();
        assert!(matches!(enc.receive().unwrap(),PullOutcome::NeedInput));
    }
    #[test] fn rejects_unrepresentable_frame_color_clock_and_quota() {
        let b=MemoryBudget::new(8*1024*1024); let mut enc=session(&b);
        assert_eq!(enc.submit(&frame(&b,Epoch(1),None,"mjpeg")).unwrap_err().kind,ErrorKind::Unsupported);
        assert_eq!(enc.submit(&frame(&b,Epoch(1),Some(Timestamp::new(0,TimeBase::new(1,30).unwrap())),"h264")).unwrap_err().kind,ErrorKind::Unsupported);
        let tiny=MemoryBudget::new(1); let mut enc=session(&tiny);
        assert_eq!(enc.submit(&frame(&b,Epoch(1),None,"h264")).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert!(matches!(enc.receive().unwrap(),PullOutcome::NeedInput));
    }
}
