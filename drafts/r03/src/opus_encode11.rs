//! Fixed Opus CELT encoding profile: 48 kHz mono/stereo F32LE,
//! exact 960-sample submissions; 192 kbit/s/channel CBR, restricted low delay.
//! Packet clock starts 120 samples before first input PTS (explicitly marked SkipSamplesV1); drain one 960-sample zero frame with 840 trailing samples marked. The caller must
//! account for priming in a container; no hidden trim or partial-frame padding.
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketAnnotations,PacketFlags,PacketHeader,SideData};
use fm_core::side_semantics::{SkipReason,SkipSamplesV1,SKIP_SAMPLES_V1};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,EncodeFactory,Direction,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use fm_core::{Epoch,ErrorKind,Frame,MediaError,MemoryBudget,Packet,Result,SharedBytes,StreamId,TimeBase,Timestamp};
use opus_rs::{OpusEncoder,Application,Bandwidth};

pub const BLOCK:usize=960;
pub const PRIMING:i64=120;
pub const TRAILING:i64=840;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn overflow()->MediaError{MediaError::new(ErrorKind::Overflow,"Opus CELT sample clock overflow")}
#[derive(Clone,Copy)]
struct Config{rate:u32,ch:u16,base:TimeBase}
impl Config{
    fn new(rate:u32,ch:u16)->Option<Self>{
        if !matches!(rate,48000)||!matches!(ch,1|2){return None}
        Some(Self{rate,ch,base:TimeBase::new(1,rate).ok()?})
    }
    fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
    fn probe(c:&OpenConfig)->Option<Self>{
        let s=c.stream();
        if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Audio||
           s.codec_name()!="opus"||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
        let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
        let cfg=Self::new(a.sample_rate_hz?,a.channels?)?;
        if p.coding!=Default::default()||a.sample_id!=Some(SampleId::F32Le)||a.packing!=Some(SamplePacking::Interleaved)||
            s.time_base()!=Some(cfg.base)||s.extradata().is_some(){return None}
        Some(cfg)
    }
    fn backend(self)->Result<OpusEncoder>{
        let mut e=OpusEncoder::new(self.rate as i32,usize::from(self.ch),Application::RestrictedLowDelay).map_err(|_|no("Opus setup rejected"))?;
        e.set_bandwidth(Bandwidth::Fullband);e.bitrate_bps=192000*i32::from(self.ch);e.use_cbr=true;
        if e.lookahead()!=PRIMING as usize{return Err(state("Opus backend delay mismatch"))}
        Ok(e)
    }
}
struct Session{
    c:Config,e:OpusEncoder,budget:MemoryBudget,out:Option<Packet>,drain:bool,failed:bool,
    next_input:Option<i64>,origin:Option<(StreamId,Epoch,i64)>,coded_blocks:i64,tail_emitted:bool,
}
impl Session{
    fn new(c:Config,budget:MemoryBudget)->Result<Self>{Ok(Self{c,e:c.backend()?,budget,out:None,drain:false,failed:false,next_input:None,origin:None,coded_blocks:0,tail_emitted:false})}
    fn packet(&self,data:&[u8],pts:i64,tail:bool)->Result<Packet>{
        if data.len()!=480*usize::from(self.c.ch)||data[0]!=(0xf8|((self.c.ch as u8-1)<<2)){return Err(bad("Opus fullband code0 CBR packet mismatch"))}
        let (stream,epoch,_)=self.origin.ok_or_else(||state("Opus origin absent"))?;
        let t=Timestamp::new(pts,self.c.base);
        let mut annotations=PacketAnnotations::default();
        if self.coded_blocks==0||tail{
            let skip=SkipSamplesV1{leading:if tail{0}else{PRIMING as u64},trailing:if tail{TRAILING as u64}else{0},
                leading_reason:if tail{SkipReason::UNSPECIFIED}else{SkipReason::ENCODER_DELAY},
                trailing_reason:if tail{SkipReason::ENCODER_PADDING}else{SkipReason::UNSPECIFIED}};
            annotations.push_side(SideData{kind:SKIP_SAMPLES_V1,data:SharedBytes::copy_from_slice(&self.budget,&skip.to_payload())?})?;
        }
        Packet::new(stream,epoch,SharedBytes::copy_from_slice(&self.budget,data)?,
            PacketHeader{pts:Some(t),dts:Some(t),duration:Some(Timestamp::new(BLOCK as i64,self.c.base)),flags:PacketFlags::default(),..Default::default()},annotations)
    }
    fn preflight(&self)->Result<()> {
        if 480*usize::from(self.c.ch)+18>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit("Opus coded payload budget"))}Ok(())
    }
}
impl CodecBackend<Frame,Packet> for Session{
    fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
        if self.drain||self.failed{return Err(state("Opus encoder closed; requires reset"))}
        if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
        let Frame::Audio(a)=frame else{return Err(no("Opus encoder requires host audio"))};
        let d=a.desc();let c=self.c;
        if d.rate!=c.rate||d.samples_per_channel!=BLOCK||a.format()!=SampleId::F32Le||
           d.packing!=PcmLayout::Interleaved||d.channels.positions()!=c.layout().positions()||
           a.bytes().len()!=4*BLOCK*usize::from(c.ch)||!frame.annotations().metadata().is_empty()||
           !frame.annotations().side_data().is_empty(){return Err(no("Opus source frame geometry or metadata mismatch"))}
        let pts=frame.pts().ok_or_else(||no("Opus requires known input PTS"))?;
        if pts.base()!=c.base||frame.duration()!=Some(Timestamp::new(BLOCK as i64,c.base))||
           self.next_input.is_some_and(|t|t!=pts.ticks())||
           self.origin.is_some_and(|(s,e,_)|s!=frame.stream()||e!=frame.epoch()){
            return Err(bad("Opus clock/stream/epoch continuity requires reset"))
        }
        let next=pts.ticks().checked_add(BLOCK as i64).ok_or_else(overflow)?;
        let coded_pts=pts.ticks().checked_sub(PRIMING).ok_or_else(overflow)?;
        next.checked_add(TRAILING).ok_or_else(overflow)?;
        // Reserve representability of the final drain packet before backend mutation.
        let blocks=self.coded_blocks.checked_add(1).ok_or_else(overflow)?;
        self.preflight()?;
        let mut pcm=[0f32;2*BLOCK];
        let n=BLOCK*usize::from(c.ch);
        for (f,b) in pcm[..n].iter_mut().zip(a.bytes().chunks_exact(4)){
            *f=f32::from_le_bytes(b.try_into().map_err(|_|bad("Opus PCM alignment"))?);
            if !f.is_finite()||f.abs()>1.0{return Err(bad("Opus F32 PCM must be finite and normalized"))}
        }
        self.failed=true;
        let mut coded=[0u8;960];
        let got=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.e.encode(&pcm[..n],BLOCK,&mut coded[..480*usize::from(c.ch)])))
            .map_err(|_|bad("Opus encoder backend failure"))?.map_err(|_|bad("Opus encoder rejected PCM"))?;
        let data=coded.get(..got).ok_or_else(||bad("Opus backend extent"))?;
        if self.origin.is_none(){self.origin=Some((frame.stream(),frame.epoch(),pts.ticks()))}
        self.out=Some(self.packet(data,coded_pts,false)?);self.coded_blocks=blocks;self.next_input=Some(next);self.failed=false;
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{
        if self.failed{return Err(state("Opus encoder failed; requires reset"))}
        if let Some(p)=self.out.take(){return Ok(PullOutcome::Item(p))}
        if !self.drain{return Ok(PullOutcome::NeedInput)}
        if self.tail_emitted||self.origin.is_none(){return Ok(PullOutcome::Eof)}
        self.preflight()?;
        let pts=self.next_input.ok_or_else(||state("Opus next clock absent"))?.checked_sub(PRIMING).ok_or_else(overflow)?;
        self.failed=true;
        let mut coded=[0u8;960];
        let silence=[0f32;2*BLOCK];
        let ch=usize::from(self.c.ch);
        let got=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.e.encode(&silence[..ch*BLOCK],BLOCK,&mut coded[..480*ch])))
            .map_err(|_|bad("Opus encoder tail backend failure"))?.map_err(|_|bad("Opus encoder tail rejected"))?;
        let data=coded.get(..got).ok_or_else(||bad("Opus backend tail extent"))?;
        let p=self.packet(data,pts,true)?;self.tail_emitted=true;self.failed=false;Ok(PullOutcome::Item(p))
    }
    fn finish(&mut self)->Result<()>{if self.failed{return Err(state("Opus encoder failed; requires reset"))}self.drain=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.c,self.budget.clone())?;Ok(())}
}
struct Native(MemoryBudget);
impl EncodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Config::probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{
        Ok(Box::new(Session::new(Config::probe(c).ok_or_else(||no("unsupported Opus CELT encode configuration"))?,self.0.clone())?))
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new("rust.opus-rs.opus.encode".into(),"opus".into(),vec![],MediaKind::Audio,Operation::Encode,
        Provider::NativeRust,"0.1.42".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())
}

/// Qualification helper: actual guarded registry, coded records including trim.
/// Header u32 BE count of config bytes (zero), then records:
/// i64 BE PTS, u32 BE duration, u32 BE leading, u32 BE trailing, u32 BE extent, data.
pub fn fixture_encode(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
    use fm_core::codec::{Encoder,PushOutcome};
    use fm_core::provider::{BackendPolicy,Instance};
    use fm_core::stream::StreamOptions;
    use fm_core::side_semantics::{inspect_skip_samples_v1,SkipLookup};
    let c=Config::new(rate,channels).ok_or_else(||no("Opus fixture shape"))?;
    let block_bytes=BLOCK*usize::from(channels)*4;
    if input.is_empty()||input.len()>16*1024*1024||input.len()%block_bytes!=0{return Err(bad("Opus fixture requires whole 960-sample blocks"))}
    let budget=MemoryBudget::new(8*1024*1024);
    let s=fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"opus",StreamOptions{
        time_base:Some(c.base),
        params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(channels),
            sample_id:Some(SampleId::F32Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?;
    let cfg=OpenConfig::new(s,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)?;
    let registry=crate::catalog(&budget)?;
    let Instance::Encode(mut enc)=registry.select(&cfg)?.open()?.instance else{return Err(state("Opus fixture missing encoder"))};
    let mut out=0u32.to_be_bytes().to_vec();
    let mut expected=pts.checked_sub(PRIMING).ok_or_else(overflow)?;let mut first=true;
    let mut append=|p:Packet,tail:bool|->Result<()>{
        if p.pts()!=Some(Timestamp::new(expected,c.base))||p.dts()!=p.pts()||
           p.duration()!=Some(Timestamp::new(BLOCK as i64,c.base))||p.flags().corrupt||p.flags().discard{return Err(state("Opus fixture packet timing"))}
        let (lead,trail)=match (first,tail,inspect_skip_samples_v1(p.side_data())){
            (true,false,SkipLookup::Present{value,..}) if value.leading==PRIMING as u64&&value.trailing==0&&value.leading_reason==SkipReason::ENCODER_DELAY=>(value.leading as u32,0),
            (false,true,SkipLookup::Present{value,..}) if value.trailing==TRAILING as u64&&value.leading==0&&value.trailing_reason==SkipReason::ENCODER_PADDING=>(0,value.trailing as u32),
            (false,false,SkipLookup::Absent)=>(0,0),
            _=>return Err(state("Opus trim metadata mismatch")),
        };
        first=false;expected=expected.checked_add(BLOCK as i64).ok_or_else(overflow)?;
        let data=p.payload().as_slice();out.extend_from_slice(&p.pts().ok_or_else(||state("Opus missing PTS"))?.ticks().to_be_bytes());
        out.extend_from_slice(&(BLOCK as u32).to_be_bytes());out.extend_from_slice(&lead.to_be_bytes());out.extend_from_slice(&trail.to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());out.extend_from_slice(data);Ok(())
    };
    for (i,b) in input.chunks_exact(block_bytes).enumerate(){
        let t=pts.checked_add((i*BLOCK) as i64).ok_or_else(overflow)?;
        let f=Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(t,c.base)),
            AudioDesc{rate,channels:c.layout(),samples_per_channel:BLOCK,packing:PcmLayout::Interleaved},SampleId::F32Le,
            SharedBytes::copy_from_slice(&budget,b)?,FrameAnnotations::new(Some(Timestamp::new(BLOCK as i64,c.base)),Default::default())?)?);
        if !matches!(enc.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state("Opus fixture input rejected"))}
        let PullOutcome::Item(p)=enc.pull()? else{return Err(state("Opus fixture output missing"))};append(p,false)?;
        if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("Opus unexpected extra packet"))}
    }
    enc.finish()?;
    let PullOutcome::Item(p)=enc.pull()? else{return Err(state("Opus fixture missing tail"))};append(p,true)?;
    if !matches!(enc.pull()?,PullOutcome::Eof){return Err(state("Opus fixture missing EOF"))}
    Ok(out)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn config_and_delay(){
        assert_eq!(Config::new(48000,1).unwrap().backend().unwrap().lookahead(),120);
        assert!(Config::new(44100,1).is_none());assert!(Config::new(48000,3).is_none());
    }
    #[test]fn output_timing_trim_and_reject(){
        let data=vec![0u8;2*BLOCK*4];
        let output=fixture_encode(48000,1,-17,&data).unwrap();assert_eq!(&output[..4],&[0,0,0,0]);
        let mut p=4;let mut rows=vec![];
        while p<output.len(){let t=i64::from_be_bytes(output[p..p+8].try_into().unwrap());let mut v=[0u32;4];for (i,x) in v.iter_mut().enumerate(){*x=u32::from_be_bytes(output[p+8+4*i..p+12+4*i].try_into().unwrap())}rows.push((t,v));p+=24+v[3] as usize;}
        assert_eq!(p,output.len());assert_eq!(rows,[(-137,[960,120,0,480]),(823,[960,0,0,480]),(1783,[960,0,840,480])]);
        assert!(fixture_encode(48000,1,0,&data[1..]).is_err());
    }
    #[test]fn state_backpressure_reset_and_reject_before_mutation(){
        let c=Config::new(48000,1).unwrap();let b=MemoryBudget::new(32768);
        let mut s=Session::new(c,b.clone()).unwrap();
        let data=vec![0u8;BLOCK*4];
        let frame=|tick:i64,e:u64|Frame::Audio(AudioFrame::with_typed_annotations(StreamId(3),Epoch(e),
            Some(Timestamp::new(tick,c.base)),AudioDesc{rate:c.rate,channels:c.layout(),samples_per_channel:BLOCK,packing:PcmLayout::Interleaved},
            SampleId::F32Le,SharedBytes::copy_from_slice(&b,&data).unwrap(),FrameAnnotations::new(Some(Timestamp::new(BLOCK as i64,c.base)),Default::default()).unwrap()).unwrap());
        assert!(s.submit(&frame(i64::MAX-1000,1)).is_err());assert!(s.origin.is_none()&&!s.failed);
        let f=frame(-25,1);
        assert!(matches!(s.submit(&f).unwrap(),SubmitStatus::Accepted));
        assert!(matches!(s.submit(&f).unwrap(),SubmitStatus::NeedOutput));
        let PullOutcome::Item(p)=s.receive().unwrap() else{panic!("missing packet")};
        assert_eq!(p.pts().unwrap().ticks(),-145);assert!(s.submit(&f).is_err());assert!(!s.failed);
        assert!(matches!(s.submit(&frame(935,1)).unwrap(),SubmitStatus::Accepted));
        s.finish().unwrap();let PullOutcome::Item(q)=s.receive().unwrap() else{panic!("missing pending packet")};
        assert_eq!(q.pts().unwrap().ticks(),815);
        let PullOutcome::Item(tail)=s.receive().unwrap() else{panic!("missing tail")};assert_eq!(tail.pts().unwrap().ticks(),1775);
        assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));assert!(s.submit(&f).is_err());
        s.discard(Epoch(2)).unwrap();assert!(matches!(s.submit(&frame(-25,2)).unwrap(),SubmitStatus::Accepted));
        let PullOutcome::Item(repeated)=s.receive().unwrap() else{panic!("missing reset packet")};
        assert_eq!(p.payload().as_slice(),repeated.payload().as_slice());assert_eq!(repeated.epoch(),Epoch(2));
    }

}
