//! Bounded complete Shorten v2 S16LE streams, independently coded predictor decoder.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder, PullOutcome, SubmitStatus, PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::{AudioParams,CodecParams,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::stream::StreamOptions;

const ID:&str="native.shorten.decode";
const PROFILE:&str="shorten-v2-pcm16-whole";
pub const MAX_FIXTURE_BYTES:usize=128*1024;
const MAX_FRAMES:usize=16384;
const MAX_BLOCK:usize=2048;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}

// Wire grammar: https://fileformats.org/audio/lossless/shn/stream/
// https://fileformats.org/audio/lossless/shn/commands/
// https://fileformats.org/audio/lossless/shn/prediction/
// Polynomial predictors from Tony Robinson, CUED/F-INFENG/TR.156 (1994):
// https://tonyrobinson.com/_media/RobinsonCUED94.pdf
// This implementation uses only the described functional format and
// independent synthetic streams. No reference implementation code copied.
struct Bits<'a>{b:&'a[u8],i:usize}
impl Bits<'_>{
 fn left(&self)->usize{self.b.len()*8-self.i}
 fn take(&mut self,n:usize)->Result<u32>{
  if n>31||n>self.left(){return Err(bad("Shorten truncated bits"))}
  let mut v=0;for _ in 0..n{v=(v<<1)|u32::from((self.b[self.i/8]>>(7-self.i%8))&1);self.i+=1;}Ok(v)
 }
 fn uvar(&mut self,k:usize,max:u32)->Result<u32>{
  if k>30{return Err(no("Shorten Rice parameter"))}
  let mut q=0u32;
  while self.take(1)?==0{q+=1;if q>max>>k{return Err(bad("Shorten Rice value bound"))}}
  let v=(q<<k)|self.take(k)?;
  if v>max{return Err(bad("Shorten Rice value bound"))}Ok(v)
 }
 fn ulong(&mut self,max:u32)->Result<u32>{
  let n=self.uvar(2,24)? as usize;
  // Canonical long uses no unary zero prefix in its value part.
  if self.take(1)?!=1{return Err(bad("Shorten noncanonical long"))}
  let v=self.take(n)?;
  if v>max||n!=32-v.leading_zeros() as usize{return Err(bad("Shorten long extent"))}Ok(v)
 }
 fn svar(&mut self,k:usize,max:u32)->Result<i64>{
  let v=self.uvar(k+1,max)?;
  Ok(if v&1==0{i64::from(v>>1)}else{-1-i64::from(v>>1)})
 }
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Spec{rate:u32,ch:u16}
impl Spec{
 fn new(rate:u32,ch:u16)->Option<Self>{
  (matches!(rate,8000|16000|22050|32000|44100|48000|96000)&&matches!(ch,1|2)).then_some(Self{rate,ch})
 }
 fn clock(self)->TimeBase{TimeBase::new(1,self.rate).expect("checked Shorten rate")}
 fn stride(self)->usize{self.ch as usize*2}
 fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
}
#[derive(Clone,Copy,Debug)]
struct Header{frames:usize,block:usize,order:usize,means:usize}
fn u16le(x:&[u8])->u16{u16::from_le_bytes(x.try_into().unwrap())}
fn u32le(x:&[u8])->u32{u32::from_le_bytes(x.try_into().unwrap())}
fn begin(spec:Spec,b:&[u8])->Result<(Header,Bits<'_>)>{
 if b.len()<=5||b.len()>MAX_FIXTURE_BYTES||b[..5]!=*b"ajkg\x02"||(b.len()-5)%4!=0{return Err(no("Shorten exact v2 word-aligned stream required"))}
 let mut r=Bits{b:&b[5..],i:0};
 if r.ulong(10)?!=5||r.ulong(2)?!=u32::from(spec.ch){return Err(no("Shorten type/channels must be S16LH mono/stereo"))}
 let block=r.ulong(MAX_BLOCK as u32)? as usize;
 let order=r.ulong(8)? as usize;let means=r.ulong(8)? as usize;
 if block<3usize.max(order)||r.ulong(0)?!=0{return Err(no("Shorten bounded block/order and no skipped bytes"))}
 // Exactly one canonical, minimal WAVE PCM16 header, no metadata/trailer.
 if r.uvar(2,9)?!=9||r.uvar(5,44)?!=44{return Err(no("Shorten canonical WAVE header command"))}
 let mut w=[0u8;44];for x in &mut w{*x=r.uvar(8,255)? as u8;}
 let size=u32le(&w[40..44]) as usize;
 if &w[..4]!=b"RIFF"||Some(u32le(&w[4..8]) as usize)!=size.checked_add(36)||&w[8..16]!=b"WAVEfmt "
 ||u32le(&w[16..20])!=16||u16le(&w[20..22])!=1||u16le(&w[22..24])!=spec.ch
 ||u32le(&w[24..28])!=spec.rate||u32le(&w[28..32])!=spec.rate*spec.stride() as u32
 ||u16le(&w[32..34])!=spec.stride() as u16||u16le(&w[34..36])!=16||&w[36..40]!=b"data"
 ||size==0||size%spec.stride()!=0||size/spec.stride()>MAX_FRAMES{
  return Err(bad("Shorten WAVE PCM16 header mismatch or extent"))
 }
 Ok((Header{frames:size/spec.stride(),block,order,means},r))
}
fn decode(spec:Spec,b:&[u8])->Result<Vec<u8>>{
 let(h,mut r)=begin(spec,b)?;let mut block=h.block;let wrap=h.order.max(3);let ch=spec.ch as usize;
 let mut history=[[0i64;8];2];let mut avg=[[0i64;8];2];let mut raw=vec![0u8;h.frames*spec.stride()];
 let mut first=0usize;let mut lane=0usize;let mut shift=0usize;let mut commands=0usize;
 loop{
  commands+=1;if commands>h.frames*ch+64{return Err(bad("Shorten command limit"))}
  let command=r.uvar(2,9)?;
  match command{
   4=>{
    if lane!=0||first!=h.frames{return Err(bad("Shorten premature QUIT or incomplete channel round"))}
    if r.left()==0||r.left()>32||r.take(1)?!=1||r.take(r.left())?!=0{return Err(bad("Shorten word-stop padding"))}
    return Ok(raw)
   }
   5=>{
    if lane!=0{return Err(no("Shorten blocksize change inside channel round"))}
    let n=r.ulong(block as u32)? as usize;
    if n<wrap{return Err(no("Shorten blocksize below predictor history"))}block=n;
   }
   6=>{
    if lane!=0{return Err(no("Shorten bitshift change inside channel round"))}
    shift=r.uvar(2,15)? as usize;
   }
   0..=3|7|8=>{
    if first.checked_add(block).is_none_or(|n|n>h.frames){return Err(bad("Shorten PCM output exceeds declared frames"))}
    let m=if h.means==0{0}else{((avg[lane][..h.means].iter().sum::<i64>()+h.means as i64/2)/h.means as i64)>>shift};
    let k=if command==8{0}else{r.uvar(3,24)? as usize};
    let mut coeff=[0i64;8];
    let order=if command==7{
     let n=r.uvar(2,h.order as u32)? as usize;
     if n==0{return Err(no("Shorten QLPC order zero outside qualified profile"))}
     for c in &mut coeff[..n]{*c=r.svar(5,2048)?;if !(-1024..=1024).contains(c){return Err(no("Shorten QLPC coefficient bound"))}}n
    }else{0};
    let mut total=0i64;
    for j in 0..block{
     let hs=&history[lane];
     let pred=match command{
      0=>m,1=>hs[0],2=>2*hs[0]-hs[1],3=>3*(hs[0]-hs[1])+hs[2],
      7=>( (32+(0..order).map(|k|coeff[k]*(hs[k]-m)).sum::<i64>())>>5 )+m,
      _=>0
     };
     let v=if command==8{0}else{pred+r.svar(k,1<<29)?};
     // Refuse malformed streams whose reconstructed values cannot be
     // represented exactly as the declared PCM16 after bitshift.
     let pcm=i16::try_from(v<<shift).map_err(|_|bad("Shorten PCM16 prediction overflow"))?;
     let at=((first+j)*ch+lane)*2;raw[at..at+2].copy_from_slice(&pcm.to_le_bytes());
     total+=v;
     history[lane].copy_within(0..wrap-1,1);history[lane][0]=v;
    }
    if h.means>0{
     avg[lane].copy_within(0..h.means-1,1);
     avg[lane][0]=((total+block as i64/2)/block as i64)<<shift;
    }
    lane+=1;if lane==ch{lane=0;first+=block;}
   }
   _=>return Err(no("Shorten additional verbatim commands outside profile"))
  }
 }
}
fn probe(c:&OpenConfig)->Option<Spec>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="shorten"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let spec=Spec::new(a.sample_rate_hz?,a.channels?)?;
 (p.coding==(CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()})&&s.time_base()==Some(spec.clock())&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some(spec)
}
struct Session{spec:Spec,budget:MemoryBudget,out:Option<Frame>,seen:bool,drain:bool}
impl Session{fn new(spec:Spec,budget:MemoryBudget)->Self{Self{spec,budget,out:None,seen:false,drain:false}}}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("Shorten decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  if self.seen{return Err(state("Shorten complete stream requires reset"))}
  let b=p.payload().as_slice();let n=begin(self.spec,b)?.0.frames;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("Shorten packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("Shorten PTS required"))?;
  if pts.base()!=self.spec.clock()||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,self.spec.clock()))||pts.ticks().checked_add(n as i64).is_none(){return Err(bad("Shorten clock/extent"))}
  if n*self.spec.stride()>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("Shorten PCM quota"))}
  let raw=decode(self.spec,b)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.spec.rate,channels:self.spec.layout(),samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::S16Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.seen=true;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.out=None;self.seen=false;self.drain=false;Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=probe(c).ok_or_else(||no("Shorten v2 complete stream profile required"))?;Ok(Box::new(Session::new(s,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"shorten".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(s:Spec)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"shorten",StreamOptions{time_base:Some(s.clock()),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(s.rate),channels:Some(s.ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,s:Spec,n:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,s.clock()));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(n as i64,s.clock())),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,ch:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let s=Spec::new(rate,ch).ok_or_else(||no("Shorten supported mono/stereo rates only"))?;let n=begin(s,input)?.0.frames;
 let budget=MemoryBudget::new(256*1024);let cfg=config(s)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("Shorten fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("Shorten decode missing"))};
 match dec.push(packet(&budget,s,n,pts,input)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("Shorten unexpected backpressure")),Err(e)=>return Err(e.error)}
 let PullOutcome::Item(f)=dec.pull()?else{return Err(state("Shorten decoded frame missing"))};
 fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
 if f.pts()!=Some(Timestamp::new(pts,s.clock()))||f.duration()!=Some(Timestamp::new(n as i64,s.clock())){return Err(state("Shorten decoded clock mismatch"))}
 let Frame::Audio(a)=f else{return Err(state("Shorten PCM missing"))};let raw=a.bytes().to_vec();
 if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("Shorten unexpected output"))}
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("Shorten unexpected drain"))}Ok(raw)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn rice_and_header_reject(){
  let mut r=Bits{b:&[0b11001000],i:0};assert_eq!(r.uvar(0,20).unwrap(),0);assert_eq!(r.uvar(1,20).unwrap(),0);assert_eq!(r.uvar(1,20).unwrap(),2);
  assert!(begin(Spec::new(44100,1).unwrap(),b"ajkg\x02").is_err());
  let mut r=Bits{b:&[0;2],i:0};assert!(r.uvar(0,4).is_err());
 }
 #[test]fn complete_stream_pressure_and_reset(){
  // Authored synthetic four-sample ZERO block, canonical WAV header, v2.
  let wire=[97,106,107,103,2,251,127,147,50,85,149,42,77,26,141,44,128,64,32,21,122,13,90,139,102,182,221,36,17,8,4,2,1,1,128,64,96,20,77,100,2,1,136,172,64,96,16,40,4,66,1,100,176,221,44,48,136,4,2,0,68,128,0,0,0];
  let s=Spec::new(44100,1).unwrap();assert_eq!(decode(s,&wire).unwrap(),[0;8]);
  let inp=MemoryBudget::new(256);let mem=MemoryBudget::new(8);let mut d=Session::new(s,mem.clone());
  let held=SharedBytes::copy_from_slice(&mem,&[0;8]).unwrap();let p=packet(&inp,s,4,-1,&wire).unwrap();
  assert!(d.submit(&p).is_err());drop(held);
  assert!(d.submit(&packet(&inp,s,3,-1,&wire).unwrap()).is_err());
  d.submit(&p).unwrap();assert!(matches!(d.submit(&p).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(frame)=d.receive().unwrap()else{panic!()};drop(frame);
  assert!(d.submit(&p).is_err());d.discard(Epoch(1)).unwrap();d.submit(&p).unwrap();
  d.finish().unwrap();assert!(matches!(d.receive().unwrap(),PullOutcome::Item(_)));assert!(matches!(d.receive().unwrap(),PullOutcome::Eof));
 }

}
