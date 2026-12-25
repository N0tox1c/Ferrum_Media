//! DSD byte-stream to float PCM FIR decimation, explicit bit and channel order.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder,PullOutcome,SubmitStatus,PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::stream::StreamOptions;

const CODECS:[&str;4]=["dsd_msbf","dsd_lsbf","dsd_msbf_planar","dsd_lsbf_planar"];
pub const MAX_FIXTURE_BYTES:usize=256*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}

// Philips DSDIFF 1.5 §3.3, p.18 (https://www.sonicstudio.com/pdf/dsd/DSDIFF_1.5_Spec.pdf)
// and Sony DSF File Format Specification pp.4–5
// (https://dsd-guide.com/sites/default/files/white-papers/DSFFileFormatSpec_E.pdf): eight 1-bit samples
// per channel byte, DSDIFF MSB chronological order and DSF selectable
// order with planar channel blocks. This standalone 96-tap symmetric FIR
// was identified from synthetic ±1 impulse outputs (check_dsd84.py);
// no reference implementation source or tables were read or copied.
// Startup history independently fitted from the synthetic zero-step response.
const HALF:[f64;48]=[
3.1304409731092164e-08,
1.2441822150321968e-07,
3.423230623411655e-07,
7.4100398705922998e-07,
1.3194003258831799e-06,
1.9305209661979461e-06,
2.1666551219823305e-06,
1.2497218904172769e-06,
-2.0174602468614466e-06,
-9.163059075945057e-06,
-2.1740796000813134e-05,
-4.0749288018560037e-05,
-6.5776344854384661e-05,
-9.3962473329156637e-05,
-0.00011899702803930268,
-0.00013047963147982955,
-0.00011406256817281246,
-5.2794071962125599e-05,
7.0029687776695937e-05,
0.00026644635363481939,
0.0005381636437959969,
0.00087043229723349214,
0.0012266961857676506,
0.0015456016408279538,
0.0017420467920601368,
0.001713709207251668,
0.0013538380153477192,
0.00057007622672244906,
-0.00069221871672198176,
-0.0024250359274446964,
-0.0045351842418313026,
-0.0068288599140942097,
-0.0090079046785831451,
-0.010681387968361378,
-0.011394272558391094,
-0.010672418400645256,
-0.008080250583589077,
-0.0032847034744918346,
0.0038830433040857315,
0.013377474620938301,
0.024909213185310364,
0.037942949682474136,
0.051726292818784714,
0.06534876674413681,
0.077825523912906647,
0.088196471333503723,
0.095628455281257629,
0.099507316946983337
];
const IDLE:[u8;11]=[0x96,0x96,0x96,0x96,0x96,0x69,0x69,0x69,0x69,0x69,0x69];
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Spec{rate:u32,ch:u16,codec:&'static str}
impl Spec{
 fn new(name:&str,rate:u32,ch:u16)->Option<Self>{
  let codec=*CODECS.iter().find(|&&x|x==name)?;
  (matches!(rate,352800|705600)&&matches!(ch,1|2)).then_some(Self{rate,ch,codec})
 }
 fn id(self)->String{format!("native.{}.decode",self.codec)}
 fn clock(self)->TimeBase{TimeBase::new(1,self.rate).expect("DSD byte clock")}
 fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
 fn sample(self)->SampleId{SampleId::F32Le}
 fn pcm_len(self,n:usize)->usize{n*self.ch as usize*4}
 fn extent(self,b:&[u8])->Result<(usize,usize)>{
  let c=self.ch as usize;
  if b.is_empty()||b.len()%c!=0||b.len()/c>4096{return Err(bad("DSD whole bounded byte frames required"))}
  Ok((0,b.len()/c))
 }
 fn decode(self,b:&[u8],history:&mut [[u8;11];2])->Result<Vec<u8>>{
  let(_,n)=self.extent(b)?;let mut raw=Vec::with_capacity(self.pcm_len(n));let c=self.ch as usize;
  for i in 0..n{for ch in 0..c{
   let rawbyte=if self.codec.ends_with("_planar"){b[ch*n+i]}else{b[i*c+ch]};
   let v=if self.codec.starts_with("dsd_lsbf"){rawbyte.reverse_bits()}else{rawbyte};
   let mut sum=0.0f64;
   for j in 0..96{
    let q=if j<8{v}else{history[ch][11-j/8]};let h=HALF[j.min(95-j)];
    sum+=if q&(1<<(j%8))!=0{h}else{-h};
   }
   raw.extend_from_slice(&(sum as f32).to_le_bytes());
   history[ch].copy_within(1..,0);history[ch][10]=v;
  }}
  Ok(raw)
 }
}
fn profile(c:&OpenConfig,dir:Direction,codec:&str)->Option<Spec>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!=codec||c.direction()!=dir||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let spec=Spec::new(codec,a.sample_rate_hz?,a.channels?)?;
 (p.coding==Default::default()&&s.time_base()==Some(spec.clock())&&a.sample_id==Some(SampleId::F32Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some(spec)
}
type Next=Option<(StreamId,Epoch,i64)>;
fn timing(spec:Spec,n:usize,stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,duration:Option<Timestamp>,next:Next)->Result<(Timestamp,Next)>{
 let t=pts.ok_or_else(||bad("DSD PCM PTS required"))?;
 let n=n as i64;
 if t.base()!=spec.clock()||duration!=Some(Timestamp::new(n,spec.clock()))||next.is_some_and(|x|x!=(stream,epoch,t.ticks())){return Err(bad("DSD PCM clock/identity discontinuity requires reset"))}
 let end=t.ticks().checked_add(n).ok_or_else(||bad("DSD PCM clock overflow"))?;
 Ok((t,Some((stream,epoch,end))))
}
struct Session<T>{spec:Spec,budget:MemoryBudget,out:Option<T>,next:Next,drain:bool,history:[[u8;11];2]}
impl<T> Session<T>{
 fn new(spec:Spec,budget:MemoryBudget)->Self{Self{spec,budget,out:None,next:None,drain:false,history:[IDLE;2]}}
 fn pull(&mut self)->PullOutcome<T>{match self.out.take(){Some(x)=>PullOutcome::Item(x),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput}}
 fn reset(&mut self){*self=Self::new(self.spec,self.budget.clone());}
}
impl CodecBackend<Packet,Frame> for Session<Frame>{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("DSD PCM draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let s=self.spec;let(_,n)=s.extent(p.payload().as_slice())?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("DSD PCM packet annotations"))}
  let(t,next)=timing(s,n,p.stream(),p.epoch(),p.pts(),p.duration(),self.next)?;
  if p.dts().is_some_and(|d|d!=t){return Err(bad("DSD PCM DTS mismatch"))}
  if s.pcm_len(n)>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("DSD PCM PCM quota"))}
  let mut history=self.history;let raw=s.decode(p.payload().as_slice(),&mut history)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(t),
   AudioDesc{rate:s.rate,channels:s.layout(),samples_per_channel:n,packing:PcmLayout::Interleaved},s.sample(),
   SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.history=history;self.next=next;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(self.pull())}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.reset();Ok(())}
}
struct Native(MemoryBudget,&'static str);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if profile(c,Direction::Decode,self.1).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=profile(c,Direction::Decode,self.1).ok_or_else(||no("DSD PCM profile required"))?;Ok(Box::new(Session::<Frame>::new(s,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 for codec in CODECS {b.register(Capability::new(format!("native.{codec}.decode"),codec.into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone(),codec))))?;}Ok(())
}
fn config(s:Spec,direction:Direction)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,s.codec,StreamOptions{time_base:Some(s.clock()),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(s.rate),channels:Some(s.ch),sample_id:Some(s.sample()),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,s:Spec,t:i64,bytes:&[u8])->Result<Packet>{
 let(_,n)=s.extent(bytes)?;let pts=Some(Timestamp::new(t,s.clock()));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(n as i64,s.clock())),..Default::default()},Default::default())
}
pub fn fixture(codec:&str,rate:u32,ch:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let s=Spec::new(codec,rate,ch).ok_or_else(||no("DSD PCM mono/stereo 352800/705600 byte clocks"))?;
 if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("DSD PCM fixture extent"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(s,Direction::Decode)?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=s.id(){return Err(state("DSD PCM wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("DSD PCM decoder missing"))};
 let mut output=Vec::new();let mut t=pts;let mut rest=input;
 while !rest.is_empty(){
  if rest.len()<2{return Err(bad("DSD PCM fixture length"))}
  let len=usize::from(u16::from_le_bytes([rest[0],rest[1]]));
  if rest.len()<len+2{return Err(bad("DSD PCM fixture truncated"))}
  let(b,next)=rest[2..].split_at(len);rest=next;
  let(_,n)=s.extent(b)?;
  match dec.push(packet(&budget,s,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("DSD PCM backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("DSD PCM missing frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,s.clock()))||f.duration()!=Some(Timestamp::new(n as i64,s.clock())){return Err(state("DSD PCM frame clock"))}
  let Frame::Audio(a)=f else{return Err(state("DSD PCM missing PCM"))};output.extend(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("DSD PCM extra frame"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("DSD PCM PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("DSD PCM drain"))}
 Ok(output)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn bit_order_and_lane_isolation(){
  let a=Spec::new("dsd_msbf",352800,1).unwrap();let b=Spec::new("dsd_lsbf",352800,1).unwrap();let x=[0x39,0x81,0xa4,0xff];
  assert_eq!(a.decode(&x,&mut [IDLE;2]).unwrap(),b.decode(&x.map(u8::reverse_bits),&mut [IDLE;2]).unwrap());
  let c=Spec::new("dsd_msbf_planar",352800,2).unwrap();let d=Spec::new("dsd_msbf",352800,2).unwrap();
  assert_eq!(c.decode(&[1,2,3,4],&mut [IDLE;2]).unwrap(),d.decode(&[1,3,2,4],&mut [IDLE;2]).unwrap());
 }
 #[test]fn pressure_state_and_reset(){
  let s=Spec::new("dsd_msbf",352800,1).unwrap();let input=MemoryBudget::new(1024);let mut d=Session::<Frame>::new(s,MemoryBudget::new(16));
  let p=|t|packet(&input,s,t,&[0x19,0xa5,0xff,0x88]).unwrap();
  d.submit(&p(0)).unwrap();assert!(matches!(d.submit(&p(4)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
  assert!(d.submit(&p(4)).is_err());drop(a);assert!(d.submit(&p(3)).is_err());d.submit(&p(4)).unwrap();
  d.discard(Epoch(1)).unwrap();d.submit(&p(0)).unwrap();let PullOutcome::Item(Frame::Audio(b))=d.receive().unwrap()else{panic!()};assert_eq!(b.bytes(),first);
 }
}
