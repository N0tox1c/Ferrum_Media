//! DFPWM1a: adaptive one-bit charge, antijerk and low-pass filters; mono U8, least-significant bit first.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder, Encoder, PullOutcome, SubmitStatus, PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,EncodeFactory,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
use fm_core::stream::StreamOptions;

const DEC:&str="native.dfpwm.decode";
const ENC:&str="native.dfpwm.encode";
const MAX_PACKET_BYTES:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=64*1024;
#[derive(Clone,Copy,Debug,Eq,PartialEq,Default)]
struct History{charge:i32,strength:i32,last:bool,filtered:i32}
impl History{
 fn advance(&mut self,bit:bool)->u8{
  let target=if bit{127}else{-128};
  let mut next=self.charge+((self.strength*(target-self.charge)+512)>>10);
  if next==self.charge&&next!=target{next+=if bit{1}else{-1}}
  let desired=if bit==self.last{1023}else{0};
  self.strength=(self.strength+(desired-self.strength).signum()).max(8);
  let antijerk=if bit==self.last{next}else{(next+self.charge+1)>>1};
  self.filtered+= (140*(antijerk-self.filtered)+128)>>8;
  self.charge=next;self.last=bit;(self.filtered+128) as u8
 }
 fn encode(&mut self,u:u8)->bool{
  let sample=i32::from(u)-128;
  let bit=sample>self.charge||(sample==self.charge&&sample==127);self.advance(bit);bit
 }
}
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,8000|16000|22050|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked DFPWM rate")}
fn profile(c:&OpenConfig,direction:Direction)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="dfpwm"||c.direction()!=direction||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&a.channels==Some(1)&&a.sample_id==Some(SampleId::U8)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,budget:MemoryBudget,hist:History,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,hist:Default::default(),out:None,next:None,drain:false}}}
fn predictor(b:&[u8],mut hist:History)->Result<(History,Vec<u8>)>{
 if b.is_empty()||b.len()>MAX_PACKET_BYTES{return Err(bad("DFPWM coded byte extent"))}
 let mut raw=Vec::with_capacity(b.len()*8);
 for &code in b{for i in 0..8{raw.push(hist.advance(code&(1<<i)!=0));}}
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("DFPWM decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();if b.is_empty()||b.len()>MAX_PACKET_BYTES{return Err(bad("DFPWM packet geometry"))}
  let n=b.len()*8;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("DFPWM packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("DFPWM PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("DFPWM clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("DFPWM clock overflow"))?;
  if n>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("DFPWM PCM quota"))}
  let (hist,raw)=predictor(b,self.hist)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:ChannelLayout::Mono,samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::U8,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.hist=hist;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.channels,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if profile(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=profile(c,Direction::Decode).ok_or_else(||no("DFPWM profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(DEC.into(),"dfpwm".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;
 b.register(Capability::new(ENC.into(),"dfpwm".into(),vec![],MediaKind::Audio,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16,direction:Direction)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"dfpwm",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::U8),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new((bytes.len()*8) as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn decode_fixture(rate:u32,channels:u16,pts:i64,packet_bytes:usize,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||channels!=1{return Err(no("DFPWM mono and fixed sample rates only"))}
 if packet_bytes==0||packet_bytes>MAX_PACKET_BYTES||input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("DFPWM fixture exact whole interleaved channel samples required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels,Direction::Decode)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=DEC{return Err(state("DFPWM fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("DFPWM decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 for b in input.chunks(packet_bytes){
  match dec.push(packet(&budget,rate,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("DFPWM unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("DFPWM missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  let n=b.len()*8;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("DFPWM decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("DFPWM PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("DFPWM unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("DFPWM PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("DFPWM unexpected drain"))}Ok(raw)
}

fn encode_pcm(b:&[u8],mut hist:History)->Result<(History,Vec<u8>)>{
 if b.is_empty()||b.len()%8!=0||b.len()>MAX_PACKET_BYTES*8{return Err(bad("DFPWM whole-byte PCM extent"))}
 let mut raw=Vec::with_capacity(b.len()/8);
 for a in b.chunks_exact(8){let mut v=0u8;for(i,&s)in a.iter().enumerate(){if hist.encode(s){v|=1<<i}}raw.push(v);}
 Ok((hist,raw))
}
struct EncSession{rate:u32,budget:MemoryBudget,hist:History,out:Option<Packet>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl EncSession{fn new(rate:u32,budget:MemoryBudget)->Self{Self{rate,budget,hist:History::default(),out:None,next:None,drain:false}}}
impl CodecBackend<Frame,Packet> for EncSession{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.drain{return Err(state("DFPWM encoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let Frame::Audio(a)=f else{return Err(no("DFPWM audio required"))};let d=a.desc();let n=d.samples_per_channel;
  if d.rate!=self.rate||d.channels!=ChannelLayout::Mono||a.format()!=SampleId::U8||d.packing!=PcmLayout::Interleaved||a.bytes().len()!=n||n==0||n%8!=0||n>MAX_PACKET_BYTES*8{return Err(no("DFPWM PCM geometry"))}
  if !f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("DFPWM frame annotations"))}
  let pts=f.pts().ok_or_else(||bad("DFPWM PTS"))?;
  if pts.base()!=clock(self.rate)||f.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(f.stream(),f.epoch(),pts.ticks())){return Err(bad("DFPWM clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("DFPWM clock overflow"))?;
  if n/8>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("DFPWM packet quota"))}
  let(hist,wire)=encode_pcm(a.bytes(),self.hist)?;
  self.out=Some(Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&wire)?,PacketHeader{pts:Some(pts),dts:Some(pts),duration:f.duration(),flags:PacketFlags{key:self.next.is_none(),..Default::default()},..Default::default()},Default::default())?);
  self.hist=hist;self.next=Some((f.stream(),f.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.budget.clone());Ok(())}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if profile(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let(rate,_)=profile(c,Direction::Encode).ok_or_else(||no("DFPWM profile required"))?;Ok(Box::new(EncSession::new(rate,self.0.clone())))}
}
fn frame(b:&MemoryBudget,rate:u32,t:i64,bytes:&[u8])->Result<Frame>{
 Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(t,clock(rate))),
 AudioDesc{rate,channels:ChannelLayout::Mono,samples_per_channel:bytes.len(),packing:PcmLayout::Interleaved},
 SampleId::U8,SharedBytes::copy_from_slice(b,bytes)?,FrameAnnotations::new(Some(Timestamp::new(bytes.len() as i64,clock(rate))),Default::default())?)?))
}
pub fn encode_fixture(rate:u32,channels:u16,pts:i64,packet_samples:usize,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||channels!=1{return Err(no("DFPWM mono fixed rates"))}
 if packet_samples==0||packet_samples%8!=0||packet_samples>MAX_PACKET_BYTES*8||input.is_empty()||input.len()%8!=0||input.len()>MAX_FIXTURE_BYTES{return Err(bad("DFPWM fixture geometry"))}
 let budget=MemoryBudget::new(128*1024);let cfg=config(rate,channels,Direction::Encode)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ENC{return Err(state("DFPWM wrong encoder"))}
 let Instance::Encode(mut enc)=chosen.open()?.instance else{return Err(state("DFPWM missing encoder"))};
 let mut raw=Vec::new();let mut t=pts;
 for (i,b) in input.chunks(packet_samples).enumerate(){
  match enc.push(frame(&budget,rate,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("DFPWM unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(pkt)=enc.pull()?else{return Err(state("DFPWM missing output"))};
  if pkt.pts()!=Some(Timestamp::new(t,clock(rate)))||pkt.dts()!=pkt.pts()||pkt.duration()!=Some(Timestamp::new(b.len() as i64,clock(rate)))||pkt.flags().key!=(i==0)||pkt.payload().len()!=b.len()/8||pkt.stream()!=StreamId(0)||pkt.epoch()!=Epoch(0){return Err(state("DFPWM packet contract"))}
  raw.extend_from_slice(pkt.payload().as_slice());if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("DFPWM unexpected output"))}
  t=t.checked_add(b.len() as i64).ok_or_else(||bad("DFPWM PTS overflow"))?;
 }
 enc.finish()?;if !matches!(enc.pull()?,PullOutcome::Eof){return Err(state("DFPWM unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn recurrence_and_partition(){
 let b=[0,255,1,128];let(h,r)=predictor(&b,History::default()).unwrap();assert_eq!(&r[..16],&[127,126,125,124,123,122,121,119,119,121,123,125,127,129,131,133]);
 let(h0,mut p)=predictor(&b[..1],History::default()).unwrap();let(h1,p1)=predictor(&b[1..],h0).unwrap();p.extend(p1);assert_eq!((h,r),(h1,p));
 let (_,w)=encode_pcm(&[255;8],History::default()).unwrap();assert_eq!(w,[255]);assert!(encode_pcm(&[0;7],History::default()).is_err());
 assert!(profile(&config(48000,1,Direction::Encode).unwrap(),Direction::Encode).is_some());assert!(profile(&config(48000,2,Direction::Decode).unwrap(),Direction::Decode).is_none());
 }
 #[test]fn decoder_quota_reset(){
 let b=MemoryBudget::new(8);let i=MemoryBudget::new(1024);let mut s=Session::new(48000,1,b.clone());
 let p=|t|packet(&i,48000,t,&[0x01]).unwrap();s.submit(&p(0)).unwrap();
 assert!(matches!(s.submit(&p(8)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
 assert!(s.submit(&p(8)).is_err());drop(a);assert!(s.submit(&p(9)).is_err());s.submit(&p(8)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&p(100)).unwrap();let PullOutcome::Item(Frame::Audio(q))=s.receive().unwrap()else{panic!()};assert_eq!(q.bytes(),first);
 }
 #[test]fn encoder_quota_reset(){
 let b=MemoryBudget::new(1);let i=MemoryBudget::new(1024);let mut s=EncSession::new(48000,b.clone());
 let f=|t|frame(&i,48000,t,&[0,255,127,128,64,200,0,255]).unwrap();s.submit(&f(0)).unwrap();
 assert!(matches!(s.submit(&f(8)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(p)=s.receive().unwrap()else{panic!()};let raw=p.payload().as_slice().to_vec();
 assert!(s.submit(&f(8)).is_err());drop(p);assert!(s.submit(&f(9)).is_err());s.submit(&f(8)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&f(100)).unwrap();let PullOutcome::Item(q)=s.receive().unwrap()else{panic!()};assert_eq!(q.payload().as_slice(),raw);
 }
}
