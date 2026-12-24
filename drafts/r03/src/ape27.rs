//! APE 3990 Fast S16LE, word-aligned, demux-framed packets only.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus,PushOutcome,Decoder};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::stream::StreamOptions;
use oxideav_ape as wp;
const EXTRA:[u8;6]=[0x96,0x0f,0xe8,3,0,0];

pub const MAX_CODED:usize=2*1024*1024;
pub const MAX_FRAMES:usize=32768;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn backend<T>(f:impl FnOnce()->wp::Result<T>)->Result<T>{
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_|bad("APE backend bounded failure"))?
        .map_err(|_|bad("APE invalid/unsupported coded operation"))
}
#[derive(Clone,Copy)]
struct Profile{rate:u32,ch:u16,base:TimeBase}
impl Profile{
    fn new(rate:u32,ch:u16)->Option<Self>{
        if !matches!(ch,1|2)||!matches!(rate,44100|48000){return None}
        Some(Self{rate,ch,base:TimeBase::new(1,rate).ok()?})
    }
    fn probe(cfg:&OpenConfig,d:Direction)->Option<Self>{
        let s=cfg.stream();
        if s.kind()!=MediaKind::Audio||s.codec_name()!="ape"||cfg.direction()!=d||cfg.threads()!=1
            ||cfg.options().is_some()||s.codec_tag().is_some()||s.extradata().map(SharedBytes::as_slice)!=Some(&EXTRA[..])
            ||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
        let params=s.params()?;let MediaParams::Audio(a)=&params.media else{return None};
        let profile=Self::new(a.sample_rate_hz?,a.channels?)?;
        if a.sample_id!=Some(SampleId::S16Le)||a.packing!=Some(SamplePacking::Interleaved)
            ||params.coding!=Default::default()||s.time_base()!=Some(profile.base){return None}
        Some(profile)
    }
    fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
    fn timing(self,pts:Option<Timestamp>,duration:Option<Timestamp>)->Result<(Timestamp,Timestamp,usize)>{
        let p=pts.ok_or_else(||bad("APE requires explicit PTS"))?;
        let d=duration.ok_or_else(||bad("APE requires explicit duration"))?;
        if p.base()!=self.base||d.base()!=self.base||d.ticks()<=0||d.ticks()>MAX_FRAMES as i64{return Err(bad("APE sample clock/extent"))}
        p.ticks().checked_add(d.ticks()).ok_or_else(||MediaError::new(ErrorKind::Overflow,"APE PTS overflow"))?;
        Ok((p,d,d.ticks() as usize))
    }
    fn decode(self,p:&Packet,budget:&MemoryBudget)->Result<Frame>{
        if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.dts().is_some_and(|x|Some(x)!=p.pts()){
            return Err(no("APE packet flags or annotations"))
        }
        let (pts,d,n)=self.timing(p.pts(),p.duration())?;

        let input=p.payload().as_slice();if !(12..=MAX_CODED).contains(&input.len())||input.len()%4!=0{return Err(bad("APE aligned packet extent"))}
        if input[..4]!=(n as u32).to_le_bytes()||input[4..8]!=[0;4]{return Err(bad("APE frame block count or offset"))}
        let extent=n*self.ch as usize*2;
        if extent>budget.limit().saturating_sub(budget.used()){return Err(cap("APE PCM quota"))}
        let (raw,valid)=backend(||{let r=wp::decode_frame_residuals(&input[8..],0,3990,self.ch,n as u32)?;
            let pcm=if r.silent{r.arrays.clone()}else{wp::pcm::frame_pcm(&r,3990,wp::CompressionLevel::Fast,self.ch)?};
            let b=wp::pcm::interleave_pcm_bytes(&pcm,16)?;let ok=r.prologue.matches_pcm_crc(&b);Ok((b,ok))})?;
        if !valid||raw.len()!=extent{return Err(bad("APE CRC/extent mismatch"))}
        let desc=AudioDesc{rate:self.rate,channels:self.layout(),samples_per_channel:n,packing:PcmLayout::Interleaved};
        Ok(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),desc,SampleId::S16Le,
            SharedBytes::copy_from_slice(budget,&raw)?,FrameAnnotations::new(Some(d),Default::default())?)?))
    }
}
struct DecodeSlot{profile:Profile,budget:MemoryBudget,pending:Option<Frame>,end:bool}
impl CodecBackend<Packet,Frame> for DecodeSlot{
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
        if self.end{return Err(state("APE decoder draining"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
        self.pending=Some(self.profile.decode(p,&self.budget)?);Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.pending=None;self.end=false;Ok(())}
}
#[derive(Clone)]
struct Native(MemoryBudget);
impl DecodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Profile::probe(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(DecodeSlot{profile:Profile::probe(c,Direction::Decode).ok_or_else(||no("APE decode profile"))?,budget:self.0.clone(),pending:None,end:false}))}
}

pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new("rust.oxideav-ape.ape.decode".into(),"ape".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,"0.0.4".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let n=u32::from_le_bytes(input.get(..4).ok_or_else(||bad("short APE header"))?.try_into().unwrap()) as usize;
 let profile=Profile::new(rate,channels).ok_or_else(||no("APE profile"))?;
 let dir=Direction::Decode;
    if n==0||n>MAX_FRAMES{return Err(cap("APE fixture frame cap"))}
    let budget=MemoryBudget::new(MAX_CODED*2);
    let s=StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"ape",StreamOptions{
        extradata:Some(SharedBytes::copy_from_slice(&budget,&EXTRA)?),time_base:Some(profile.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),
            channels:Some(channels),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?;
    let cfg=OpenConfig::new(s,dir,BackendPolicy::Exact(Provider::NativeRust),1)?;
    let mut b=CatalogBuilder::new();register(&mut b,&budget)?;let cat=b.freeze();
    let pts=Some(Timestamp::new(pts,profile.base));let d=Some(Timestamp::new(n as i64,profile.base));
    match cat.select(&cfg)?.open()?.instance{
        Instance::Decode(mut dec)=>{
            let pkt=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,input)?,PacketHeader{pts,duration:d,..Default::default()},Default::default())?;
            match dec.push(pkt){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("APE fixture backpressure")),Err(e)=>return Err(e.error)}dec.finish()?;
            let PullOutcome::Item(frame)=dec.pull()? else{return Err(state("APE fixture missing frame"))};
            fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&frame)?;
            if frame.pts()!=pts||frame.duration()!=d||!matches!(dec.pull()?,PullOutcome::Eof){return Err(state("APE decoded clock/drain mismatch"))}
            let Frame::Audio(a)=frame else{return Err(state("APE fixture not audio"))};Ok(a.bytes().to_vec())
        }
        _=>Err(state("unexpected encoder")),
    }
}
