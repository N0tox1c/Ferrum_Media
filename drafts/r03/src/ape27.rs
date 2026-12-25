//! APE 3990 named compression profiles, word-aligned demux-framed packets.
//! Bounded mono/stereo U8/S16LE/S24LE; no file demuxer or runtime encoder claim.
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
fn extra(level:wp::CompressionLevel)->[u8;6]{let x=level.as_u16().to_le_bytes();[0x96,0x0f,x[0],x[1],0,0]}

pub const MAX_CODED:usize=2*1024*1024;
pub const MAX_FRAMES:usize=73_728;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn backend<T>(f:impl FnOnce()->wp::Result<T>)->Result<T>{
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_|bad("APE backend bounded failure"))?
        .map_err(|_|bad("APE invalid/unsupported coded operation"))
}
#[derive(Clone,Copy)]
struct Profile{rate:u32,ch:u16,base:TimeBase,bits:u16,level:wp::CompressionLevel,sample:SampleId}
impl Profile{
    fn new(rate:u32,ch:u16,bits:u16,level:wp::CompressionLevel)->Option<Self>{
        if !matches!(ch,1|2)||!matches!(rate,44100|48000|88200|96000|176400|192000){return None}
        let sample=match bits{8=>SampleId::U8,16=>SampleId::S16Le,24=>SampleId::S24Le,_=>return None};
        Some(Self{rate,ch,base:TimeBase::new(1,rate).ok()?,bits,level,sample})
    }
    fn probe(cfg:&OpenConfig,d:Direction)->Option<Self>{
        let s=cfg.stream();
        if s.kind()!=MediaKind::Audio||s.codec_name()!="ape"||cfg.direction()!=d||cfg.threads()!=1
            ||cfg.options().is_some()||s.codec_tag().is_some()
            ||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
        let params=s.params()?;let MediaParams::Audio(a)=&params.media else{return None};
        let x=s.extradata()?.as_slice();if x.len()!=6||x[..2]!=[0x96,0x0f]||x[4..]!=[0,0]{return None}
        let level=wp::CompressionLevel::from_u16(u16::from_le_bytes([x[2],x[3]])).ok()?;
        let bits=match a.sample_id?{SampleId::U8=>8,SampleId::S16Le=>16,SampleId::S24Le=>24,_=>return None};
        let profile=Self::new(a.sample_rate_hz?,a.channels?,bits,level)?;
        if a.sample_id!=Some(profile.sample)||a.packing!=Some(SamplePacking::Interleaved)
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
        let extent=n*self.ch as usize*usize::from(self.bits/8);
        if extent>budget.limit().saturating_sub(budget.used()){return Err(cap("APE PCM quota"))}
        let (raw,valid)=backend(||{let r=wp::decode_frame_residuals(&input[8..],0,3990,self.ch,n as u32)?;
            let pcm=if r.silent{r.arrays.clone()}else{wp::pcm::frame_pcm(&r,3990,self.level,self.ch)?};
            let half=1i32<<(self.bits-1);if pcm.iter().flatten().any(|&v|!(-half..half).contains(&v)){return Err(wp::Error::Malformed("APE decoded sample range"))}
            let b=wp::pcm::interleave_pcm_bytes(&pcm,self.bits)?;let ok=r.prologue.matches_pcm_crc(&b);Ok((b,ok))})?;
        if !valid||raw.len()!=extent{return Err(bad("APE CRC/extent mismatch"))}
        let desc=AudioDesc{rate:self.rate,channels:self.layout(),samples_per_channel:n,packing:PcmLayout::Interleaved};
        Ok(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),desc,self.sample,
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
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{fixture_profile(rate,channels,16,1000,pts,input)}
pub fn fixture_profile(rate:u32,channels:u16,bits:u16,level:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let n=u32::from_le_bytes(input.get(..4).ok_or_else(||bad("short APE header"))?.try_into().unwrap()) as usize;
 let level=wp::CompressionLevel::from_u16(level).map_err(|_|no("APE compression level"))?;
 let profile=Profile::new(rate,channels,bits,level).ok_or_else(||no("APE profile"))?;
 let dir=Direction::Decode;
    if n==0||n>MAX_FRAMES{return Err(cap("APE fixture frame cap"))}
    let budget=MemoryBudget::new(MAX_CODED*2);
    let s=StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"ape",StreamOptions{
        extradata:Some(SharedBytes::copy_from_slice(&budget,&extra(level))?),time_base:Some(profile.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),
            channels:Some(channels),sample_id:Some(profile.sample),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?;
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

/// Qualification-only synthetic one-frame APE carrier. FFmpeg lacks an
/// APE encoder; its independent demux/decode is the external oracle. This
/// helper is not registered as a runtime encoder or container capability.
pub fn fixture_file(rate:u32,channels:u16,bits:u16,level:u16,input:&[u8])->Result<Vec<u8>>{
    let level=wp::CompressionLevel::from_u16(level).map_err(|_|no("APE fixture compression"))?;
    let p=Profile::new(rate,channels,bits,level).ok_or_else(||no("APE fixture profile"))?;
    let stride=usize::from(p.ch)*usize::from(p.bits/8);if input.is_empty()||input.len()%stride!=0||input.len()/stride>MAX_FRAMES{return Err(cap("APE fixture PCM extent"))}
    backend(||{let lanes=wp::pcm::deinterleave_pcm_bytes(input,p.bits,p.ch)?;let mut cfg=wp::encoder::EncoderConfig::new(level,p.ch,p.rate,p.bits);cfg.blocks_per_frame=(input.len()/stride)as u32;wp::encoder::encode_pcm(cfg,&lanes)})
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn named_levels_depths_roundtrip_and_crc_gate(){
  for level in wp::CompressionLevel::ALL{for bits in [8u16,16,24]{for ch in [1u16,2]{
   let n=128u32;let half=1i32<<(bits-1);let mut raw=Vec::new();for i in 0..n* u32::from(ch){let v=((i*793)%(1u32<<bits))as i32-half;if bits==8{raw.push((v+128)as u8)}else{raw.extend_from_slice(&v.to_le_bytes()[..usize::from(bits/8)])}}
   let f=fixture_file(48000,ch,bits,level.as_u16(),&raw).unwrap();let info=wp::file_header::FileInfo::parse(&f).unwrap();assert_eq!(info.compression_level,level);
   let mut packet=n.to_le_bytes().to_vec();packet.extend([0;4]);packet.extend_from_slice(&f[info.audio_data_offset..info.audio_data_end() as usize]);assert_eq!(fixture_profile(48000,ch,bits,level.as_u16(),-7,&packet).unwrap(),raw);
   packet[8]^=0x40;assert!(fixture_profile(48000,ch,bits,level.as_u16(),-7,&packet).is_err());
  }}}
 }
 #[test]fn high_rate_clock_and_packet_limit(){
  for rate in [88200u32,96000,176400,192000]{
   let p=Profile::new(rate,2,24,wp::CompressionLevel::Normal).unwrap();
   let ts=|n|Some(Timestamp::new(n,p.base));
   assert_eq!(p.timing(ts(-7),ts(73728)).unwrap().2,73728);
   assert!(p.timing(ts(0),ts(73729)).is_err());
   assert!(p.timing(ts(i64::MAX),ts(1)).is_err());
  }
  for rate in [0u32,32000,96001,384000]{assert!(Profile::new(rate,1,16,wp::CompressionLevel::Fast).is_none())}
 }
 #[test]fn probe_rejects_version_flags_and_unknown_level(){
  let budget=MemoryBudget::new(1024);let base=TimeBase::new(1,44100).unwrap();
  let cfg=|x:&[u8]|OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"ape",StreamOptions{extradata:Some(SharedBytes::copy_from_slice(&budget,x).unwrap()),time_base:Some(base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(44100),channels:Some(2),sample_id:Some(SampleId::S24Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()}).unwrap(),Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
  let ok=extra(wp::CompressionLevel::Insane);assert!(Profile::probe(&cfg(&ok),Direction::Decode).is_some());let mut bad=ok;bad[4]=1;assert!(Profile::probe(&cfg(&bad),Direction::Decode).is_none());bad=ok;bad[0]^=1;assert!(Profile::probe(&cfg(&bad),Direction::Decode).is_none());bad=ok;bad[2]=0;assert!(Profile::probe(&cfg(&bad),Direction::Decode).is_none());
 }
}
