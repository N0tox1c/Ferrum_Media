//! EA IMA EACS anchored and SEAD zero-initialized headerless 4-bit stereo/mono.
//! Complete nibble pairs, bounded PCM; EACS count and history in each packet,
//! SEAD has persistent history and requires contiguous timestamps within epoch.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
const MAX_PCM:usize=4096;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn limit(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
#[derive(Clone,Copy,PartialEq,Eq)]enum Wire{Eacs,Sead}
impl Wire{fn codec(self)->&'static str{match self{Self::Eacs=>"adpcm_ima_ea_eacs",Self::Sead=>"adpcm_ima_ea_sead"}}fn shift(self)->u32{if self==Self::Eacs{3}else{6}}}
#[derive(Clone,Copy,Default,Debug,Eq,PartialEq)]struct Lane{sample:i32,index:usize}
impl Lane{fn advance(&mut self,code:u8,wire:Wire)->i16{let n=usize::from(code&7);let step=crate::ima::STEP[self.index];let delta=((2*n as i32+1)*step)>>wire.shift();self.sample=(self.sample+if code&8==0{delta}else{-delta}).clamp(-32768,32767);self.index=(self.index as i32+[-1,-1,-1,-1,2,4,6,8][n]).clamp(0,88)as usize;self.sample as i16}}
type History=[Lane;2];
fn u32le(x:&[u8])->u32{u32::from_le_bytes([x[0],x[1],x[2],x[3]])}
struct Block<'a>{body:&'a[u8],history:History,n:usize}
impl<'a> Block<'a>{fn parse(input:&'a[u8],ch:usize,wire:Wire,mut history:History)->Result<Self>{
 if !matches!(ch,1|2){return Err(no("EA IMA mono/stereo only"))}
 let header=if wire==Wire::Eacs{4+8*ch}else{0};if input.len()<=header{return Err(bad("EA IMA missing header/payload"))}
 let body=&input[header..];if body.len()>MAX_PCM/4{return Err(limit("EA IMA PCM cap"))}let n=body.len()*2/ch;
 if wire==Wire::Eacs{
  if u32le(&input[..4])!=n as u32{return Err(bad("EACS declared sample count"))}
  for (c,h) in history.iter_mut().enumerate().take(ch){let index=u32le(&input[4+4*c..]);let sample=u32le(&input[4+4*ch+4*c..])as i32;
   if index>88||!(-32768..=32767).contains(&sample){return Err(bad("EACS initial predictor/index"))}*h=Lane{sample,index:index as usize};}
 }
 Ok(Self{body,history,n})
}
 fn decode(self,ch:usize,wire:Wire,out:&mut[u8])->History{let mut h=self.history;for (&b,dst) in self.body.iter().zip(out.chunks_exact_mut(4)){dst[..2].copy_from_slice(&h[0].advance(b>>4,wire).to_le_bytes());dst[2..].copy_from_slice(&h[ch-1].advance(b&15,wire).to_le_bytes());}h}
}
#[derive(Clone,Copy)]struct Format{wire:Wire,rate:u32,ch:u16,clock:TimeBase}
impl Format{fn probe(c:&OpenConfig,wire:Wire)->Option<Self>{let s=c.stream();if c.direction()!=Direction::Decode||s.kind()!=MediaKind::Audio||s.codec_name()!=wire.codec()||c.threads()!=1||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let rate=a.sample_rate_hz.filter(|r|matches!(r,8000|22050|44100|48000))?;let ch=a.channels.filter(|c|matches!(c,1|2))?;let clock=TimeBase::new(1,rate).ok()?;if s.time_base()!=Some(clock)||a.sample_id!=Some(SampleId::S16Le)||a.packing!=Some(SamplePacking::Interleaved)||p.coding!=Default::default(){return None}Some(Self{wire,rate,ch,clock})}}
struct Session{format:Format,budget:MemoryBudget,history:History,next:Option<(StreamId,Epoch,i64)>,pending:Option<Frame>,drain:bool}
impl Session{fn new(format:Format,budget:MemoryBudget)->Self{Self{format,budget,history:Default::default(),next:None,pending:None,drain:false}}}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(MediaError::new(ErrorKind::InvalidState,"EA IMA draining"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
  if p.flags().corrupt||p.flags().discard||p.position().is_some()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("EA IMA packet annotations"))}
  let f=self.format;let block=Block::parse(p.payload().as_slice(),usize::from(f.ch),f.wire,self.history)?;let n=block.n;let len=block.body.len()*4;
  let pts=p.pts().ok_or_else(||bad("EA IMA PTS required"))?;let dur=Timestamp::new(n as i64,f.clock);
  if pts.base()!=f.clock||p.duration()!=Some(dur)||p.dts().is_some_and(|t|t!=pts)||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("EA IMA sample clock or SEAD history discontinuity"))}
  let stop=pts.ticks().checked_add(n as i64).ok_or_else(||bad("EA IMA clock overflow"))?;let mut scratch=[0u8;MAX_PCM];let history=block.decode(usize::from(f.ch),f.wire,&mut scratch[..len]);
  let bytes=SharedBytes::copy_from_slice(&self.budget,&scratch[..len])?;let desc=AudioDesc{rate:f.rate,channels:if f.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved};
  let frame=AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),desc,SampleId::S16Le,bytes,FrameAnnotations::new(Some(dur),Default::default())?)?;
  self.pending=Some(Frame::Audio(frame));if f.wire==Wire::Sead{self.history=history;self.next=Some((p.stream(),p.epoch(),stop));}Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.format,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget,Wire);
impl DecodeFactory for Native{fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Format::probe(c,self.1).is_some(){Support::Supported}else{Support::Unsupported})}fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(Session::new(Format::probe(c,self.1).ok_or_else(||no("EA IMA profile"))?,self.0.clone())))}}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for wire in [Wire::Eacs,Wire::Sead]{b.register(Capability::new(format!("native.{}.decode",wire.codec()),wire.codec().into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone(),wire))))?;}Ok(())}
#[cfg(test)]mod tests{use super::*;
#[test]fn anchors_rounding_and_state(){let mut q=[0u8;16];q[..4].copy_from_slice(&8u32.to_le_bytes());q[12..].copy_from_slice(&[0x12,0x34,0x56,0x78]);let mut raw=[0;16];Block::parse(&q,1,Wire::Eacs,Default::default()).unwrap().decode(1,Wire::Eacs,&mut raw);let expected:[i16;8]=[2,6,12,19,31,52,95,89];assert_eq!(raw,expected.into_iter().flat_map(i16::to_le_bytes).collect::<Vec<_>>().as_slice());for ch in [1,2]{let mut whole=[0;16];let mut split=[0;16];Block::parse(&q[12..],ch,Wire::Sead,Default::default()).unwrap().decode(ch,Wire::Sead,&mut whole);let h=Block::parse(&q[12..14],ch,Wire::Sead,Default::default()).unwrap().decode(ch,Wire::Sead,&mut split[..8]);Block::parse(&q[14..],ch,Wire::Sead,h).unwrap().decode(ch,Wire::Sead,&mut split[8..]);assert_eq!(whole,split)}}
#[test]fn sead_clock_budget_reset(){let clock=TimeBase::new(1,8000).unwrap();let budget=MemoryBudget::new(8);let input_budget=MemoryBudget::new(32);let mut s=Session::new(Format{wire:Wire::Sead,rate:8000,ch:1,clock},budget);let make=|t,bytes:&[u8]|Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&input_budget,bytes).unwrap(),fm_core::packet::PacketHeader{pts:Some(Timestamp::new(t,clock)),duration:Some(Timestamp::new(4,clock)),..Default::default()},Default::default()).unwrap();let a=make(0,&[0x77,0x77]);let b=make(4,&[0x77,0x77]);assert!(matches!(s.submit(&a).unwrap(),SubmitStatus::Accepted));assert!(matches!(s.submit(&b).unwrap(),SubmitStatus::NeedOutput));let PullOutcome::Item(Frame::Audio(f))=s.receive().unwrap()else{panic!()};let first=f.bytes().to_vec();let h=s.history;assert!(s.submit(&b).is_err());assert!(s.submit(&make(5,&[0x77,0x77])).is_err());assert_eq!(s.history,h);drop(f);assert!(matches!(s.submit(&b).unwrap(),SubmitStatus::Accepted));s.discard(Epoch(1)).unwrap();s.submit(&a).unwrap();let PullOutcome::Item(Frame::Audio(f))=s.receive().unwrap()else{panic!()};assert_eq!(f.bytes(),first);}
}
