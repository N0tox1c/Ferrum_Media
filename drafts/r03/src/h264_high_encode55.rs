//! Finite H.264 High CABAC sequence, one persistent Rust encoder,
//! 8-bit CPU I420, closed GOP 8, one reference, CABAC + enabled 8x8 transform, fixed QP 18, no B frames.
//! PTS/DTS/duration use the caller's contiguous 25 fps sample clock. The
//! pinned backend emits no VUI (no bitstream timing or color declaration).
use crate::video::{copy_tight,VideoShape};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,EncodeFactory,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use rusty_h264::{Encoder,EncoderConfig,EncodeError,YuvPlanes,Profile};

pub const MAX_FRAMES:usize=32;
pub const GOP:usize=8;
const MAX_PACKET:usize=2*1024*1024;
fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn internal(m:&'static str)->MediaError{MediaError::new(ErrorKind::Internal,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn clock()->TimeBase{TimeBase::new(1,25).expect("fixed positive clock")}
fn profile(s:VideoShape)->bool{
    s.format==PixelId::Yuv420p8&&(16..=320).contains(&s.width)&&(16..=240).contains(&s.height)
        &&s.width%16==0&&s.height%16==0
}
fn shape_for(c:&OpenConfig)->Option<VideoShape>{
    let s=c.stream();
    if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||
       s.codec_name()!="h264"||s.time_base()!=Some(clock())||s.extradata().is_some()||s.codec_tag().is_some()||
       !s.metadata().is_empty()||!s.side_data().is_empty(){return None}
    let p=s.params()?;if p.coding!=(CodingHints{profile:Some(ProfileId::Named("high-cabac-gop8".into())),..Default::default()}){return None}
    let MediaParams::Video(v)=&p.media else{return None};
    if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
    let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
    profile(shape).then_some(shape)
}
fn config(s:VideoShape)->EncoderConfig{
    let mut c=EncoderConfig::baseline(s.width as usize,s.height as usize);
    c.profile=Profile::High;c.cabac=true;c.transform_8x8=true;c.qp=18;c.i_qp_offset=0;c.bitrate=0;c.framerate=25.0;c.gop_size=GOP as u32;c.min_keyint=GOP as u32;c.aq_strength=0.0;
    c
}
fn capacity(s:VideoShape)->Result<usize>{Ok((2*s.bytes()?+4096).min(MAX_PACKET))}
fn preflight(s:VideoShape,b:&MemoryBudget)->Result<()> {
    // The pinned codec's model is advisory; the profile also bounds total
    // frames, geometry, reference count, lookahead and coded output extent.
    // The shared budget charges actual immutable output payloads, not the
    // dependency's internal allocator.
    let model=config(s).memory_estimate().total;
    let need=model.checked_mul(3).and_then(|n|n.checked_add(s.bytes().ok()?))
        .and_then(|n|n.checked_add(2*capacity(s).ok()?)).ok_or_else(||limit("H.264 sequence quota overflow"))?;
    if need>b.limit().saturating_sub(b.used()){return Err(limit("H.264 sequence scratch/output budget preflight"))}
    Ok(())
}
fn context(s:VideoShape,b:&MemoryBudget)->Result<Encoder>{
    if !profile(s){return Err(unsupported("H.264 sequence geometry outside profile"))}
    preflight(s,b)?;
    Encoder::new(config(s)).map_err(|_|internal("H.264 sequence backend rejected bounded config"))
}

/// Inspect a generated NAL's beginning with bounded RBSP bit access. Used to
/// reject unexpected slice type/number instead of labelling every non-IDR
/// packet as P by assumption.
struct Bits<'a>{bytes:&'a [u8],offset:usize,bits:u8,byte:u8,zeros:u8}
impl<'a> Bits<'a>{
    fn new(bytes:&'a[u8])->Self{Self{bytes,offset:0,bits:0,byte:0,zeros:0}}
    fn bit(&mut self)->Result<u32>{
        if self.bits==0{
            // EBSP → RBSP: an emulation-prevention byte after two zero
            // bytes is consumed only if followed by a legal escaped byte.
            let mut v=*self.bytes.get(self.offset).ok_or_else(||internal("truncated H.264 NAL syntax"))?;
            self.offset+=1;
            if self.zeros==2&&v==3{
                v=*self.bytes.get(self.offset).ok_or_else(||internal("truncated H.264 emulation prevention"))?;
                if v>3{return Err(internal("invalid H.264 emulation prevention"))}
                self.offset+=1;self.zeros=0;
            }
            self.zeros=if v==0{self.zeros.saturating_add(1).min(2)}else{0};
            self.byte=v;self.bits=8;
        }
        self.bits-=1;Ok(u32::from((self.byte>>self.bits)&1))
    }
    fn read(&mut self,n:u8)->Result<u32>{
        let mut v=0;for _ in 0..n{v=(v<<1)|self.bit()?;}Ok(v)
    }
    fn ue(&mut self)->Result<u32>{
        let mut z=0;while self.bit()?==0{z+=1;if z>16{return Err(internal("H.264 slice prefix exceeds bound"))}}
        Ok((1u32<<z)-1+self.read(z)?)
    }
}
fn validate_output(bytes:&[u8],index:usize)->Result<bool>{
    let want_key=index%GOP==0;
    let mut at=0usize;let mut sps=false;let mut pps=false;let mut vcl=false;
    while at<bytes.len(){
        let start=if bytes[at..].starts_with(&[0,0,0,1]){4}else if bytes[at..].starts_with(&[0,0,1]){3}else{return Err(internal("H.264 sequence Annex-B alignment"))};
        let off=at+start;let header=*bytes.get(off).ok_or_else(||internal("H.264 sequence missing NAL header"))?;
        let mut end=bytes[off+1..].windows(3).position(|w|w==[0,0,1]).map_or(bytes.len(),|i|off+1+i);
        if end!=bytes.len(){while end>off+1&&bytes[end-1]==0{end-=1}}
        let body=&bytes[off+1..end];
        if body.is_empty()||header&128!=0||header&96==0||vcl{return Err(internal("H.264 sequence invalid NAL body/order"))}
        match header&31{
            7 if want_key&&!sps&&!pps=>{
                if body.len()<3||body[0]!=100{return Err(internal("H.264 sequence not High profile"))}
                sps=true;
            },
            8 if want_key&&sps&&!pps=>{let mut b=Bits::new(body);if b.ue()?!=0||b.ue()?!=0||b.read(1)?!=1{return Err(internal("H.264 High PPS CABAC mismatch"))}pps=true;},
            5 if want_key&&sps&&pps=>{
                let mut b=Bits::new(body);
                if b.ue()?!=0||!matches!(b.ue()?,2|7)||b.ue()?!=0||b.read(4)?!=0||b.ue()?!=0||b.read(8)?!=0{
                    return Err(internal("H.264 sequence unexpected IDR slice header"))
                }
                vcl=true;
            },
            1 if !want_key&&!sps&&!pps=>{
                let mut b=Bits::new(body);let offset=(index%GOP)as u32;
                if b.ue()?!=0||!matches!(b.ue()?,0|5)||b.ue()?!=0||b.read(4)?!=offset||b.read(8)?!=2*offset{
                    return Err(internal("H.264 sequence unexpected P slice header"))
                }
                vcl=true;
            },
            _=>return Err(internal("H.264 sequence unexpected NAL type/cadence")),
        }
        at=end;
    }
    if !vcl||sps!=want_key||pps!=want_key{return Err(internal("H.264 sequence incomplete AU"))}
    Ok(want_key)
}
struct Native(MemoryBudget);
struct Session{
    shape:VideoShape,budget:MemoryBudget,enc:Encoder,pending:Option<Packet>,
    origin:Option<(StreamId,Epoch,i64)>,sent:usize,ended:bool,failed:bool,
}
impl Session{
    fn new(shape:VideoShape,budget:MemoryBudget)->Result<Self>{
        Ok(Self{shape,enc:context(shape,&budget)?,budget,pending:None,origin:None,sent:0,ended:false,failed:false})
    }
}
impl EncodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{
        Ok(Box::new(Session::new(shape_for(c).ok_or_else(||unsupported("unsupported H.264 sequence configuration"))?,self.0.clone())?))
    }
}
impl CodecBackend<Frame,Packet> for Session{
    fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
        if self.failed||self.ended{return Err(state("H.264 sequence sealed or failed"))}
        if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
        if self.sent>=MAX_FRAMES{return Err(limit("H.264 sequence frame cap"))}
        let Frame::Video(v)=f else{return Err(unsupported("H.264 sequence requires CPU video"))};
        if v.presentation().is_some()||v.desc().color!=crate::h264_encode09::color()||
           !f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){
            return Err(unsupported("H.264 sequence cannot signal frame attributes"))
        }
        let pts=f.pts().ok_or_else(||unsupported("H.264 sequence requires known PTS"))?;
        if pts.base()!=clock()||f.duration()!=Some(Timestamp::new(1,clock())){
            return Err(unsupported("H.264 sequence requires exact 25fps packet clock"))
        }
        let identity=self.origin.unwrap_or((f.stream(),f.epoch(),pts.ticks()));
        let wanted=identity.2.checked_add(self.sent as i64).ok_or_else(||limit("H.264 sequence PTS overflow"))?;
        if identity.0!=f.stream()||identity.1!=f.epoch()||pts.ticks()!=wanted{
            return Err(unsupported("H.264 sequence timestamp/identity discontinuity requires reset"))
        }
        wanted.checked_add(1).ok_or_else(||limit("H.264 sequence duration endpoint overflow"))?;
        preflight(self.shape,&self.budget)?;
        let raw=copy_tight(v,self.shape)?;
        let (w,h)=(self.shape.width as usize,self.shape.height as usize);
        let (y,uv)=raw.split_at(w*h);let(u,v)=uv.split_at(w*h/4);
        let view=YuvPlanes::tight(w,h,y,u,v).ok_or_else(||internal("H.264 sequence tight plane mismatch"))?;
        let cap=capacity(self.shape)?;
        let mut bytes=Vec::new();bytes.try_reserve_exact(cap).map_err(|_|limit("H.264 sequence output scratch allocation"))?;
        bytes.resize(cap,0);
        // From here the dependency's reference state can advance. On any
        // subsequent failure poison this epoch rather than re-submit.
        self.failed=true;
        let got=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.enc.encode_into(&view,&mut bytes)))
            .map_err(|_|internal("H.264 sequence encode panic"))?.map_err(|e|match e{
                EncodeError::BufferTooSmall{..}=>limit("H.264 sequence coded packet bound"),
                _=>internal("H.264 sequence backend encode failed"),
            })?;
        if got==0||got>cap{return Err(internal("H.264 sequence backend invalid output extent"))}
        bytes.truncate(got);
        let key=validate_output(&bytes,self.sent)?;
        let packet=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&bytes)?,
            PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(Timestamp::new(1,clock())),
              flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
        self.pending=Some(packet);self.origin=Some(identity);self.sent+=1;self.failed=false;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{
        if self.failed{return Err(state("H.264 sequence failed; reset required"))}
        Ok(match self.pending.take(){Some(p)=>PullOutcome::Item(p),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})
    }
    fn finish(&mut self)->Result<()>{
        if self.ended||self.failed{return Err(state("H.264 sequence sealed or failed"))}
        self.failed=true;
        let tail=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.enc.try_flush()))
            .map_err(|_|internal("H.264 sequence flush panic"))?.map_err(|_|internal("H.264 sequence flush failed"))?;
        if !tail.is_empty(){return Err(internal("H.264 sequence unexpected delayed output"))}
        self.ended=true;self.failed=false;Ok(())
    }
    fn discard(&mut self,_:Epoch)->Result<()>{
        self.pending=None;
        self.enc=context(self.shape,&self.budget)?;
        self.origin=None;self.sent=0;self.ended=false;self.failed=false;Ok(())
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new("rusty_h264.h264.high-cabac-gop8.encode".into(),"h264".into(),vec![],MediaKind::Video,Operation::Encode,
        Provider::NativeRust,"0.17.4".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;
    Ok(())
}
fn fixture_config(s:VideoShape,rate:Option<FrameRate>)->Result<OpenConfig>{
    use fm_core::params::{CodecParams,CodedSize,VideoParams};
    use fm_core::provider::BackendPolicy;
    use fm_core::stream::StreamOptions;
    OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"h264",StreamOptions{
        time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{
            coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:rate}),coding:CodingHints{profile:Some(ProfileId::Named("high-cabac-gop8".into())),..Default::default()}}),..Default::default()})?,
            Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)
}
/// Concatenated complete AUs, qualified through the real catalog. Timing and
/// packet flags are checked before concatenation. No container/timing track.
pub fn fixture_encode(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
    use fm_core::codec::{Encoder,PushOutcome};
    use fm_core::provider::Instance;
    let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};
    if !profile(s)||!(1..=MAX_FRAMES).contains(&count){return Err(unsupported("H.264 sequence fixture shape/count"))}
    let extent=s.bytes()?;
    if extent.checked_mul(count)!=Some(input.len()){return Err(unsupported("H.264 sequence fixture raw extent"))}
    let budget=MemoryBudget::new(16*1024*1024);
    let cat=crate::catalog(&budget)?;let c=fixture_config(s,FrameRate::new(25,1).ok())?;
    let selected=cat.select(&c)?;if selected.capability().id()!="rusty_h264.h264.high-cabac-gop8.encode"{return Err(internal("wrong High encoder"))}let Instance::Encode(mut enc)=selected.open()?.instance else{return Err(internal("H.264 sequence encoder missing"))};
    let mut out=Vec::new();
    for (i,pixels) in input.chunks_exact(extent).enumerate(){
        let pts=Timestamp::new(i as i64-7,clock());
        let f=crate::video::canonical_frame(s,"h264",StreamId(0),Epoch(0),Some(pts),Some(Timestamp::new(1,clock())),
            SharedBytes::copy_from_slice(&budget,pixels)?)?;
        if !matches!(enc.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(internal("H.264 sequence input unexpectedly blocked"))}
        let PullOutcome::Item(p)=enc.pull()? else{return Err(internal("H.264 sequence missing immediate AU"))};
        if p.pts()!=Some(pts)||p.dts()!=Some(pts)||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().key!=(i%GOP==0){
            return Err(internal("H.264 sequence packet timing/flags mismatch"))
        }
        if out.len().checked_add(p.payload().len()).map_or(true,|n|n>MAX_FRAMES*MAX_PACKET){return Err(limit("H.264 sequence output extent cap"))}
        out.try_reserve(p.payload().len()).map_err(|_|limit("H.264 sequence fixture output allocation"))?;
        out.extend_from_slice(p.payload().as_slice());
        if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(internal("H.264 sequence unexpected output count"))}
    }
    enc.finish()?;
    if !matches!(enc.pull()?,PullOutcome::Eof){return Err(internal("H.264 sequence unexpected flush data"))}
    Ok(out)
}
#[cfg(test)]
mod tests{
    use super::*;
    fn shape()->VideoShape{VideoShape{width:32,height:32,format:PixelId::Yuv420p8}}
    fn frame(b:&MemoryBudget,e:Epoch,t:i64)->Frame{
        let s=shape();
        let data=vec![128;s.bytes().unwrap()];
        crate::video::canonical_frame(s,"h264",StreamId(0),e,Some(Timestamp::new(t,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(b,&data).unwrap()).unwrap()
    }
    #[test]fn registry_profile_split(){
        let yes=fixture_config(shape(),FrameRate::new(25,1).ok()).unwrap();
        assert!(shape_for(&yes).is_some());
        assert!(shape_for(&fixture_config(shape(),None).unwrap()).is_none());
        assert!(shape_for(&fixture_config(shape(),FrameRate::new(30,1).ok()).unwrap()).is_none());
        let opts=fm_core::options::Schema::new("rusty_h264.h264.high-cabac-gop8.encode",1,&[]).unwrap().resolve(&[]).unwrap();
        assert!(shape_for(&yes.with_options(opts)).is_none());
        assert!(!profile(VideoShape{width:34,..shape()}));
        assert!(!profile(VideoShape{height:256,..shape()}));
    }
    #[test]fn real_p_packets_backpressure_exact_clock_and_reset(){
        let b=MemoryBudget::new(16*1024*1024);let mut s=Session::new(shape(),b.clone()).unwrap();
        for i in 0..10{
            let f=frame(&b,Epoch(1),i as i64-3);
            assert!(matches!(s.submit(&f).unwrap(),SubmitStatus::Accepted));
            assert!(matches!(s.submit(&f).unwrap(),SubmitStatus::NeedOutput));
            let PullOutcome::Item(p)=s.receive().unwrap()else{panic!("missing packet")};
            assert_eq!(p.flags().key,i%GOP==0);assert_eq!(p.pts(),p.dts());assert_eq!(p.pts(),f.pts());
            assert_eq!(p.duration(),f.duration());assert_eq!(validate_output(p.payload().as_slice(),i).unwrap(),p.flags().key);
        }
        s.submit(&frame(&b,Epoch(1),7)).unwrap();s.finish().unwrap();
        let PullOutcome::Item(p)=s.receive().unwrap()else{panic!("missing pending drain packet")};
        assert_eq!(p.pts().unwrap().ticks(),7);assert!(!p.flags().key);
        assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
        assert!(s.submit(&frame(&b,Epoch(1),8)).is_err());
        s.discard(Epoch(2)).unwrap();s.submit(&frame(&b,Epoch(2),99)).unwrap();
        let PullOutcome::Item(p)=s.receive().unwrap()else{panic!("missing reset IDR")};
        assert!(p.flags().key);assert_eq!(p.epoch(),Epoch(2));assert_eq!(p.pts().unwrap().ticks(),99);
        s.submit(&frame(&b,Epoch(2),100)).unwrap();s.discard(Epoch(3)).unwrap();
        assert!(matches!(s.receive().unwrap(),PullOutcome::NeedInput));
    }
    #[test]fn caps_and_nonconsumption_before_backend(){
        let b=MemoryBudget::new(16*1024*1024);
        assert!(matches!(Session::new(shape(),MemoryBudget::new(1)),Err(e) if e.kind==ErrorKind::ResourceLimit));
        let mut s=Session::new(shape(),b.clone()).unwrap();
        assert!(s.submit(&frame(&b,Epoch(1),i64::MAX)).is_err());
        for i in 0..MAX_FRAMES{
            s.submit(&frame(&b,Epoch(1),i as i64)).unwrap();
            assert!(matches!(s.receive().unwrap(),PullOutcome::Item(_)));
            if i==0{assert!(s.submit(&frame(&b,Epoch(1),2)).is_err());assert_eq!(s.sent,1);assert!(!s.failed);}
        }
        assert_eq!(s.submit(&frame(&b,Epoch(1),MAX_FRAMES as i64)).unwrap_err().kind,ErrorKind::ResourceLimit);
        s.finish().unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
    }
    #[test]fn empty_finish_and_fixture(){
        let b=MemoryBudget::new(16*1024*1024);let mut s=Session::new(shape(),b.clone()).unwrap();
        s.finish().unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
        s.discard(Epoch(2)).unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::NeedInput));
        let data=vec![128;shape().bytes().unwrap()*3];
        let out=fixture_encode(32,32,3,&data).unwrap();assert!(!out.is_empty());
        assert!(fixture_encode(32,32,2,&data).is_err());assert!(fixture_encode(34,32,3,&data).is_err());
    }
}
