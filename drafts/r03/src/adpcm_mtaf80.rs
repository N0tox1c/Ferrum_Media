//! Native Konami MTAF stereo adaptive differential audio.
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

const ID:&str="native.adpcm_mtaf.decode";
const MAX_PACKET_BYTES:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,22050|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked MTAF rate")}
fn probe(c:&OpenConfig)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="adpcm_mtaf"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&a.channels==Some(2)&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,budget:MemoryBudget,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,out:None,next:None,drain:false}}}
// Derived entirely from synthetic black-box probes with pinned FFmpeg 9.1:
// fixed-size stereo blocks in a WAVE forced-decoder transport. Each positive
// transfer value is measured from a zero predictor using the selected index
// and nibble; no source tables have been used.
const MAG:[[i32;8];32]=[[1, 5, 9, 13, 16, 20, 24, 28], [2, 6, 11, 15, 20, 24, 29, 33], [2, 7, 13, 18, 23, 28, 34, 39], [3, 9, 15, 21, 28, 34, 40, 46], [3, 11, 18, 26, 33, 41, 48, 56], [4, 13, 22, 31, 40, 49, 58, 67], [5, 16, 26, 37, 48, 59, 69, 80], [6, 19, 31, 44, 57, 70, 82, 95], [7, 22, 38, 53, 68, 83, 99, 114], [9, 27, 45, 63, 81, 99, 117, 135], [10, 32, 53, 75, 96, 118, 139, 161], [12, 38, 64, 90, 115, 141, 167, 193], [15, 45, 76, 106, 137, 167, 198, 228], [18, 54, 91, 127, 164, 200, 237, 273], [21, 65, 108, 152, 195, 239, 282, 326], [25, 77, 129, 181, 232, 284, 336, 388], [30, 92, 153, 215, 276, 338, 399, 461], [36, 109, 183, 256, 329, 402, 476, 549], [43, 130, 218, 305, 392, 479, 567, 654], [52, 156, 260, 364, 468, 572, 676, 780], [62, 186, 310, 434, 558, 682, 806, 930], [73, 221, 368, 516, 663, 811, 958, 1106], [87, 263, 439, 615, 790, 966, 1142, 1318], [104, 314, 523, 733, 942, 1152, 1361, 1571], [124, 374, 623, 873, 1122, 1372, 1621, 1871], [148, 445, 743, 1040, 1337, 1634, 1932, 2229], [177, 531, 885, 1239, 1593, 1947, 2301, 2655], [210, 632, 1053, 1475, 1896, 2318, 2739, 3161], [251, 753, 1255, 1757, 2260, 2762, 3264, 3766], [299, 897, 1495, 2093, 2692, 3290, 3888, 4486], [356, 1068, 1781, 2493, 3206, 3918, 4631, 5343], [424, 1273, 2121, 2970, 3819, 4668, 5516, 6365]];
fn geometry(b:&[u8],ch:usize)->Result<usize>{
 if ch!=2||b.len()<=16||b.len()>MAX_PACKET_BYTES||(b.len()-16)%2!=0{return Err(bad("MTAF exact stereo lane planes required"))}
 if b[..4].iter().any(|&v|v!=0)||b[10..12].iter().chain(&b[14..16]).any(|&v|v!=0){return Err(no("MTAF ancillary header fields excluded"))}
 Ok(b.len()-16)
}
fn predictor(b:&[u8],ch:usize)->Result<Vec<u8>>{
 let n=geometry(b,ch)?;let mut pcm=Vec::with_capacity(n*ch*2);
 let mut hist=[0i32;2];let mut ix=[0usize;2];
 for c in 0..2 {
  ix[c]=usize::from(u16::from_le_bytes([b[4+2*c],b[5+2*c]]));
  if ix[c]>31{return Err(bad("MTAF initial predictor index outside bounded profile"))}
  hist[c]=i32::from(i16::from_le_bytes([b[8+4*c],b[9+4*c]]));
 }
 let plane=n/2;
 for i in 0..plane {
  for shift in [0,4]{
   for c in 0..2{
    let code=(b[16+c*plane+i]>>shift)&15;let m=usize::from(code&7);let d=MAG[ix[c]][m];
    hist[c]=(hist[c]+if code&8==0{d}else{-d}).clamp(-32768,32767);
    ix[c]=(ix[c] as i32+[-1,-1,-1,-1,2,4,6,8][m]).clamp(0,31) as usize;
    pcm.extend_from_slice(&(hist[c] as i16).to_le_bytes());
   }
  }
 }
 Ok(pcm)
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("MTAF decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);let n=geometry(b,ch)?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("MTAF packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("MTAF PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("MTAF clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("MTAF clock overflow"))?;
  if n*ch*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("MTAF PCM quota"))}
  let raw=predictor(b,ch)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:ChannelLayout::Stereo,samples_per_channel:n,packing:PcmLayout::Interleaved},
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
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=probe(c).ok_or_else(||no("MTAF profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"adpcm_mtaf".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"adpcm_mtaf",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,ch:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(geometry(bytes,ch)? as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||channels!=2{return Err(no("MTAF stereo and fixed sample rates only"))}
 let ch=channels as usize;if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("MTAF input extent"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("MTAF fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("MTAF decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 let mut left=input;
 while !left.is_empty(){
  // Fixture-only LE16 packet-length prefix, not part of codec wire format.
  if left.len()<2{return Err(bad("MTAF truncated fixture length"))}
  let size=u16::from_le_bytes([left[0],left[1]]) as usize;
  if size>left.len()-2{return Err(bad("MTAF truncated packet"))}
  let (b,rest)=left[2..].split_at(size);left=rest;
  let n=geometry(b,ch)?;
  match dec.push(packet(&budget,rate,ch,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("MTAF unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("MTAF missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("MTAF decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("MTAF PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("MTAF unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("MTAF PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("MTAF unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn wire()->Vec<u8>{let mut a=vec![0;16];a.extend([0x71,0xf0]);a}
 #[test]fn recurrence_and_bounds(){
  let b=wire();let pcm=predictor(&b,2).unwrap();
  let s:Vec<_>=pcm.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
  assert_eq!(s,[5,1,33,-27]);
  let mut d=b.clone();d[4]=32;assert!(predictor(&d,2).is_err());d[4]=0;d[10]=1;assert!(predictor(&d,2).is_err());
  assert!(predictor(&b,1).is_err());assert!(predictor(&b[..17],2).is_err());
 }
 #[test]fn pressure_and_packet_restart(){
  let b=MemoryBudget::new(8);let i=MemoryBudget::new(1024);
  let mut s=Session::new(22050,2,b);let wire=wire();let p=|t|packet(&i,22050,2,t,&wire).unwrap();
  s.submit(&p(0)).unwrap();assert!(matches!(s.submit(&p(2)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
  assert!(s.submit(&p(2)).is_err());drop(a);assert!(s.submit(&p(1)).is_err());
  s.submit(&p(2)).unwrap();let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};assert_eq!(a.bytes(),first);
 }
}
