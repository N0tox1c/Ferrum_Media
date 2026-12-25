//! Fixed AAC-LC encoding profile: 7.35–96 kHz (13 standard AAC-LC sample clocks) mono/stereo F32LE,
//! exact 1024-sample submissions; 256 kbit/s/channel target, long windows.
//! Packet clock starts 1024 samples before first input PTS (one priming
//! frame, explicitly marked SkipSamplesV1); drain adds one trailing overlap packet. The caller must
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
use rust_motion_aacenc::AacEncoder;

pub const BLOCK:usize=1024;
pub const PRIMING:i64=1024;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn overflow()->MediaError{MediaError::new(ErrorKind::Overflow,"AAC-LC sample clock overflow")}
#[derive(Clone,Copy)]
struct Config{rate:u32,ch:u16,base:TimeBase}
impl Config{
    fn new(rate:u32,ch:u16)->Option<Self>{
        if !matches!(rate,7350|8000|11025|12000|16000|22050|24000|32000|44100|48000|64000|88200|96000)||!matches!(ch,1|2){return None}
        Some(Self{rate,ch,base:TimeBase::new(1,rate).ok()?})
    }
    fn asc(self)->[u8;2]{((2u16<<11)|((match self.rate{96000=>0,88200=>1,64000=>2,48000=>3,44100=>4,32000=>5,24000=>6,22050=>7,16000=>8,12000=>9,11025=>10,8000=>11,7350=>12,_=>unreachable!()})<<7)|(self.ch<<3)).to_be_bytes()}
    fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
    fn probe(c:&OpenConfig)->Option<Self>{
        let s=c.stream();
        if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Audio||
           s.codec_name()!="aac"||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
        let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
        let cfg=Self::new(a.sample_rate_hz?,a.channels?)?;
        if p.coding!=Default::default()||a.sample_id!=Some(SampleId::F32Le)||a.packing!=Some(SamplePacking::Interleaved)||
            s.time_base()!=Some(cfg.base)||s.extradata().is_some_and(|x|x.as_slice()!=cfg.asc()){return None}
        Some(cfg)
    }
    fn backend(self)->Result<AacEncoder>{
        let e=AacEncoder::new(self.rate,self.ch,256000*u32::from(self.ch)).map_err(|_|no("AAC encoder setup rejected"))?;
        if e.audio_specific_config()!=self.asc(){return Err(state("AAC encoder config mismatch"))}Ok(e)
    }
}
struct Session{
    c:Config,e:AacEncoder,budget:MemoryBudget,out:Option<Packet>,drain:bool,failed:bool,
    next_input:Option<i64>,origin:Option<(StreamId,Epoch,i64)>,coded_blocks:i64,tail_emitted:bool,
}
impl Session{
    fn new(c:Config,budget:MemoryBudget)->Result<Self>{Ok(Self{c,e:c.backend()?,budget,out:None,drain:false,failed:false,next_input:None,origin:None,coded_blocks:0,tail_emitted:false})}
    fn packet(&self,data:&[u8],pts:i64)->Result<Packet>{
        if data.is_empty()||data.len()>768*usize::from(self.c.ch){return Err(bad("AAC coded access unit extent"))}
        let (stream,epoch,_)=self.origin.ok_or_else(||state("AAC origin absent"))?;
        let t=Timestamp::new(pts,self.c.base);
        let mut annotations=PacketAnnotations::default();
        if self.coded_blocks==0{
            let skip=SkipSamplesV1{leading:PRIMING as u64,trailing:0,leading_reason:SkipReason::ENCODER_DELAY,trailing_reason:SkipReason::UNSPECIFIED};
            annotations.push_side(SideData{kind:SKIP_SAMPLES_V1,data:SharedBytes::copy_from_slice(&self.budget,&skip.to_payload())?})?;
        }
        Packet::new(stream,epoch,SharedBytes::copy_from_slice(&self.budget,data)?,
            PacketHeader{pts:Some(t),dts:Some(t),duration:Some(Timestamp::new(BLOCK as i64,self.c.base)),flags:PacketFlags{key:true,..Default::default()},..Default::default()},annotations)
    }
    fn preflight(&self)->Result<()> {
        if 768*usize::from(self.c.ch)+(if self.coded_blocks==0{18}else{0})>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit("AAC coded payload budget"))}Ok(())
    }
}
impl CodecBackend<Frame,Packet> for Session{
    fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
        if self.drain||self.failed{return Err(state("AAC encoder closed; requires reset"))}
        if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
        let Frame::Audio(a)=frame else{return Err(no("AAC encoder requires host audio"))};
        let d=a.desc();let c=self.c;
        if d.rate!=c.rate||d.samples_per_channel!=BLOCK||a.format()!=SampleId::F32Le||
           d.packing!=PcmLayout::Interleaved||d.channels.positions()!=c.layout().positions()||
           a.bytes().len()!=4*BLOCK*usize::from(c.ch)||!frame.annotations().metadata().is_empty()||
           !frame.annotations().side_data().is_empty(){return Err(no("AAC source frame geometry or metadata mismatch"))}
        let pts=frame.pts().ok_or_else(||no("AAC requires known input PTS"))?;
        if pts.base()!=c.base||frame.duration()!=Some(Timestamp::new(BLOCK as i64,c.base))||
           self.next_input.is_some_and(|t|t!=pts.ticks())||
           self.origin.is_some_and(|(s,e,_)|s!=frame.stream()||e!=frame.epoch()){
            return Err(bad("AAC clock/stream/epoch continuity requires reset"))
        }
        let next=pts.ticks().checked_add(BLOCK as i64).ok_or_else(overflow)?;
        let coded_pts=pts.ticks().checked_sub(PRIMING).ok_or_else(overflow)?;
        // A final overlap packet begins at the final submitted input PTS.
        let clock_inc=self.coded_blocks.checked_mul(BLOCK as i64).ok_or_else(overflow)?;
        let blocks=self.coded_blocks.checked_add(1).ok_or_else(overflow)?;
        self.preflight()?;
        let mut pcm=[0f32;2*BLOCK];
        let n=BLOCK*usize::from(c.ch);
        for (f,b) in pcm[..n].iter_mut().zip(a.bytes().chunks_exact(4)){
            *f=f32::from_le_bytes(b.try_into().map_err(|_|bad("AAC PCM alignment"))?);
            if !f.is_finite()||f.abs()>1.0{return Err(bad("AAC F32 PCM must be finite and normalized"))}
        }
        self.failed=true;
        let packets=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.e.encode_interleaved_f32(&pcm[..n])))
            .map_err(|_|bad("AAC encoder backend failure"))?.map_err(|_|bad("AAC encoder rejected PCM"))?;
        let [q]=packets.as_slice() else{return Err(state("AAC encoder did not produce exactly one access unit"))};
        if q.pts!=clock_inc||q.dts!=q.pts||q.duration!=BLOCK as i64||!q.is_keyframe{return Err(state("AAC backend packet metadata mismatch"))}
        if self.origin.is_none(){self.origin=Some((frame.stream(),frame.epoch(),pts.ticks()))}
        self.out=Some(self.packet(&q.data,coded_pts)?);self.coded_blocks=blocks;self.next_input=Some(next);self.failed=false;
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{
        if self.failed{return Err(state("AAC encoder failed; requires reset"))}
        if let Some(p)=self.out.take(){return Ok(PullOutcome::Item(p))}
        if !self.drain{return Ok(PullOutcome::NeedInput)}
        if self.tail_emitted||self.origin.is_none(){return Ok(PullOutcome::Eof)}
        self.preflight()?;
        let pts=self.next_input.ok_or_else(||state("AAC next clock absent"))?.checked_sub(PRIMING).ok_or_else(overflow)?;
        let clock=self.coded_blocks.checked_mul(BLOCK as i64).ok_or_else(overflow)?;
        self.failed=true;
        let packets=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.e.flush()))
            .map_err(|_|bad("AAC flush backend failure"))?.map_err(|_|bad("AAC flush rejected"))?;
        let [q]=packets.as_slice() else{return Err(state("AAC exactly one trailing overlap packet required"))};
        if q.pts!=clock||q.dts!=q.pts||q.duration!=BLOCK as i64||!q.is_keyframe{return Err(state("AAC backend tail metadata mismatch"))}
        let p=self.packet(&q.data,pts)?;self.tail_emitted=true;self.failed=false;Ok(PullOutcome::Item(p))
    }
    fn finish(&mut self)->Result<()>{if self.failed{return Err(state("AAC encoder failed; requires reset"))}self.drain=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.c,self.budget.clone())?;Ok(())}
}
struct Native(MemoryBudget);
impl EncodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Config::probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{
        Ok(Box::new(Session::new(Config::probe(c).ok_or_else(||no("unsupported AAC-LC encode configuration"))?,self.0.clone())?))
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new("rust.rust-motion.aac.encode".into(),"aac".into(),vec![],MediaKind::Audio,Operation::Encode,
        Provider::NativeRust,"1.3.0".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())
}

/// Qualification helper: exercise registry through one persistent encode session.
/// Returns u32 BE ASC extent, ASC bytes, then (i64 BE pts, u32 BE duration,
/// u32 BE coded length, payload) records, including final overlap packet.
pub fn fixture_encode(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
    use fm_core::codec::{Encoder,PushOutcome};
    use fm_core::provider::{BackendPolicy,Instance};
    use fm_core::stream::StreamOptions;
    let c=Config::new(rate,channels).ok_or_else(||no("AAC fixture shape"))?;
    let block_bytes=BLOCK*usize::from(channels)*4;
    if input.is_empty()||input.len()>16*1024*1024||input.len()%block_bytes!=0{return Err(bad("AAC fixture needs whole 1024-sample blocks"))}
    let budget=MemoryBudget::new(8*1024*1024);
    let s=fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"aac",StreamOptions{
        time_base:Some(c.base),extradata:Some(SharedBytes::copy_from_slice(&budget,&c.asc())?),
        params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(channels),
            sample_id:Some(SampleId::F32Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?;
    let cfg=OpenConfig::new(s,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)?;
    let registry=crate::catalog(&budget)?;
    let Instance::Encode(mut enc)=registry.select(&cfg)?.open()?.instance else{return Err(state("AAC fixture missing encoder"))};
    let mut out=Vec::new();out.extend_from_slice(&2u32.to_be_bytes());out.extend_from_slice(&c.asc());
    let mut expected=pts.checked_sub(PRIMING).ok_or_else(overflow)?;let mut first=true;
    let mut append=|p:Packet|->Result<()>{
        if p.pts()!=Some(Timestamp::new(expected,c.base))||p.dts()!=p.pts()||
           p.duration()!=Some(Timestamp::new(BLOCK as i64,c.base))||!p.flags().key{return Err(state("AAC fixture packet timing"))}
        use fm_core::side_semantics::{inspect_skip_samples_v1,SkipLookup};
        match (first,inspect_skip_samples_v1(p.side_data())){
            (true,SkipLookup::Present{value,..}) if value.leading==PRIMING as u64&&value.trailing==0&&value.leading_reason==SkipReason::ENCODER_DELAY=>{},
            (false,SkipLookup::Absent)=>{},
            _=>return Err(state("AAC priming metadata mismatch")),
        }
        // Fixture records are coded extent only; test explicit metadata above.
        first=false;
        expected=expected.checked_add(BLOCK as i64).ok_or_else(overflow)?;
        let data=p.payload().as_slice();out.extend_from_slice(&p.pts().ok_or_else(||state("AAC missing PTS"))?.ticks().to_be_bytes());
        out.extend_from_slice(&(BLOCK as u32).to_be_bytes());out.extend_from_slice(&(data.len() as u32).to_be_bytes());out.extend_from_slice(data);Ok(())
    };
    for (i,b) in input.chunks_exact(block_bytes).enumerate(){
        let t=pts.checked_add((i*BLOCK) as i64).ok_or_else(overflow)?;
        let f=Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(t,c.base)),
            AudioDesc{rate,channels:c.layout(),samples_per_channel:BLOCK,packing:PcmLayout::Interleaved},SampleId::F32Le,
            SharedBytes::copy_from_slice(&budget,b)?,FrameAnnotations::new(Some(Timestamp::new(BLOCK as i64,c.base)),Default::default())?)?);
        if !matches!(enc.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state("AAC fixture input rejected"))}
        let PullOutcome::Item(p)=enc.pull()? else{return Err(state("AAC fixture output missing"))};append(p)?;
        if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("AAC unexpected extra packet"))}
    }
    enc.finish()?;
    let PullOutcome::Item(p)=enc.pull()? else{return Err(state("AAC fixture missing tail"))};append(p)?;
    if !matches!(enc.pull()?,PullOutcome::Eof){return Err(state("AAC fixture missing EOF"))}
    Ok(out)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn config_and_sample_clock(){
        assert_eq!(Config::new(44100,2).unwrap().asc(),[0x12,0x10]);
        assert_eq!(Config::new(48000,1).unwrap().asc(),[0x11,0x88]);
        for (i,rate) in [96000,88200,64000,48000,44100,32000,24000,22050,16000,12000,11025,8000,7350].into_iter().enumerate(){let c=Config::new(rate,1).unwrap();assert_eq!(u16::from_be_bytes(c.asc()),(2<<11)|((i as u16)<<7)|(1<<3));assert!(c.backend().is_ok())}
        assert!(Config::new(8001,1).is_none());
        assert!(Config::new(48000,3).is_none());
    }
    #[test]fn full_blocks_prime_and_drain(){
        let mut data=vec![0u8;BLOCK*4*2];for (i,x) in data.chunks_exact_mut(4).enumerate(){x.copy_from_slice(&(0.4f32*((i as f32)*0.07).sin()).to_le_bytes())}
        let output=fixture_encode(48000,1,-17,&data).unwrap();assert_eq!(&output[..6],&[0,0,0,2,0x11,0x88]);
        let mut p=6;let mut ticks=vec![];while p<output.len(){ticks.push(i64::from_be_bytes(output[p..p+8].try_into().unwrap()));let n=u32::from_be_bytes(output[p+12..p+16].try_into().unwrap())as usize;p+=16+n;}
        assert_eq!(p,output.len());assert_eq!(ticks,[-1041,-17,1007]);
        assert!(fixture_encode(48000,1,0,&data[1..]).is_err());
        data[..4].copy_from_slice(&f32::NAN.to_le_bytes());assert!(fixture_encode(48000,1,0,&data).is_err());
    }
    #[test]fn state_backpressure_reset_and_reject_before_mutation(){
        let c=Config::new(48000,1).unwrap();let b=MemoryBudget::new(32768);
        let mut s=Session::new(c,b.clone()).unwrap();
        let data=vec![0u8;BLOCK*4];
        let frame=|tick:i64,e:u64|Frame::Audio(AudioFrame::with_typed_annotations(StreamId(3),Epoch(e),
            Some(Timestamp::new(tick,c.base)),AudioDesc{rate:c.rate,channels:c.layout(),samples_per_channel:BLOCK,packing:PcmLayout::Interleaved},
            SampleId::F32Le,SharedBytes::copy_from_slice(&b,&data).unwrap(),FrameAnnotations::new(Some(Timestamp::new(BLOCK as i64,c.base)),Default::default()).unwrap()).unwrap());
        let f=frame(-25,1);
        assert!(matches!(s.submit(&f).unwrap(),SubmitStatus::Accepted));
        assert!(matches!(s.submit(&f).unwrap(),SubmitStatus::NeedOutput));
        let PullOutcome::Item(p)=s.receive().unwrap() else{panic!("missing packet")};
        assert_eq!(p.pts().unwrap().ticks(),-1049);assert!(s.submit(&f).is_err());assert!(!s.failed);
        assert!(matches!(s.submit(&frame(999,1)).unwrap(),SubmitStatus::Accepted));
        s.finish().unwrap();let PullOutcome::Item(q)=s.receive().unwrap() else{panic!("missing pending packet")};
        assert_eq!(q.pts().unwrap().ticks(),-25);
        let PullOutcome::Item(tail)=s.receive().unwrap() else{panic!("missing tail")};assert_eq!(tail.pts().unwrap().ticks(),999);
        assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));assert!(s.submit(&f).is_err());
        s.discard(Epoch(2)).unwrap();assert!(matches!(s.submit(&frame(-25,2)).unwrap(),SubmitStatus::Accepted));
        let PullOutcome::Item(repeated)=s.receive().unwrap() else{panic!("missing reset packet")};
        assert_eq!(p.payload().as_slice(),repeated.payload().as_slice());assert_eq!(repeated.epoch(),Epoch(2));
    }

}
