//! CD-ROM XA 4-bit ADPCM. One 2304-byte sound payload (18 groups;
//! no CD-sector/container data), normal mono/stereo at 18.9 or 37.8 kHz.
//! Canonical duplicated parameter bytes and filters 0..3, scales 0..12.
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

const ID:&str="native.adpcm_xa.decode";
const MAX_BLOCKS:usize=1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}

fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked XA rate")}

#[derive(Clone,Copy)]struct Profile{rate:u32,ch:u16}
impl Profile{
 fn new(rate:u32,ch:u16)->Option<Self>{if !matches!(rate,18900|37800)||!matches!(ch,1|2){return None}Some(Self{rate,ch})}
 fn duration(self)->i64{4032/i64::from(self.ch)}
 fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
}
fn probe(c:&OpenConfig)->Option<Profile>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="adpcm_xa"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let fmt=Profile::new(a.sample_rate_hz?,a.channels?)?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(fmt.rate))&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some(fmt)
}
type History=[[i32;2];2];
struct Session{p:Profile,budget:MemoryBudget,hist:History,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(p:Profile,budget:MemoryBudget)->Self{Self{p,budget,hist:[[0;2];2],out:None,next:None,drain:false}}}
fn predictor(b:&[u8],ch:u16,mut hist:History)->Result<(History,[u8;8064])>{
 if b.len()!=2304{return Err(bad("XA complete 18-group payload required"))}
 let mut raw=[0;8064];let lanes=usize::from(ch);
 for (g,group) in b.chunks_exact(128).enumerate(){
  if group[..4]!=group[4..8]||group[8..12]!=group[12..16]{return Err(bad("XA duplicated parameter mismatch"))}
  for u in 0..8 {
   let h=group[4+u];if h>>4>3||h&15>12{return Err(bad("XA unsupported filter/shift"))}
   let (a,c)=[(0,0),(60,0),(115,-52),(98,-55)][usize::from(h>>4)];
   let ch=u%lanes;let shift=h&15;
   for i in 0..28 {
    let v=(group[16+i*4+u/2]>>(4*(u%2)))&15;
    let delta=(i32::from((v as i8)<<4>>4)<<12)>>shift;
    let x=(delta+((hist[ch][0]*a+hist[ch][1]*c+32)>>6)).clamp(-32768,32767);
    hist[ch]=[x,hist[ch][0]];
    let pos=(g*224+(u/lanes*28+i)*lanes+ch)*2;
    raw[pos..pos+2].copy_from_slice(&(x as i16).to_le_bytes());
   }
  }
 }
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("XA decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();if b.len()!=2304{return Err(bad("XA frame extent or prefix"))}
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("XA packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("XA PTS required"))?;
  if pts.base()!=clock(self.p.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(self.p.duration(),clock(self.p.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("XA clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(self.p.duration()).ok_or_else(||bad("XA clock overflow"))?;
  if 8064>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("XA PCM quota"))}
  let (hist,raw)=predictor(b,self.p.ch,self.hist)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.p.rate,channels:self.p.layout(),samples_per_channel:self.p.duration() as usize,packing:PcmLayout::Interleaved},
   SampleId::S16Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.hist=hist;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.p,self.budget.clone());Ok(())}
}

struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(Session::new(probe(c).ok_or_else(||no("XA profile required"))?,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"adpcm_xa".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}

fn config(p:Profile)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"adpcm_xa",StreamOptions{time_base:Some(clock(p.rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(p.rate),channels:Some(p.ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,p:Profile,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(p.rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(p.duration(),clock(p.rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let p=Profile::new(rate,channels).ok_or_else(||no("XA rate/channels"))?;
 if input.is_empty()||input.len()%2304!=0||input.len()/2304>MAX_BLOCKS{return Err(bad("XA fixture exact whole frames required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(p)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("XA fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("XA decode missing"))};
 let mut raw=Vec::new();
 for(i,b)in input.chunks_exact(2304).enumerate(){
  let t=pts.checked_add(i as i64*p.duration()).ok_or_else(||bad("XA PTS overflow"))?;
  match dec.push(packet(&budget,p,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("XA unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("XA missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(p.duration(),clock(p.rate))){return Err(state("XA decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("XA PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("XA unexpected output"))}
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("XA unexpected drain"))}Ok(raw)
}


#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn pressure_corruption_and_reset(){
 let fmt=Profile::new(37800,2).unwrap();let b=MemoryBudget::new(8064);let i=MemoryBudget::new(1<<15);let mut s=Session::new(fmt,b.clone());
 let mut dat=[0;2304];for g in dat.chunks_exact_mut(128){g[..16].fill(0x20);g[16..].fill(0x87)}
 let p=|t|packet(&i,fmt,t,&dat).unwrap();s.submit(&p(0)).unwrap();
 assert!(matches!(s.submit(&p(2016)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(s.submit(&p(2016)).is_err());drop(a);assert!(s.submit(&p(2017)).is_err());
 let mut corrupt=dat;corrupt[17*128]^=1;assert!(s.submit(&packet(&i,fmt,2016,&corrupt).unwrap()).is_err());
 s.submit(&p(2016)).unwrap();s.discard(Epoch(1)).unwrap();s.submit(&p(100)).unwrap();
 let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
}
