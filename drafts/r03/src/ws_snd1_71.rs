//! Native SND1 DPCM audio packets; each packet resets unsigned 8-bit predictor.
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

const ID:&str="native.ws_snd1.decode";
const MAX_PACKET_BYTES:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,11025|22050)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked SND1 rate")}
fn probe(c:&OpenConfig)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="ws_snd1"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&matches!(a.channels,Some(1))&&a.sample_id==Some(SampleId::U8)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,budget:MemoryBudget,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,out:None,next:None,drain:false}}}
// Wire geometry and command classes are documented in Valery V. Anisimovsky's
// original reverse-engineering description of Westwood ADPCM Audio,
// https://wiki.multimedia.cx/index.php/Westwood_ADPCM_Audio
// This implementation uses a strict cursor and exact input/output extents.
fn geometry(b:&[u8],ch:usize)->Result<usize>{
 if ch!=1||b.len()<5||b.len()>MAX_PACKET_BYTES{return Err(bad("SND1 packet extent"))}
 let out=u16::from_le_bytes([b[0],b[1]]) as usize;
 let coded=u16::from_le_bytes([b[2],b[3]]) as usize;
 if out==0||out>MAX_PACKET_BYTES||coded!=b.len()-4{return Err(bad("SND1 declared extent"))}
 Ok(out)
}
fn predictor(b:&[u8],ch:usize)->Result<Vec<u8>>{
 let n=geometry(b,ch)?;let mut src=&b[4..];
 // Equal lengths signify a literal packet, independent of byte prefixes.
 if src.len()==n{return Ok(src.to_vec())}
 let mut pcm=Vec::with_capacity(n);let mut current=128i16;
 // 4-bit transfer values from format description; checker sweeps all codes.
 let table=[-9,-8,-6,-5,-4,-3,-2,-1,0,1,2,3,4,5,6,8];
 while let Some((&cmd,rest))=src.split_first(){
  src=rest;let run=usize::from(cmd&63)+1;let class=cmd>>6;
  let (input,output)=match class{
   0=>(run,run*4),1=>(run,run*2),2 if cmd&32!=0=>(0,1),2=>(run,run),_=>(0,run),
  };
  if src.len()<input||pcm.len()+output>n{return Err(bad("SND1 command exceeds declared extent"))}
  let (values,next)=src.split_at(input);src=next;
  match class {
   0|1=>{
    let width=if class==0{2}else{4};
    let fields=8/width;let mask=(1u8<<width)-1;
    for &byte in values{
     for f in 0..fields{
      let q=(byte>>(width*f))&mask;
      let delta=if width==2 {i16::from(q)-2}else{table[usize::from(q)]};
      current=(current+delta).clamp(0,255);pcm.push(current as u8);
     }
    }
   },
   2 if cmd&32!=0=>{
    let sign=((cmd&31)<<3) as i8;
    current=(current+i16::from(sign>>3)).clamp(0,255);pcm.push(current as u8);
   },
   2=>{pcm.extend_from_slice(values);current=i16::from(*values.last().unwrap());},
   _=>pcm.resize(pcm.len()+output,current as u8)
  }
 }
 if pcm.len()!=n{return Err(bad("SND1 output count mismatch"))}
 Ok(pcm)
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("SND1 decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);let n=geometry(b,ch)?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("SND1 packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("SND1 PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("SND1 clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("SND1 clock overflow"))?;
  if n*ch>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("SND1 PCM quota"))}
  let raw=predictor(b,ch)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:ChannelLayout::Mono,samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::U8,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.channels,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=probe(c).ok_or_else(||no("SND1 profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"ws_snd1".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"ws_snd1",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::U8),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,ch:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(geometry(bytes,ch)? as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||channels!=1{return Err(no("SND1 mono and fixed sample rates only"))}
 let ch=channels as usize;if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("SND1 input extent"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("SND1 fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("SND1 decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 let mut left=input;
 while !left.is_empty(){
  // Fixture-only LE16 packet-length prefix, not part of codec wire format.
  if left.len()<2{return Err(bad("SND1 truncated fixture length"))}
  let size=u16::from_le_bytes([left[0],left[1]]) as usize;
  if size>left.len()-2{return Err(bad("SND1 truncated packet"))}
  let (b,rest)=left[2..].split_at(size);left=rest;
  let n=geometry(b,ch)?;
  match dec.push(packet(&budget,rate,ch,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("SND1 unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("SND1 missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("SND1 decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("SND1 PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("SND1 unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("SND1 PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("SND1 unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn chunk(n:usize,data:&[u8])->Vec<u8>{let mut b=Vec::new();b.extend((n as u16).to_le_bytes());b.extend((data.len() as u16).to_le_bytes());b.extend(data);b}
 #[test]fn literal_commands_and_extent(){
  assert_eq!(predictor(&chunk(3,&[0x01,0xff,0xaf]),1).unwrap(),[1,255,175]);
  assert_eq!(predictor(&chunk(4,&[0,0b11100100]),1).unwrap(),[126,125,125,126]);
  assert_eq!(predictor(&chunk(6,&[0x40,0xf0,0xc3]),1).unwrap(),[119,127,127,127,127,127]);
  assert_eq!(predictor(&chunk(5,&[0x80,253,0xaf,0xc2]),1).unwrap(),[253;1].into_iter().chain([255;4]).collect::<Vec<_>>());
  assert!(predictor(&chunk(3,&[0,1]),1).is_err());assert!(predictor(&chunk(8,&[0,1]),1).is_err());
  assert!(predictor(&chunk(4,&[1,1]),1).is_err());
 }
 #[test]fn pressure_and_packet_restart(){
  let b=MemoryBudget::new(4);let i=MemoryBudget::new(1024);
  let mut s=Session::new(22050,1,b);let wire=chunk(4,&[0,0b11100100]);
  let p=|t|packet(&i,22050,1,t,&wire).unwrap();
  s.submit(&p(0)).unwrap();assert!(matches!(s.submit(&p(4)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
  assert!(s.submit(&p(4)).is_err());drop(a);assert!(s.submit(&p(3)).is_err());
  s.submit(&p(4)).unwrap();let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};assert_eq!(a.bytes(),first);
 }
}
