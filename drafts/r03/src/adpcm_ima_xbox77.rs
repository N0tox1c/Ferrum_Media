//! Native Xbox IMA ADPCM independent 36-byte/lane blocks.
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

const ID:&str="native.adpcm_ima_xbox.decode";
const MAX_PACKET_BYTES:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,22050|24000|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked Xbox IMA rate")}
fn probe(c:&OpenConfig)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="adpcm_ima_xbox"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&matches!(a.channels,Some(1|2))&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,budget:MemoryBudget,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,out:None,next:None,drain:false}}}
// Derived from pinned FFmpeg 9.1 synthetic authored Xbox WAVE (tag 0x69
// and extensible channel mask) forced-decoder probes. IMA single-product
// arithmetic. The header sample is emitted; 63 residual codes follow.
// The final upper nibble is padding and deliberately ignored.
#[derive(Clone,Copy,Default)]
struct Channel{sample:i32,index:usize}
impl Channel{fn next(&mut self,code:u8)->i16{
 let m=usize::from(code&7);let step=crate::ima::STEP[self.index];
 // This profile truncates the single complete product.
 let delta=((2*m as i32+1)*step)>>3;
 self.sample=(self.sample+if code&8==0{delta}else{-delta}).clamp(-32768,32767);
 self.index=(self.index as i32+[-1,-1,-1,-1,2,4,6,8][m]).clamp(0,88) as usize;
 self.sample as i16
}}
fn geometry(b:&[u8],ch:usize)->Result<usize>{
 if !matches!(ch,1|2)||b.is_empty()||b.len()>MAX_PACKET_BYTES||b.len()%(36*ch)!=0{return Err(bad("Xbox IMA exact whole blocks required"))}
 Ok(b.len()/(36*ch)*64)
}
fn predictor(b:&[u8],ch:usize)->Result<Vec<u8>>{
 let n=geometry(b,ch)?;let mut pcm=Vec::with_capacity(n*ch*2);
 for block in b.chunks_exact(36*ch){
  let mut states=[Channel::default();2];let mut lanes=[[0i16;64];2];
  for (c,h) in block[..4*ch].chunks_exact(4).enumerate(){
   if h[2]>88||h[3]!=0{return Err(bad("Xbox IMA initial index/reserved byte"))}
   let sample=i16::from_le_bytes([h[0],h[1]]);
   states[c]=Channel{index:usize::from(h[2]),sample:i32::from(sample)};
   lanes[c][0]=sample;
  }
  for (g,group) in block[4*ch..].chunks_exact(4*ch).enumerate(){
   for (c,p) in group.chunks_exact(4).enumerate(){
    for (i,&v) in p.iter().enumerate(){
     for (j,q) in [v&15,v>>4].into_iter().enumerate(){
      let dest=1+g*8+2*i+j;
      if dest<64{lanes[c][dest]=states[c].next(q);}
     }
    }
   }
  }
  for i in 0..64{for lane in &lanes[..ch]{pcm.extend_from_slice(&lane[i].to_le_bytes());}}
 }
 Ok(pcm)
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("Xbox IMA decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);let n=geometry(b,ch)?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("Xbox IMA packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("Xbox IMA PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("Xbox IMA clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("Xbox IMA clock overflow"))?;
  if n*ch*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("Xbox IMA PCM quota"))}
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
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=probe(c).ok_or_else(||no("Xbox IMA profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"adpcm_ima_xbox".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"adpcm_ima_xbox",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,ch:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(geometry(bytes,ch)? as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||!matches!(channels,1|2){return Err(no("Xbox IMA mono/stereo and fixed sample rates only"))}
 let ch=channels as usize;if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("Xbox IMA input extent"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("Xbox IMA fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("Xbox IMA decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 let mut left=input;
 while !left.is_empty(){
  // Fixture-only LE16 packet-length prefix, not part of codec wire format.
  if left.len()<2{return Err(bad("Xbox IMA truncated fixture length"))}
  let size=u16::from_le_bytes([left[0],left[1]]) as usize;
  if size>left.len()-2{return Err(bad("Xbox IMA truncated packet"))}
  let (b,rest)=left[2..].split_at(size);left=rest;
  let n=geometry(b,ch)?;
  match dec.push(packet(&budget,rate,ch,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("Xbox IMA unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("Xbox IMA missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("Xbox IMA decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("Xbox IMA PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("Xbox IMA unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("Xbox IMA PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("Xbox IMA unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn mono()->Vec<u8>{let mut a=vec![100,0,0,0,0x71];a.resize(36,0);a}
 #[test]fn anchor_and_padding(){
  let b=mono();let raw=predictor(&b,1).unwrap();
  assert_eq!(raw[..6],[100,0,102,0,115,0]);assert_eq!(raw.len(),128);
  let mut pad=b.clone();pad[35]|=0xf0;assert_eq!(predictor(&pad,1).unwrap(),raw);
  let two=[b.clone(),pad].concat();assert_eq!(predictor(&two,1).unwrap(),[raw.clone(),raw].concat());
  let mut invalid=b.clone();invalid[2]=89;assert!(predictor(&invalid,1).is_err());invalid[2]=0;invalid[3]=1;assert!(predictor(&invalid,1).is_err());
  assert!(predictor(&b[..35],1).is_err());assert!(predictor(&b,2).is_err());
 }
 #[test]fn pressure_and_packet_restart(){
  let b=MemoryBudget::new(128);let i=MemoryBudget::new(1024);
  let mut s=Session::new(24000,1,b);let wire=mono();let p=|t|packet(&i,24000,1,t,&wire).unwrap();
  s.submit(&p(0)).unwrap();assert!(matches!(s.submit(&p(64)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
  assert!(s.submit(&p(64)).is_err());drop(a);assert!(s.submit(&p(63)).is_err());
  s.submit(&p(64)).unwrap();let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};assert_eq!(a.bytes(),first);
 }
}
