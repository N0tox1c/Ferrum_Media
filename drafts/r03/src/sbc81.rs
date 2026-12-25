//! Native SBC packet codec using admitted MIT nanoaudio scalar-only backend.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder, Encoder, PullOutcome, SubmitStatus, PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,DecodeFactory,EncodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
use fm_core::stream::StreamOptions;


use nanoaudio_sbc::{SbcDecoder,SbcEncoder,SbcParameters,SbcChannelMode,SbcAllocation};
use nanoaudio_core::codec::{Decoder as NcDecoder,Encoder as NcEncoder};
const ID:&str="native.sbc.decode";
pub const MAX_FIXTURE_BYTES:usize=256*1024;
pub const MAX_PCM_BYTES:usize=256*1024;
fn params(rate:u32,ch:u16)->SbcParameters{SbcParameters{sample_rate:rate,channel_mode:if ch==1{SbcChannelMode::Mono}else{SbcChannelMode::JointStereo},allocation:SbcAllocation::Loudness,blocks:16,subbands:8,bitpool:if ch==1{32}else{53}}}
fn extent(b:&[u8],rate:u32,ch:usize)->Result<usize>{
 let p=SbcParameters::parse(b).map_err(|_|bad("SBC frame header"))?;
 if b.first()!=Some(&0x9c)||p.sample_rate!=rate||usize::from(p.channels())!=ch||p.blocks!=16||p.subbands!=8||p.bitpool>53||(rate==16000&&p.channel_mode==SbcChannelMode::Stereo)||p.allocation!=SbcAllocation::Loudness||!matches!(p.channel_mode,SbcChannelMode::Mono|SbcChannelMode::Stereo|SbcChannelMode::JointStereo)||p.frame_length()!=b.len(){return Err(no("SBC bounded exact frame profile"))}
 Ok(p.samples_per_channel())
}
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,16000|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked SBC rate")}
fn probe(c:&OpenConfig,dir:Direction)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="sbc"||c.direction()!=dir||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&matches!(a.channels,Some(1|2))&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{decoder:SbcDecoder,rate:u32,channels:u16,budget:MemoryBudget,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{decoder:SbcDecoder::new(),rate,channels,budget,out:None,next:None,drain:false}}}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("SBC decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);let n=extent(b,self.rate,ch)?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("SBC packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("SBC PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("SBC clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("SBC clock overflow"))?;
  if n*ch*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("SBC PCM quota"))}
  let mut candidate=self.decoder.clone();let mut samples=[0i16;256];
  let done=candidate.decode(b,&mut samples).map_err(|_|bad("SBC backend decode"))?;
  if done.consumed!=b.len()||done.produced!=n*ch{return Err(bad("SBC backend extent"))}
  let raw:Vec<u8>=samples[..done.produced].iter().flat_map(|x|x.to_le_bytes()).collect();
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::S16Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.decoder=candidate;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.channels,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=probe(c,Direction::Decode).ok_or_else(||no("SBC profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"sbc".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;
 b.register(Capability::new("native.sbc.encode".into(),"sbc".into(),vec![],MediaKind::Audio,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;
 Ok(())
}
fn config(rate:u32,ch:u16,direction:Direction)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"sbc",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,ch:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(extent(bytes,rate,ch)? as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||!matches!(channels,1|2){return Err(no("SBC mono/stereo and fixed rates only"))}
 let ch=channels as usize;if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("SBC fixture input extent"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels,Direction::Decode)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("SBC fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("SBC decode missing"))};
 let mut raw=Vec::new();let mut t=pts;let mut left=input;
 while !left.is_empty(){
  let p=SbcParameters::parse(left).map_err(|_|bad("SBC fixture header"))?;
  let len=p.frame_length();if left.len()<len{return Err(bad("SBC fixture truncated frame"))}
  let (b,rest)=left.split_at(len);left=rest;let n=extent(b,rate,ch)?;
  match dec.push(packet(&budget,rate,ch,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("SBC unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("SBC missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;

  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("SBC decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("SBC PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("SBC unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("SBC fixture PTS overflow"))?;

 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("SBC unexpected drain"))}Ok(raw)
}

struct Encoding{encoder:SbcEncoder,rate:u32,channels:u16,budget:MemoryBudget,out:Option<Packet>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Encoding{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{encoder:SbcEncoder::new(params(rate,channels)).expect("validated SBC params"),rate,channels,budget,out:None,next:None,drain:false}}}
impl CodecBackend<Frame,Packet> for Encoding{
 fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
  if self.drain{return Err(state("SBC encoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let Frame::Audio(a)=frame else{return Err(no("SBC encoder requires audio"))};
  let d=a.desc();let ch=usize::from(self.channels);let n=d.samples_per_channel;
  if d.rate!=self.rate||d.channels!=if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}||d.packing!=PcmLayout::Interleaved||a.format()!=SampleId::S16Le||n!=128||a.bytes().len()!=n*ch*2{return Err(bad("SBC PCM descriptor mismatch"))}
  if !frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(no("SBC frame annotations"))}
  let pts=frame.pts().ok_or_else(||bad("SBC PTS required"))?;
  if pts.base()!=clock(self.rate)||frame.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(frame.stream(),frame.epoch(),pts.ticks())){return Err(bad("SBC frame clock discontinuity"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("SBC PTS overflow"))?;
  let size=params(self.rate,self.channels).frame_length();
  if size>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("SBC bitstream quota"))}
  let mut candidate=self.encoder.clone();
  let pcm:Vec<i16>=a.bytes().chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
  let mut raw=vec![0u8;size];
  let done=candidate.encode(&pcm,&mut raw).map_err(|_|bad("SBC backend encode"))?;
  if done.consumed!=pcm.len()||done.produced!=size{return Err(bad("SBC backend extent"))}
  extent(&raw,self.rate,ch)?;
  self.out=Some(Packet::new(frame.stream(),frame.epoch(),SharedBytes::copy_from_slice(&self.budget,&raw)?,PacketHeader{pts:Some(pts),dts:Some(pts),duration:frame.duration(),..Default::default()},Default::default())?);
  self.encoder=candidate;self.next=Some((frame.stream(),frame.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.channels,self.budget.clone());Ok(())}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let (rate,ch)=probe(c,Direction::Encode).ok_or_else(||no("SBC encode profile required"))?;Ok(Box::new(Encoding::new(rate,ch,self.0.clone())))}
}
fn pcm_frame(b:&MemoryBudget,rate:u32,ch:u16,pts:i64,input:&[u8])->Result<Frame>{
 if !admitted_rate(rate)||!matches!(ch,1|2)||input.is_empty()||input.len()%(usize::from(ch)*2)!=0||input.len()!=128*usize::from(ch)*2{return Err(bad("SBC fixture PCM extent"))}
 let n=input.len()/(usize::from(ch)*2);let t=clock(rate);
 Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(pts,t)),AudioDesc{rate,channels:if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved},SampleId::S16Le,SharedBytes::copy_from_slice(b,input)?,FrameAnnotations::new(Some(Timestamp::new(n as i64,t)),Default::default())?)?))
}
pub fn encode_fixture(rate:u32,ch:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let budget=MemoryBudget::new(64*1024);if !admitted_rate(rate)||!matches!(ch,1|2){return Err(no("SBC encode profile"))}
 let cat=crate::catalog(&budget)?;let cfg=config(rate,ch,Direction::Encode)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!="native.sbc.encode"{return Err(state("SBC wrong encoder"))}
 let Instance::Encode(mut enc)=chosen.open()?.instance else{return Err(state("SBC missing encoder"))};
 let stride=128*usize::from(ch)*2;if input.is_empty()||input.len()>MAX_PCM_BYTES||input.len()%stride!=0{return Err(bad("SBC whole PCM frames required"))}
 let mut output=Vec::new();let mut t=pts;
 for b in input.chunks_exact(stride){
  let frame=pcm_frame(&budget,rate,ch,t,b)?;
  let at=frame.pts();let d=frame.duration();
  match enc.push(frame){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("SBC unexpected pressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(p)=enc.pull()?else{return Err(state("SBC encoder output missing"))};
  if p.pts()!=at||p.dts()!=at||p.duration()!=d||!matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("SBC encoder packet contract"))}
  output.extend_from_slice(p.payload().as_slice());t=t.checked_add(128).ok_or_else(||bad("SBC fixture clock overflow"))?;
 }
 enc.finish()?;if !matches!(enc.pull()?,PullOutcome::Eof){return Err(state("SBC drain contract"))}
 Ok(output)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn codec_and_backpressure(){
  let mem=MemoryBudget::new(1024);let input=vec![0u8;256];
  let mut e=Encoding::new(44100,1,mem.clone());
  let f=|t|pcm_frame(&mem,44100,1,t,&input).unwrap();
  e.submit(&f(0)).unwrap();assert!(matches!(e.submit(&f(128)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};let wire=p.payload().as_slice().to_vec();
  assert!(e.submit(&f(127)).is_err());e.submit(&f(128)).unwrap();e.discard(Epoch(1)).unwrap();e.submit(&f(0)).unwrap();
  let PullOutcome::Item(q)=e.receive().unwrap()else{panic!()};assert_eq!(q.payload().as_slice(),wire);
  let mut d=Session::new(44100,1,mem.clone());let p=|t|packet(&mem,44100,1,t,&wire).unwrap();
  d.submit(&p(0)).unwrap();assert!(matches!(d.submit(&p(128)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!()};assert_eq!(a.desc().samples_per_channel,128);
  assert!(d.submit(&p(127)).is_err());d.submit(&p(128)).unwrap();
 }
 #[test]fn reject_crc_and_exact_extent(){
  let raw=vec![0u8;256];let mut enc=SbcEncoder::new(params(48000,1)).unwrap();let mut b=vec![0u8;params(48000,1).frame_length()];enc.encode(&[0i16;128],&mut b).unwrap();
  assert_eq!(extent(&b,48000,1).unwrap(),128);assert!(extent(&b[..b.len()-1],48000,1).is_err());assert!(extent(&b,44100,1).is_err());b[3]^=1;
  let m=MemoryBudget::new(1024);let mut s=Session::new(48000,1,m.clone());let p=packet(&m,48000,1,0,&b).unwrap();assert!(s.submit(&p).is_err());assert!(pcm_frame(&m,48000,1,0,&raw[..255]).is_err());
 }
}
