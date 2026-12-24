//! Bounded whole-stream Vorbis I encoder. Raw packets and Xiph-laced headers;
//! fixed 512/512 transforms, 256 sample overlap steps, no trimming or mux API.
//! Buffered input copies and published packet/header payloads are charged to the
//! host budget. Backend scratch is bounded by the fixed 8192-sample/2-channel
//! profile and fixed block/configuration; scratch allocator/RSS is not charged.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus,PushOutcome,Encoder};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketAnnotations,SideData,SideDataKind};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,EncodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use fm_core::stream::StreamOptions;
use oxideav_vorbis::oggfile::{StreamEncoderConfig,encode_pcm_to_packets,mux_vorbis_stream,lace_vorbis_headers};
use std::collections::VecDeque;
const SAMPLE_STEP:usize=256;
const MIN_SAMPLES:usize=1024;
const MAX_SAMPLES:usize=8192;
pub const MAX_INPUT:usize=MAX_SAMPLES*2*4;
const MAX_HEADER:usize=65536;
const MAX_PACKET:usize=65536;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
#[derive(Clone,Copy)]
struct Profile{rate:u32,ch:u16,base:TimeBase}
impl Profile{
 fn new(rate:u32,ch:u16)->Option<Self>{if !matches!(rate,44100|48000)||!matches!(ch,1|2){return None}Some(Self{rate,ch,base:TimeBase::new(1,rate).ok()?})}
 fn probe(cfg:&OpenConfig)->Option<Self>{let s=cfg.stream();if s.kind()!=MediaKind::Audio||s.codec_name()!="vorbis"||cfg.direction()!=Direction::Encode||cfg.threads()!=1||cfg.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}let params=s.params()?;let MediaParams::Audio(a)=&params.media else{return None};let p=Self::new(a.sample_rate_hz?,a.channels?)?;if a.sample_id!=Some(SampleId::F32Le)||a.packing!=Some(SamplePacking::Interleaved)||params.coding!=Default::default()||s.time_base()!=Some(p.base){return None}Some(p)}
 fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
 fn config(self)->StreamEncoderConfig{let mut c=StreamEncoderConfig::new(self.rate,self.ch as u8);c.blocksize=512;c.short_blocksize=512;c.quality=0.7;c.coupling=false;c.training_iterations=0;c.vq_dims=1;c.residue_bands=false;c}
}
struct Session{p:Profile,budget:MemoryBudget,rows:Vec<SharedBytes>,samples:usize,origin:Option<(StreamId,Epoch,i64)>,queue:VecDeque<Packet>,done:bool}
impl Session{
 fn new(p:Profile,budget:MemoryBudget)->Self{Self{p,budget,rows:Vec::new(),samples:0,origin:None,queue:VecDeque::new(),done:false}}
}
impl CodecBackend<Frame,Packet> for Session{
 fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
  if self.done{return Err(state("Vorbis encoder draining"))}let Frame::Audio(a)=frame else{return Err(no("Vorbis requires audio"))};let d=a.desc();let p=self.p;
  if d.rate!=p.rate||d.samples_per_channel==0||d.samples_per_channel%SAMPLE_STEP!=0||a.format()!=SampleId::F32Le||d.packing!=PcmLayout::Interleaved||d.channels.positions()!=p.layout().positions()||!frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(no("Vorbis source geometry or metadata"))}
  let n=self.samples.checked_add(d.samples_per_channel).filter(|n|*n<=MAX_SAMPLES).ok_or_else(||cap("Vorbis whole-stream sample cap"))?;
  let pts=frame.pts().ok_or_else(||bad("Vorbis explicit input PTS required"))?;if pts.base()!=p.base||frame.duration()!=Some(Timestamp::new(d.samples_per_channel as i64,p.base)){return Err(bad("Vorbis sample clock"))}
  if self.origin.is_some_and(|(s,e,t)|s!=frame.stream()||e!=frame.epoch()||t.checked_add(self.samples as i64)!=Some(pts.ticks())){return Err(bad("Vorbis discontinuity requires reset"))}
  pts.ticks().checked_add(d.samples_per_channel as i64).ok_or_else(||MediaError::new(ErrorKind::Overflow,"Vorbis clock overflow"))?;
  if a.bytes().len()!=d.samples_per_channel*p.ch as usize*4{return Err(bad("Vorbis PCM extent"))}
  for b in a.bytes().chunks_exact(4){let f=f32::from_le_bytes(b.try_into().unwrap());if !f.is_finite()||f.abs()>1.0{return Err(bad("Vorbis PCM must be finite and normalized"))}}
  let owned=SharedBytes::copy_from_slice(&self.budget,a.bytes())?;self.rows.try_reserve(1).map_err(|_|cap("Vorbis input row allocation"))?;self.rows.push(owned);self.samples=n;if self.origin.is_none(){self.origin=Some((frame.stream(),frame.epoch(),pts.ticks()))}Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.queue.pop_front(){Some(x)=>PullOutcome::Item(x),None if self.done=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{
  if self.done{return Err(state("Vorbis encoder already draining"))}if self.samples==0{self.done=true;return Ok(())}if self.samples<MIN_SAMPLES{return Err(no("Vorbis minimum stream is 1024 samples/channel"))}
  let p=self.p;let (stream,epoch,origin)=self.origin.ok_or_else(||state("Vorbis origin missing"))?;
  let mut pcm=vec![Vec::with_capacity(self.samples);p.ch as usize];for row in &self.rows{for (i,b) in row.as_slice().chunks_exact(4).enumerate(){pcm[i%p.ch as usize].push(f32::from_le_bytes(b.try_into().unwrap()))}}
  let coded=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||encode_pcm_to_packets(&pcm,&p.config()))).map_err(|_|bad("Vorbis encoder backend failure"))?.map_err(|_|bad("Vorbis encoder rejected input"))?;
  if coded.blocksize!=512||coded.short_blocksize!=512||coded.audio.len()!=self.samples/SAMPLE_STEP+1||coded.audio.last().map(|x|x.1)!=Some(self.samples as u64){return Err(bad("Vorbis backend geometry/granule"))}
  if coded.identification.len()!=30||!coded.identification.starts_with(b"\x01vorbis")||!coded.comment.starts_with(b"\x03vorbis")||!coded.setup.starts_with(b"\x05vorbis"){return Err(bad("Vorbis backend header order"))}
  if coded.identification[11]!=p.ch as u8||coded.identification[12..16]!=p.rate.to_le_bytes()||coded.identification[28]!=0x99{return Err(bad("Vorbis backend identification profile"))}
  let extra=lace_vorbis_headers(&coded.identification,&coded.comment,&coded.setup);if extra.len()>MAX_HEADER{return Err(cap("Vorbis config extent"))}
  let mut queue=VecDeque::new();let mut prev=0u64;for (i,(data,g)) in coded.audio.into_iter().enumerate(){
   if data.is_empty()||data.len()>MAX_PACKET||data[0]&1!=0||g!=i as u64*SAMPLE_STEP as u64{return Err(bad("Vorbis packet granule or extent"))}
   let pts=Timestamp::new(origin.checked_add(prev as i64).ok_or_else(||bad("Vorbis PTS overflow"))?,p.base);let mut annotations=PacketAnnotations::default();if i==0{annotations.push_side(SideData{kind:SideDataKind::CodecConfiguration,data:SharedBytes::copy_from_slice(&self.budget,&extra)?})?;}
   queue.push_back(Packet::new(stream,epoch,SharedBytes::copy_from_slice(&self.budget,&data)?,PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(Timestamp::new((g-prev) as i64,p.base)),..Default::default()},annotations)?);prev=g;
  }
  self.rows.clear();self.queue=queue;self.done=true;Ok(())
 }
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.p,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Profile::probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(Session::new(Profile::probe(c).ok_or_else(||no("Vorbis encode profile"))?,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new("rust.oxideav-vorbis.vorbis.encode".into(),"vorbis".into(),vec![],MediaKind::Audio,Operation::Encode,Provider::NativeRust,"0.0.12".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())}
fn unlace(extra:&[u8])->Result<(&[u8],&[u8],&[u8])>{if extra.first()!=Some(&2){return Err(bad("Vorbis header lacing"))}let mut x=&extra[1..];let mut lens=[0usize;2];for l in &mut lens{loop{let (&v,tail)=x.split_first().ok_or_else(||bad("Vorbis header lacing extent"))?;x=tail;*l=l.checked_add(v as usize).ok_or_else(||bad("Vorbis header lacing overflow"))?;if v!=255{break}}}let (id,tail)=x.split_at_checked(lens[0]).ok_or_else(||bad("Vorbis id extent"))?;let (comment,setup)=tail.split_at_checked(lens[1]).ok_or_else(||bad("Vorbis comment extent"))?;Ok((id,comment,setup))}
/// Qualification only: encode through the actual raw packet SPI, then an independent
/// container layer (oxideav-ogg) wraps the returned packets and headers for FFmpeg decode.
pub fn fixture_encode(rate:u32,ch:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let p=Profile::new(rate,ch).ok_or_else(||no("Vorbis fixture profile"))?;let stride=ch as usize*4;let n=input.len()/stride;if input.len()%stride!=0||n<MIN_SAMPLES||n>MAX_SAMPLES||n%SAMPLE_STEP!=0{return Err(bad("Vorbis fixture sample extent"))}let budget=MemoryBudget::new(MAX_INPUT*16);
 let s=StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"vorbis",StreamOptions{time_base:Some(p.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::F32Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?;
 let cfg=OpenConfig::new(s,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)?;let catalog=crate::catalog(&budget)?;let selected=catalog.select(&cfg)?;if selected.capability().id()!="rust.oxideav-vorbis.vorbis.encode"{return Err(state("wrong Vorbis encoder provider"))}let Instance::Encode(mut enc)=selected.open()?.instance else{return Err(state("Vorbis fixture encoder missing"))};
 for (i,row) in input.chunks_exact(stride*SAMPLE_STEP).enumerate(){let t=pts.checked_add((i*SAMPLE_STEP) as i64).ok_or_else(||bad("Vorbis fixture clock overflow"))?;let f=Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(t,p.base)),AudioDesc{rate,channels:p.layout(),samples_per_channel:SAMPLE_STEP,packing:PcmLayout::Interleaved},SampleId::F32Le,SharedBytes::copy_from_slice(&budget,row)?,FrameAnnotations::new(Some(Timestamp::new(SAMPLE_STEP as i64,p.base)),Default::default())?)?);if !matches!(enc.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state("Vorbis fixture backpressure"))}if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("Vorbis unexpected output before finish"))}}
 enc.finish()?;let mut audio=Vec::new();let mut extra=Vec::new();let mut granule=0u64;loop{let q=match enc.pull()?{PullOutcome::Item(q)=>q,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("Vorbis fixture drain"))};let t=Timestamp::new(pts.checked_add(granule as i64).ok_or_else(||bad("Vorbis fixture PTS overflow"))?,p.base);if q.pts()!=Some(t)||q.dts()!=Some(t)||q.flags().corrupt||q.flags().discard{return Err(state("Vorbis fixture packet time"))}let dur=q.duration().ok_or_else(||state("Vorbis packet duration missing"))?;if dur.base()!=p.base||dur.ticks()!=if audio.is_empty(){0}else{SAMPLE_STEP as i64}{return Err(state("Vorbis fixture duration"))}
 if audio.is_empty(){let [x]=q.side_data() else{return Err(state("Vorbis config side data missing"))};if x.kind!=SideDataKind::CodecConfiguration{return Err(state("Vorbis config side data type"))}extra=x.data.as_slice().to_vec()}else if !q.side_data().is_empty(){return Err(state("Vorbis unexpected config"))}granule+=dur.ticks() as u64;audio.push((q.payload().as_slice().to_vec(),granule));}
 if granule!=n as u64||audio.len()!=n/SAMPLE_STEP+1{return Err(state("Vorbis fixture total granule"))}let (id,comment,setup)=unlace(&extra)?;mux_vorbis_stream(p.config().serial,id,comment,setup,&audio).map_err(|_|bad("Vorbis qualification Ogg mux failed"))
}
#[cfg(test)]
mod tests{
 use super::*;
 fn source(p:Profile,epoch:Epoch,t:i64,b:&MemoryBudget)->Frame{Frame::Audio(AudioFrame::with_typed_annotations(StreamId(3),epoch,Some(Timestamp::new(t,p.base)),AudioDesc{rate:p.rate,channels:p.layout(),samples_per_channel:SAMPLE_STEP,packing:PcmLayout::Interleaved},SampleId::F32Le,SharedBytes::copy_from_slice(b,&vec![0;SAMPLE_STEP*4*p.ch as usize]).unwrap(),FrameAnnotations::new(Some(Timestamp::new(SAMPLE_STEP as i64,p.base)),Default::default()).unwrap()).unwrap())}
 #[test]fn lifecycle_and_preroll(){let p=Profile::new(48000,1).unwrap();let b=MemoryBudget::new(256*1024);let mut s=Session::new(p,b.clone());assert!(s.submit(&source(p,Epoch(0),i64::MAX-100,&b)).is_err());assert!(s.rows.is_empty());
 let f=source(p,Epoch(0),-1,&b);assert_eq!(s.submit(&f).unwrap(),SubmitStatus::Accepted);assert!(s.submit(&f).is_err());assert_eq!(s.samples,256);assert!(matches!(s.receive().unwrap(),PullOutcome::NeedInput));assert!(s.finish().is_err());assert!(!s.done);
 for i in 1..4{assert_eq!(s.submit(&source(p,Epoch(0),-1+(i*SAMPLE_STEP) as i64,&b)).unwrap(),SubmitStatus::Accepted)}s.finish().unwrap();let PullOutcome::Item(prime)=s.receive().unwrap()else{panic!("missing primer")};assert_eq!(prime.pts(),Some(Timestamp::new(-1,p.base)));assert_eq!(prime.duration(),Some(Timestamp::new(0,p.base)));assert_eq!(prime.side_data()[0].kind,SideDataKind::CodecConfiguration);assert!(s.submit(&f).is_err());
 for i in 0..4{let PullOutcome::Item(q)=s.receive().unwrap()else{panic!("missing audio")};assert_eq!(q.pts(),Some(Timestamp::new(-1+(i*SAMPLE_STEP) as i64,p.base)));assert_eq!(q.duration(),Some(Timestamp::new(SAMPLE_STEP as i64,p.base)));assert!(q.side_data().is_empty())}assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));s.discard(Epoch(1)).unwrap();assert_eq!(s.samples,0);assert!(s.origin.is_none());assert_eq!(s.submit(&source(p,Epoch(1),5,&b)).unwrap(),SubmitStatus::Accepted);assert!(matches!(s.receive().unwrap(),PullOutcome::NeedInput))}
 #[test]fn quota_and_empty_flush(){let p=Profile::new(44100,1).unwrap();let b=MemoryBudget::new(1024);let f=source(p,Epoch(0),0,&b);let mut s=Session::new(p,b.clone());assert!(s.submit(&f).is_err());assert!(s.origin.is_none());assert_eq!(s.samples,0);s.finish().unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));}
}
