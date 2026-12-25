//! Ulead DV audio-only DIF packets; locked 16-bit linear 48 kHz stereo.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder,PullOutcome,SubmitStatus,PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::{AudioParams,CodecParams,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::stream::StreamOptions;

const DEC:&str="native.dvaudio.decode";
pub const MAX_FIXTURE_BYTES:usize=256*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}

// ITU-R BT.1618 (SMPTE 314M-1999), §4.6.2.2-3, PDF pp.16-19:
// https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.1618-0-200305-S!!PDF-E.pdf
// Ulead audio-only WAVE packing and tags 0x215/216 were independently
// established by authored markers and FFmpeg 9.1 black-box comparison.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub(crate) struct Spec{half:usize}
impl Spec{
 pub(crate) fn new(name:&str)->Option<Self>{Some(Self{half:match name{"dv-ntsc-locked16"=>5,"dv-pal-locked16"=>6,_=>return None}})}
 fn name(self)->&'static str{if self.half==5{"dv-ntsc-locked16"}else{"dv-pal-locked16"}}
 fn clock(self)->TimeBase{TimeBase::new(1,48000).expect("DV sample clock")}
 fn bytes(self)->usize{2*self.half*9*80}
 fn pcm_len(self,n:usize)->usize{4*n}
 pub(crate) fn extent(self,b:&[u8])->Result<(usize,usize)>{
  if b.len()!=self.bytes(){return Err(bad("DV exact audio-only DIF frame extent"))}
  let count=usize::from(b[244]&63);
  let samples=if self.half==5{if !matches!(count,20|22){return Err(no("DV NTSC locked sample count"))}1580+count}else{if count!=24{return Err(no("DV PAL locked sample count"))}1920};
  for seq in 0..2*self.half{
   let base=seq*9*80;
   for blk in 0..9{
    let at=base+blk*80;
    if b[at]&0xe0!=0x60||usize::from(b[at+1]>>4)!=seq||usize::from(b[at+2])!=blk{return Err(bad("DV audio DIF ID/order"))}
   }
   let at=base+if seq%2==0{3*80}else{0};
   let asrc=&b[at+3..at+8];
   if asrc[0]!=0x50||asrc[1]&0xbf!=count as u8||asrc[2]&0xef!=u8::from(seq>=self.half)||asrc[3]&0x3f!=if self.half==5{0}else{0x20}||asrc[4]&0x3f!=0{
    return Err(no("DV canonical locked stereo 16-bit 48kHz AAUX source pack"))
   }
   let ctrl=&b[at+83..at+88];
   if ctrl[0]!=0x51||ctrl[1]&3!=0||ctrl[2]&0xf0!=0xc0||ctrl[3]&0x80==0{return Err(no("DV source control: emphasis/fade/reverse unsupported"))}
  }
  Ok((0,samples))
 }
 fn decode(self,b:&[u8])->Result<Vec<u8>>{
  let(_,n)=self.extent(b)?;let mut raw=Vec::with_capacity(self.pcm_len(n));
  let span=self.half*9;
  for i in 0..n{
   // Direct standard equations: sequence, DIF block and lane byte offset.
   let seq=(i/3+2*(i%3))%self.half;
   let blk=3*(i%3)+(i%span)/(3*self.half);
   let pos=8+2*(i/span);
   for c in 0..2{
    let at=((seq+c*self.half)*9+blk)*80+pos;
    raw.extend([b[at+1],b[at]]);
   }
  }
  Ok(raw)
 }
}
fn profile(c:&OpenConfig,dir:Direction)->Option<Spec>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="dvaudio"||c.direction()!=dir||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
 let ProfileId::Named(name)=p.coding.profile.as_ref()? else{return None};let spec=Spec::new(name)?;
 (p.coding==(CodingHints{profile:Some(ProfileId::Named(name.clone())),..Default::default()})&&s.time_base()==Some(spec.clock())&&a.sample_rate_hz==Some(48000)&&a.channels==Some(2)&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some(spec)
}
type Next=Option<(StreamId,Epoch,i64)>;
fn timing(spec:Spec,n:usize,stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,duration:Option<Timestamp>,next:Next)->Result<(Timestamp,Next)>{
 let t=pts.ok_or_else(||bad("DV audio PTS required"))?;
 let n=n as i64;
 if t.base()!=spec.clock()||duration!=Some(Timestamp::new(n,spec.clock()))||next.is_some_and(|x|x!=(stream,epoch,t.ticks())){return Err(bad("DV audio clock/identity discontinuity requires reset"))}
 let end=t.ticks().checked_add(n).ok_or_else(||bad("DV audio clock overflow"))?;
 Ok((t,Some((stream,epoch,end))))
}
struct Session<T>{spec:Spec,budget:MemoryBudget,out:Option<T>,next:Next,drain:bool}
impl<T> Session<T>{
 fn new(spec:Spec,budget:MemoryBudget)->Self{Self{spec,budget,out:None,next:None,drain:false}}
 fn pull(&mut self)->PullOutcome<T>{match self.out.take(){Some(x)=>PullOutcome::Item(x),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput}}
 fn reset(&mut self){*self=Self::new(self.spec,self.budget.clone());}
}
impl CodecBackend<Packet,Frame> for Session<Frame>{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("DV audio draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let s=self.spec;let(_,n)=s.extent(p.payload().as_slice())?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("DV audio packet annotations"))}
  let(t,next)=timing(s,n,p.stream(),p.epoch(),p.pts(),p.duration(),self.next)?;
  if p.dts().is_some_and(|d|d!=t){return Err(bad("DV audio DTS mismatch"))}
  if s.pcm_len(n)>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("DV audio PCM quota"))}
  let raw=s.decode(p.payload().as_slice())?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(t),
   AudioDesc{rate:48000,channels:ChannelLayout::Stereo,samples_per_channel:n,packing:PcmLayout::Interleaved},SampleId::S16Le,
   SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.next=next;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(self.pull())}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.reset();Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if profile(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=profile(c,Direction::Decode).ok_or_else(||no("DV audio profile required"))?;Ok(Box::new(Session::<Frame>::new(s,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(DEC.into(),"dvaudio".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(s:Spec,direction:Direction)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"dvaudio",StreamOptions{time_base:Some(s.clock()),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(48000),channels:Some(2),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:CodingHints{profile:Some(ProfileId::Named(s.name().into())),..Default::default()}}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,s:Spec,t:i64,bytes:&[u8])->Result<Packet>{
 let(_,n)=s.extent(bytes)?;let pts=Some(Timestamp::new(t,s.clock()));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(n as i64,s.clock())),..Default::default()},Default::default())
}
pub fn fixture(name:&str,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let s=Spec::new(name).ok_or_else(||no("DV named locked stereo profile required"))?;
 if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("DV audio fixture extent"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(s,Direction::Decode)?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=DEC{return Err(state("DV audio wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("DV audio decoder missing"))};
 let mut output=Vec::new();let mut t=pts;let mut rest=input;
 while !rest.is_empty(){
  if rest.len()<s.bytes(){return Err(bad("DV audio fixture truncated"))}
  let(b,next)=rest.split_at(s.bytes());rest=next;
  let(_,n)=s.extent(b)?;
  match dec.push(packet(&budget,s,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("DV audio backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("DV audio missing frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,s.clock()))||f.duration()!=Some(Timestamp::new(n as i64,s.clock())){return Err(state("DV audio frame clock"))}
  let Frame::Audio(a)=f else{return Err(state("DV audio missing PCM"))};output.extend(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("DV audio extra frame"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("DV audio PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("DV audio drain"))}
 Ok(output)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn authored(s:Spec)->Vec<u8>{
  let mut b=vec![0;s.bytes()];for seq in 0..2*s.half{let base=seq*9*80;
   for i in 0..9{let at=base+i*80;b[at]=0x76;b[at+1]=(seq as u8)<<4|7;b[at+2]=i as u8;}
   let at=base+if seq%2==0{240}else{0};
   b[at+3..at+8].copy_from_slice(&[0x50,0x40|if s.half==5{20}else{24},0x10|u8::from(seq>=s.half),0xc0|if s.half==5{0}else{0x20},0xc0]);
   b[at+83..at+88].copy_from_slice(&[0x51,0x3c,0xcf,0xa0,0xff]);
  }b
 }
 #[test]fn shuffle_and_preserve_signed_values(){
  for name in ["dv-ntsc-locked16","dv-pal-locked16"]{let s=Spec::new(name).unwrap();let mut b=authored(s);
   b[8..10].copy_from_slice(&[0x80,0]);let at=s.half*9*80+8;b[at..at+2].copy_from_slice(&[0xff,0xff]);
   let out=s.decode(&b).unwrap();assert_eq!(&out[..4],&[0,128,255,255]);assert_eq!(out.len(),if s.half==5{6400}else{7680});
   b[247]|=1;assert!(s.decode(&b).is_err());
  }
 }
 #[test]fn timing_and_pressure(){
  let s=Spec::new("dv-ntsc-locked16").unwrap();let wire=authored(s);let m=MemoryBudget::new(6400);let i=MemoryBudget::new(16384);
  let mut dec=Session::<Frame>::new(s,m);let p=|t|packet(&i,s,t,&wire).unwrap();
  dec.submit(&p(0)).unwrap();assert!(matches!(dec.submit(&p(1600)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(frame)=dec.receive().unwrap()else{panic!()};assert!(dec.submit(&p(1600)).is_err());drop(frame);assert!(dec.submit(&p(1599)).is_err());
  dec.submit(&p(1600)).unwrap();dec.discard(Epoch(1)).unwrap();dec.submit(&p(-7)).unwrap();
 }
}
