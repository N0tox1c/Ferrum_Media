//! Finite MPEG-1 Layer III CBR encode profile; 32/44.1/48 kHz mono/stereo signed
//! packed PCM, 128 kb/s; no resampling, container muxing, or VBR.
//! The pinned independent Rust encoder supplies transform/quantization and
//! reservoir coding. Its leading Info tag is a muxer record, not audio;
//! after verifying it, expose priming and trailing trim as Ferrum side data.
use std::collections::VecDeque;
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketAnnotations,PacketHeader,SideData};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,Direction,EncodeFactory,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use fm_core::side_semantics::{SkipReason,SkipSamplesV1,SKIP_SAMPLES_V1};
use crate::mpeg_audio::{MpegAudioHeader,MpegVersion};

pub const RATE:u32=48000;
pub const MIN_SAMPLES:usize=1152;
pub const MAX_SAMPLES:usize=96000;
const SPF:usize=1152;
const BITRATE:u16=128;
const MAX_INPUT_BLOCK:usize=8192;
const MAX_FRAMES:usize=(MAX_SAMPLES+1057+SPF-1)/SPF;
fn frame_bytes(rate:u32)->usize { 144*usize::from(BITRATE)*1000/rate as usize }
fn frame_remainder(rate:u32)->usize { 144*usize::from(BITRATE)*1000%rate as usize }
fn padded(rate:u32,i:usize)->bool { let r=rate as usize;let rem=frame_remainder(rate);((i+1)*rem/r) != (i*rem/r) }
const LEADING:usize=1057; // backend ENCODER_DELAY=528 + DECODER_DELAY=529
const ADMISSION_QUOTA:usize=2*1024*1024; // conservative preflight only; not allocator accounting

fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn internal(m:&'static str)->MediaError{MediaError::new(ErrorKind::Internal,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("fixed positive sample clock")}
fn layout(ch:u16)->Option<ChannelLayout>{match ch{1=>Some(ChannelLayout::Mono),2=>Some(ChannelLayout::Stereo),_=>None}}
fn probe(c:&OpenConfig)->Option<(u32,u16)>{
    let s=c.stream();
    if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||
        s.kind()!=MediaKind::Audio||s.codec_name()!="mp3"||s.extradata().is_some()||
        s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
    let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
    let ch=a.channels?;let rate=a.sample_rate_hz?;
    if !matches!(rate,32000|44100|48000)||s.time_base()!=Some(clock(rate)){return None}
    if p.coding!=Default::default()||
       a.sample_id!=Some(SampleId::S16Le)||a.packing!=Some(SamplePacking::Interleaved){return None}
    layout(ch)?;Some((rate,ch))
}
fn backend()->rusty_mp3::Mp3Encoder{
    rusty_mp3::Mp3Encoder::new(rusty_mp3::Mp3EncoderConfig{bitrate_kbps:BITRATE.into(),vbr_quality:None})
}
fn checked_header(bytes:&[u8],rate:u32,ch:u16,padded:bool)->Result<MpegAudioHeader>{
    let h=MpegAudioHeader::parse(bytes)?;
    if h.version!=MpegVersion::Mpeg1||h.channels!=ch||h.sample_rate!=rate||
       h.bitrate_kbps!=BITRATE||h.has_crc||h.padding!=padded||h.frame_bytes!=frame_bytes(rate)+usize::from(padded)||
       bytes.len()!=frame_bytes(rate)+usize::from(padded)||h.samples_per_frame!=SPF as u16 {
        return Err(internal("MP3 backend emitted a frame outside negotiated CBR profile"))
    }
    Ok(h)
}
fn read_32(b:&[u8])->Result<usize>{Ok(u32::from_be_bytes(b.try_into().map_err(|_|internal("MP3 Info extent"))?) as usize)}
fn validate_tag(tag:&[u8],rate:u32,ch:u16,n:usize,count:usize)->Result<usize>{
    checked_header(tag,rate,ch,false)?;
    let start=4+if ch==1{17}else{32};
    let info=tag.get(start..).ok_or_else(||internal("MP3 Info tag absent"))?;
    if info.get(..4)!=Some(b"Info")||read_32(&info[4..8])?!=15||
       read_32(&info[8..12])?!=count||read_32(&info[12..16])?!=(count+1)*frame_bytes(rate)+count*frame_remainder(rate)/rate as usize||
       info.get(120..129)!=Some(b"LAMErusty") {
        return Err(internal("MP3 Info tag frame/byte totals or marker mismatch"))
    }
    let field=&info[141..144];
    let delay=(usize::from(field[0])<<4)|(usize::from(field[1])>>4);
    let padding=(usize::from(field[1]&15)<<8)|usize::from(field[2]);
    if delay!=528||padding<529||delay+n+padding!=count*SPF{
        return Err(internal("MP3 encoder priming/padding mismatch"))
    }
    let trailing=padding-529;
    if trailing>=SPF || count*SPF!=LEADING+n+trailing {
        return Err(internal("MP3 decoded trim exceeds selected profile"))
    }
    Ok(trailing)
}
struct Native(MemoryBudget);
struct Session{
    enc:rusty_mp3::Mp3Encoder,rate:u32,ch:u16,budget:MemoryBudget,queued:VecDeque<Packet>,
    origin:Option<(StreamId,Epoch,i64)>,samples:usize,ended:bool,failed:bool,
}
impl Session {
    fn new((rate,ch):(u32,u16),b:MemoryBudget)->Self{Self{enc:backend(),rate,ch,budget:b,queued:VecDeque::new(),origin:None,samples:0,ended:false,failed:false}}
    fn quota(&self)->Result<()> {
        if self.budget.limit().saturating_sub(self.budget.used())<ADMISSION_QUOTA{
            return Err(limit("MP3 epoch scratch/output quota preflight"))
        }
        Ok(())
    }
    fn seal(&mut self)->Result<VecDeque<Packet>> {
        let (stream,epoch,anchor)=self.origin.ok_or_else(||state("MP3 no admitted input"))?;
        let n=self.samples;
        let count=(n+LEADING).div_ceil(SPF);
        if count>MAX_FRAMES||count<2{return Err(internal("MP3 epoch frame count outside bound"))}
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.enc.finish())).map_err(|_|internal("MP3 backend finish failure"))?;
        let tag=self.enc.next_packet().map_err(|_|internal("MP3 Info record unavailable"))?;
        if self.enc.lame_tag_frame()!=Some(tag.as_slice()){return Err(internal("MP3 Info tag not finalized"))}
        let trailing=validate_tag(&tag,self.rate,self.ch,n,count)?;
        let mut output=VecDeque::new();output.try_reserve(count).map_err(|_|limit("MP3 packet queue allocation"))?;
        let first=anchor.checked_sub(LEADING as i64).ok_or(limit("MP3 priming timestamp overflow"))?;
        for i in 0..count {
            let bytes=self.enc.next_packet().map_err(|_|internal("MP3 backend truncated drain"))?;
            checked_header(&bytes,self.rate,self.ch,padded(self.rate,i))?;
            let side=&bytes[4..];
            let reservoir=(u16::from(side[0])<<1)|u16::from(side[1]>>7);
            if i==0&&reservoir!=0 {return Err(internal("MP3 first audio frame references missing reservoir"))}
            let pts=Timestamp::new(first.checked_add((i*SPF)as i64).ok_or(limit("MP3 output PTS overflow"))?,clock(self.rate));
            let mut annotations=PacketAnnotations::default();
            let lead=if i==0{LEADING as u64}else{0};
            let trail=if i+1==count{trailing as u64}else{0};
            if lead!=0||trail!=0{
                let trim=SkipSamplesV1{leading:lead,trailing:trail,leading_reason:if lead!=0{SkipReason::ENCODER_DELAY}else{SkipReason::UNSPECIFIED},
                    trailing_reason:if trail!=0{SkipReason::ENCODER_PADDING}else{SkipReason::UNSPECIFIED}};
                annotations.push_side(SideData{kind:SKIP_SAMPLES_V1,data:SharedBytes::copy_from_slice(&self.budget,&trim.to_payload())?})?;
            }
            output.push_back(Packet::new(stream,epoch,SharedBytes::copy_from_slice(&self.budget,&bytes)?,
                PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(Timestamp::new(SPF as i64,clock(self.rate))),..Default::default()},annotations)?);
        }
        if !matches!(self.enc.next_packet(),Err(rusty_mp3::Error::Eof)){return Err(internal("MP3 backend returned excess drain data"))}
        Ok(output)
    }
}
impl EncodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{
        Ok(Box::new(Session::new(probe(c).ok_or_else(||unsupported("unsupported MP3 encode config"))?,self.0.clone())))
    }
}
impl CodecBackend<Frame,Packet> for Session{
    fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
        if self.ended||self.failed{return Err(state("MP3 session sealed or failed"))}
        let Frame::Audio(a)=f else{return Err(unsupported("MP3 encoder requires CPU audio"))};
        let d=a.desc();
        if d.rate!=self.rate||Some(d.channels)!=layout(self.ch)||d.packing!=PcmLayout::Interleaved||a.format()!=SampleId::S16Le||
           !f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){return Err(unsupported("MP3 PCM layout/annotations outside profile"))}
        let n=d.samples_per_channel;
        if !(1..=MAX_INPUT_BLOCK).contains(&n)||a.bytes().len()!=n*usize::from(self.ch)*2{
            return Err(bad("MP3 PCM block extent"))
        }
        let total=self.samples.checked_add(n).filter(|v|*v<=MAX_SAMPLES).ok_or(limit("MP3 epoch sample cap"))?;
        let p=f.pts().ok_or_else(||unsupported("MP3 requires known sample-clock PTS"))?;
        if p.base()!=clock(self.rate)||f.duration()!=Some(Timestamp::new(n as i64,clock(self.rate))){return Err(bad("MP3 sample timing mismatch"))}
        let anchor=self.origin.unwrap_or((f.stream(),f.epoch(),p.ticks()));
        let start=anchor.2.checked_add(self.samples as i64).ok_or(limit("MP3 timestamp overflow"))?;
        if anchor.0!=f.stream()||anchor.1!=f.epoch()||start!=p.ticks(){return Err(bad("MP3 discontinuity requires reset"))}
        if anchor.2.checked_sub(LEADING as i64).is_none()||anchor.2.checked_add(total as i64+SPF as i64).is_none(){
            return Err(limit("MP3 coded timestamp range overflow"))
        }
        self.quota()?;
        self.failed=true;
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.enc.push_pcm_s16le(a.bytes(),self.ch,self.rate)))
            .map_err(|_|internal("MP3 encoder backend panic"))?.map_err(|_|internal("MP3 encoder backend rejected PCM"))?;
        self.origin=Some(anchor);self.samples=total;self.failed=false;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{
        if self.failed{return Err(state("MP3 failed; reset required"))}
        Ok(match self.queued.pop_front(){Some(p)=>PullOutcome::Item(p),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})
    }
    fn finish(&mut self)->Result<()>{
        if self.ended||self.failed{return Err(state("MP3 session sealed or failed"))}
        if self.samples==0{self.ended=true;return Ok(())}
        if self.samples<MIN_SAMPLES{return Err(unsupported("MP3 finite profile requires at least one full input frame"))}
        self.quota()?;
        self.failed=true;self.queued=self.seal()?;self.failed=false;self.ended=true;Ok(())
    }
    fn discard(&mut self,_:Epoch)->Result<()>{
        self.enc=backend();self.origin=None;self.samples=0;self.queued.clear();self.ended=false;self.failed=false;Ok(())
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new("rusty_mp3.mp3.cbr.encode".into(),"mp3".into(),vec![],MediaKind::Audio,Operation::Encode,
        Provider::NativeRust,"1.7.0".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;
    Ok(())
}
fn config(rate:u32,ch:u16)->Result<OpenConfig>{
    use fm_core::provider::BackendPolicy;
    use fm_core::stream::StreamOptions;
    OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"mp3",StreamOptions{
        time_base:Some(clock(rate)),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{
            sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,
            Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn frame(b:&MemoryBudget,rate:u32,ch:u16,epoch:Epoch,p:i64,raw:&[u8])->Result<Frame>{
    let n=raw.len()/(usize::from(ch)*2);
    Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),epoch,Some(Timestamp::new(p,clock(rate))),
        AudioDesc{rate,channels:layout(ch).ok_or_else(||unsupported("MP3 channels"))?,samples_per_channel:n,packing:PcmLayout::Interleaved},
        SampleId::S16Le,SharedBytes::copy_from_slice(b,raw)?,FrameAnnotations::new(Some(Timestamp::new(n as i64,clock(rate))),Default::default())?)?))
}
/// Evidence fixture, not a file muxer. Transcript M3E1, packet count u32be,
/// then records (pts,dts i64be; duration u32be; leading/trailing u64be;
/// length u32be; coded frame). The exact annotations are read from packets.
pub fn fixture_encode(rate:u32,ch:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
    use fm_core::codec::{Encoder,PushOutcome};
    use fm_core::provider::Instance;
    use fm_core::side_semantics::{inspect_skip_samples_v1,SkipLookup};
    if !matches!(rate,32000|44100|48000)||layout(ch).is_none(){return Err(unsupported("MP3 fixture profile"))}
    let stride=usize::from(ch)*2;
    if input.len()%stride!=0||!(MIN_SAMPLES..=MAX_SAMPLES).contains(&(input.len()/stride)){return Err(bad("MP3 fixture sample extent"))}
    let budget=MemoryBudget::new(8*1024*1024);
    let cat=crate::catalog(&budget)?;let cfg=config(rate,ch)?;
    let Instance::Encode(mut enc)=cat.select(&cfg)?.open()?.instance else{return Err(internal("MP3 encoder missing"))};
    let mut off=0usize;
    for block in input.chunks(4096*stride){
        let t=pts.checked_add((off/stride)as i64).ok_or(limit("MP3 fixture pts"))?;
        let f=frame(&budget,rate,ch,Epoch(0),t,block)?;
        if !matches!(enc.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(internal("MP3 finite encoder unexpected backpressure"))}
        if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(internal("MP3 finite encoder emitted before sealing"))}
        off+=block.len();
    }
    enc.finish()?;
    let mut out=b"M3E1".to_vec();out.extend_from_slice(&0u32.to_be_bytes());let mut count=0u32;
    loop{match enc.pull()?{
        PullOutcome::Item(p)=>{
            if count as usize>=MAX_FRAMES{return Err(limit("MP3 fixture packet cap"))}
            let (lead,trail)=match inspect_skip_samples_v1(p.side_data()){
                SkipLookup::Absent=>(0,0),SkipLookup::Present{value,..}=>(value.leading,value.trailing),
                _=>return Err(internal("MP3 malformed trim annotation")),
            };
            let t=p.pts().ok_or_else(||internal("MP3 packet PTS absent"))?;
            let d=p.dts().ok_or_else(||internal("MP3 packet DTS absent"))?;
            let dur=p.duration().ok_or_else(||internal("MP3 packet duration absent"))?;
            if t.base()!=clock(rate)||d!=t||dur!=Timestamp::new(SPF as i64,clock(rate))||p.flags().key{return Err(internal("MP3 fixture timing/flags mismatch"))}
            out.extend_from_slice(&t.ticks().to_be_bytes());out.extend_from_slice(&d.ticks().to_be_bytes());
            out.extend_from_slice(&(dur.ticks()as u32).to_be_bytes());out.extend_from_slice(&lead.to_be_bytes());out.extend_from_slice(&trail.to_be_bytes());
            out.extend_from_slice(&(p.payload().len()as u32).to_be_bytes());out.extend_from_slice(p.payload().as_slice());count+=1;
        },PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(internal("MP3 drain requested more input")),
    }}
    out[4..8].copy_from_slice(&count.to_be_bytes());Ok(out)
}
#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::side_semantics::{inspect_skip_samples_v1,SkipLookup};
    fn make(ch:u16,pts:i64,n:usize,b:&MemoryBudget)->Frame{frame(b,RATE,ch,Epoch(0),pts,&vec![0;n*usize::from(ch)*2]).unwrap()}
    #[test]fn cbr_fractional_cadence_and_parallel_fallback(){
        let rate=44100;let ch=2u16;let n=56543usize;
        let pcm:Vec<i16>=(0..n*usize::from(ch)).map(|i|((i.wrapping_mul(37)%16000)as i16)-8000).collect();
        let data:Vec<u8>=pcm.iter().flat_map(|x|x.to_le_bytes()).collect();
        let float:Vec<f32>=pcm.iter().map(|&x|f32::from(x)/32768.).collect();
        fn serial(data:&[u8],block:usize,rate:u32,ch:u16)->Vec<u8>{
            let mut e=backend();for b in data.chunks(block){e.push_pcm_s16le(b,ch,rate).unwrap();}
            e.finish();let mut out=Vec::new();while let Ok(p)=e.next_packet(){out.extend(p);}out
        }
        let one=serial(&data,data.len(),rate,ch);
        assert_eq!(one,serial(&data,333*4,rate,ch));
        assert_eq!(one,backend().encode_f32_parallel(&float,ch,rate,4).unwrap());
        let mut off=0;let mut index=0;
        while off<one.len(){
            let h=MpegAudioHeader::parse(&one[off..]).unwrap();
            assert_eq!(h.padding,index!=0&&padded(rate,index-1));
            off+=h.frame_bytes;index+=1;
        }
        assert_eq!(off,one.len());assert_eq!(index,(n+LEADING).div_ceil(SPF)+1);
    }
    #[test]fn real_gapless_metadata_and_reset(){
        let b=MemoryBudget::new(8*1024*1024);let mut s=Session::new((RATE,1),b.clone());
        assert!(matches!(s.submit(&make(1,-100,1300,&b)).unwrap(),SubmitStatus::Accepted));
        assert!(matches!(s.receive().unwrap(),PullOutcome::NeedInput));
        s.finish().unwrap();let mut i=0usize;let mut total=0;
        while let PullOutcome::Item(p)=s.receive().unwrap(){
            assert_eq!(p.pts().unwrap().ticks(),-100-LEADING as i64+(i*SPF)as i64);
            assert_eq!(p.pts(),p.dts());total+=SPF;
            if let SkipLookup::Present{value,..}=inspect_skip_samples_v1(p.side_data()){total-=value.leading as usize+value.trailing as usize;}
            i+=1;
        }
        assert_eq!(total,1300);assert!(i>=2);assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
        assert!(s.submit(&make(1,0,1152,&b)).is_err());
        s.discard(Epoch(1)).unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::NeedInput));
        s.finish().unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
    }
    #[test]fn rejects_format_clock_and_quota_before_backend(){
        let b=MemoryBudget::new(8*1024*1024);let mut s=Session::new((RATE,1),b.clone());
        assert!(s.submit(&make(2,0,1152,&b)).is_err());
        assert!(s.submit(&make(1,i64::MIN,1152,&b)).is_err());
        s.submit(&make(1,0,1152,&b)).unwrap();
        assert!(s.submit(&make(1,1153,1152,&b)).is_err());assert_eq!(s.samples,1152);assert!(!s.failed);
        let mut tiny=Session::new((RATE,1),MemoryBudget::new(1));
        assert_eq!(tiny.submit(&make(1,0,1152,&b)).unwrap_err().kind,ErrorKind::ResourceLimit);assert_eq!(tiny.samples,0);
    }
    #[test]fn split_input_is_identical_and_short_epoch_is_rejected(){
        let b=MemoryBudget::new(8*1024*1024);
        let raw:Vec<u8>=(0..2460i32).flat_map(|i|((i*97%10001)as i16-5000).to_le_bytes()).collect();
        let encode=|parts:&[usize]|{
            let mut s=Session::new((RATE,1),b.clone());let mut at=0;
            for &n in parts{
                s.submit(&frame(&b,RATE,1,Epoch(0),100+at as i64,&raw[at*2..(at+n)*2]).unwrap()).unwrap();
                at+=n;
            }
            assert_eq!(at,raw.len()/2);s.finish().unwrap();
            let mut out=Vec::new();
            while let PullOutcome::Item(p)=s.receive().unwrap(){
                out.push((p.payload().as_slice().to_vec(),p.pts(),p.side_data().iter().map(|d|d.data.as_slice().to_vec()).collect::<Vec<_>>()));
            }
            out
        };
        assert_eq!(encode(&[2460]),encode(&[17,1100,1343]));
        let mut s=Session::new((RATE,1),b.clone());s.submit(&make(1,0,1151,&b)).unwrap();
        assert_eq!(s.finish().unwrap_err().kind,ErrorKind::Unsupported);
        s.discard(Epoch(1)).unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::NeedInput));
    }
    #[test]fn finite_caps_and_registry(){
        assert!(probe(&config(RATE,1).unwrap()).is_some());assert!(probe(&config(RATE,2).unwrap()).is_some());
        assert!(probe(&config(RATE,3).unwrap()).is_none());assert_eq!(probe(&config(32000,2).unwrap()),Some((32000,2)));
        let opts=fm_core::options::Schema::new("rusty_mp3.mp3.cbr.encode",1,&[]).unwrap().resolve(&[]).unwrap();
        assert!(probe(&config(RATE,1).unwrap().with_options(opts)).is_none());
        assert!(fixture_encode(22050,1,0,&[0;2304]).is_err());assert!(fixture_encode(RATE,1,0,&[0;2303]).is_err());
        assert!(fixture_encode(RATE,1,0,&vec![0;2*(MAX_SAMPLES+1)]).is_err());
        let out=fixture_encode(RATE,1,0,&[0;2304]).unwrap();assert_eq!(&out[..4],b"M3E1");
    }
}
