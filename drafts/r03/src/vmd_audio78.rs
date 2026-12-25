//! Native Sierra VMD 16-bit DPCM type-1 audio packets.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder, PullOutcome, SubmitStatus, PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::stream::StreamOptions;

const ID:&str="native.vmdaudio.decode";
const MAX_PACKET_BYTES:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,22050|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked VMD rate")}
fn probe(c:&OpenConfig)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="vmdaudio"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&matches!(a.channels,Some(1|2))&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,budget:MemoryBudget,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,out:None,next:None,drain:false}}}
// The 16-byte VMD frame-record layout is documented by Mike Melanson and
// Vladimir Gneushev in https://multimedia.cx/vmd-format.txt (2004). Delta
// magnitudes independently measured through synthetic zero-anchor VMD files
// against the pinned FFmpeg 9.1 executable. One complete compressed block
// per frame record, normal audio flag; no silence/multi-block frames.
const DELTA:[i32;128]=[0, 8, 16, 32, 48, 64, 80, 96, 112, 128, 144, 160, 176, 192, 208, 224, 240, 256, 272, 288, 304, 320, 336, 352, 368, 384, 400, 416, 432, 448, 464, 480, 496, 512, 520, 528, 536, 544, 552, 560, 568, 576, 584, 592, 600, 608, 616, 624, 632, 640, 648, 656, 664, 672, 680, 688, 696, 704, 712, 720, 728, 736, 744, 752, 760, 768, 776, 784, 792, 800, 808, 816, 824, 832, 840, 848, 856, 864, 872, 880, 888, 896, 904, 912, 920, 928, 936, 944, 952, 960, 968, 976, 984, 992, 1000, 1008, 1016, 1024, 1088, 1152, 1216, 1280, 1344, 1408, 1472, 1536, 1600, 1664, 1728, 1792, 1856, 1920, 1984, 2048, 2304, 2560, 2816, 3072, 3328, 3584, 3840, 4096, 5120, 6144, 7168, 8192, 12288, 16384];
fn geometry(b:&[u8],ch:usize)->Result<usize>{
 if !matches!(ch,1|2)||b.len()<16+2*ch||b.len()>MAX_PACKET_BYTES{return Err(bad("VMD complete block extent"))}
 let head=&b[..16];let len=u32::from_le_bytes(head[2..6].try_into().unwrap()) as usize;
 if head[0]!=1||head[1]!=0||head[6]!=1||head[7..].iter().any(|&v|v!=0)||len!=b.len()-16||len%ch!=0{return Err(bad("VMD normal frame record and exact extent required"))}
 Ok(len/ch-1)
}
fn predictor(b:&[u8],ch:usize)->Result<Vec<u8>>{
 let n=geometry(b,ch)?;let mut pcm=Vec::with_capacity(n*ch*2);let mut hist=[0i32;2];
 for (c,lane) in b[16..16+2*ch].chunks_exact(2).enumerate(){
  hist[c]=i32::from(i16::from_le_bytes([lane[0],lane[1]]));pcm.extend_from_slice(lane);
 }
 for (i,&q) in b[16+2*ch..].iter().enumerate(){
  let c=i%ch;let magnitude=DELTA[usize::from(q&127)];
  hist[c]=(hist[c]+if q&128!=0{-magnitude}else{magnitude}).clamp(-32768,32767);
  pcm.extend_from_slice(&(hist[c] as i16).to_le_bytes());
 }
 Ok(pcm)
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("VMD decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);let n=geometry(b,ch)?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("VMD packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("VMD PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("VMD clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("VMD clock overflow"))?;
  if n*ch*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("VMD PCM quota"))}
  let raw=predictor(b,ch)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::S16Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.channels,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=probe(c).ok_or_else(||no("VMD profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"vmdaudio".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"vmdaudio",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,ch:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(geometry(bytes,ch)? as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||!matches!(channels,1|2){return Err(no("VMD mono/stereo and fixed sample rates only"))}
 let ch=channels as usize;if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("VMD input extent"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("VMD fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("VMD decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 let mut left=input;
 while !left.is_empty(){
  // Fixture-only LE16 packet-length prefix, not part of codec wire format.
  if left.len()<2{return Err(bad("VMD truncated fixture length"))}
  let size=u16::from_le_bytes([left[0],left[1]]) as usize;
  if size>left.len()-2{return Err(bad("VMD truncated packet"))}
  let (b,rest)=left[2..].split_at(size);left=rest;
  let n=geometry(b,ch)?;
  match dec.push(packet(&budget,rate,ch,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("VMD unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("VMD missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("VMD decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("VMD PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("VMD unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("VMD PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("VMD unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn packet_wire(d:&[u8])->Vec<u8>{let mut a=vec![0;16];a[0]=1;a[6]=1;a[2..6].copy_from_slice(&(d.len() as u32).to_le_bytes());a.extend_from_slice(d);a}
 #[test]fn anchors_scaling_and_bounds(){
  let wire=packet_wire(&[0x01,0,0xff,0xff,127,255,255,127]);
  let pcm=predictor(&wire,2).unwrap();
  let s:Vec<_>=pcm.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
  assert_eq!(s,[1,-1,16385,-16385,1,-1]);
  assert!(predictor(&wire[..23],2).is_err());let mut bad=wire;bad[6]=2;assert!(predictor(&bad,2).is_err());
 }
 #[test]fn pressure_and_packet_restart(){
  let b=MemoryBudget::new(8);let i=MemoryBudget::new(1024);
  let mut s=Session::new(22050,1,b);let wire=packet_wire(&[0,0,127,127,0]);let p=|t|packet(&i,22050,1,t,&wire).unwrap();
  s.submit(&p(0)).unwrap();assert!(matches!(s.submit(&p(4)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
  assert!(s.submit(&p(4)).is_err());drop(a);assert!(s.submit(&p(3)).is_err());
  s.submit(&p(4)).unwrap();let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};assert_eq!(a.bytes(),first);
 }
}
