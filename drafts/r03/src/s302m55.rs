//! SMPTE 302M PCM-only stereo 48 kHz S16; two AES3 audio subframes in five bytes.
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

const DEC:&str="native.s302m.decode";
const ENC:&str="native.s302m.encode";
const MAX_FRAMES:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=256*1024;
type History=usize; // AES3 block phase for the encoder; decoder is packet-local.
fn extent(b:&[u8])->Result<usize>{
 if b.len()<=4||b[2..4]!=[0,0]{return Err(bad("S302M stereo 16-bit header required"))}
 let len=u16::from_be_bytes([b[0],b[1]]) as usize;
 if len!=b.len()-4||len%5!=0||len/5>MAX_FRAMES{return Err(bad("S302M packet extent"))}
 Ok(len/5)
}
fn pcm_only(a:u16,b:u16)->Result<()>{
 if a==0xf872&&b==0x4e1f{return Err(no("S302M non-PCM sync preamble"))}
 Ok(())
}
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{rate==48000}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked S302M rate")}
fn profile(c:&OpenConfig,direction:Direction)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="s302m"||c.direction()!=direction||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&a.channels==Some(2)&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,budget:MemoryBudget,hist:History,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,hist:Default::default(),out:None,next:None,drain:false}}}
fn predictor(b:&[u8],hist:History)->Result<(History,Vec<u8>)>{
 let n=extent(b)?;let mut raw=Vec::with_capacity(n*4);
 for p in b[4..].chunks_exact(5){
  if p[2]>>4>1||p[4]&15!=0{return Err(no("S302M unsupported AES3 subframe flags"))}
  let l=[p[0].reverse_bits(),p[1].reverse_bits()];
  let r=[((p[2]<<4)|(p[3]>>4)).reverse_bits(),((p[3]<<4)|(p[4]>>4)).reverse_bits()];
  pcm_only(u16::from_le_bytes(l),u16::from_le_bytes(r))?;
  raw.extend(l);raw.extend(r);
 }
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("S302M decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let n=extent(b)?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("S302M packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("S302M PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("S302M clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("S302M clock overflow"))?;
  if n*4>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("S302M PCM quota"))}
  let (hist,raw)=predictor(b,self.hist)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:ChannelLayout::Stereo,samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::S16Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.hist=hist;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.channels,self.budget.clone());Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if profile(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=profile(c,Direction::Decode).ok_or_else(||no("S302M profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(DEC.into(),"s302m".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;
 b.register(Capability::new(ENC.into(),"s302m".into(),vec![],MediaKind::Audio,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(rate:u32,ch:u16,direction:Direction)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"s302m",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(extent(bytes)? as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn decode_fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||channels!=2{return Err(no("S302M stereo and fixed sample rates only"))}
 if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("S302M fixture exact whole interleaved channel samples required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels,Direction::Decode)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=DEC{return Err(state("S302M fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("S302M decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 let mut left=input;
 while !left.is_empty(){
  if left.len()<4{return Err(bad("S302M truncated header"))}
  let size=u16::from_be_bytes([left[0],left[1]]) as usize+4;
  if size>left.len(){return Err(bad("S302M truncated payload"))}
  let(b,rest)=left.split_at(size);left=rest;
  let n=extent(b)?;
  match dec.push(packet(&budget,rate,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("S302M unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("S302M missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("S302M decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("S302M PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("S302M unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("S302M PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("S302M unexpected drain"))}Ok(raw)
}

fn encode_pcm(b:&[u8],mut hist:History)->Result<(History,Vec<u8>)>{
 if b.is_empty()||b.len()%4!=0||b.len()/4>MAX_FRAMES{return Err(bad("S302M PCM extent"))}
 let mut raw=Vec::with_capacity(4+b.len()/4*5);
 raw.extend(((b.len()/4*5)as u16).to_be_bytes());raw.extend([0,0]);
 for a in b.chunks_exact(4){
  pcm_only(u16::from_le_bytes([a[0],a[1]]),u16::from_le_bytes([a[2],a[3]]))?;
  let l=[a[0].reverse_bits(),a[1].reverse_bits()];
  let r=[a[2].reverse_bits(),a[3].reverse_bits()];
  let marker=if hist==0{16}else{0};
  raw.extend([l[0],l[1],marker|(r[0]>>4),(r[0]<<4)|(r[1]>>4),r[1]<<4]);
  hist=(hist+1)%192;
 }
 Ok((hist,raw))
}
struct EncSession{rate:u32,budget:MemoryBudget,hist:History,out:Option<Packet>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl EncSession{fn new(rate:u32,budget:MemoryBudget)->Self{Self{rate,budget,hist:History::default(),out:None,next:None,drain:false}}}
impl CodecBackend<Frame,Packet> for EncSession{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.drain{return Err(state("S302M encoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let Frame::Audio(a)=f else{return Err(no("S302M audio required"))};let d=a.desc();let n=d.samples_per_channel;
  if d.rate!=self.rate||d.channels!=ChannelLayout::Stereo||a.format()!=SampleId::S16Le||d.packing!=PcmLayout::Interleaved||n==0||n>MAX_FRAMES||a.bytes().len()!=n*4{return Err(no("S302M PCM geometry"))}
  if !f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("S302M frame annotations"))}
  let pts=f.pts().ok_or_else(||bad("S302M PTS"))?;
  if pts.base()!=clock(self.rate)||f.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(f.stream(),f.epoch(),pts.ticks())){return Err(bad("S302M clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("S302M clock overflow"))?;
  if 4+n*5>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("S302M packet quota"))}
  let(hist,wire)=encode_pcm(a.bytes(),self.hist)?;
  self.out=Some(Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&wire)?,PacketHeader{pts:Some(pts),dts:Some(pts),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
  self.hist=hist;self.next=Some((f.stream(),f.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.budget.clone());Ok(())}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if profile(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let(rate,_)=profile(c,Direction::Encode).ok_or_else(||no("S302M profile required"))?;Ok(Box::new(EncSession::new(rate,self.0.clone())))}
}
fn frame(b:&MemoryBudget,rate:u32,t:i64,bytes:&[u8])->Result<Frame>{
 Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(t,clock(rate))),
 AudioDesc{rate,channels:ChannelLayout::Stereo,samples_per_channel:bytes.len()/4,packing:PcmLayout::Interleaved},
 SampleId::S16Le,SharedBytes::copy_from_slice(b,bytes)?,FrameAnnotations::new(Some(Timestamp::new((bytes.len()/4) as i64,clock(rate))),Default::default())?)?))
}
pub fn encode_fixture(rate:u32,channels:u16,pts:i64,packet_samples:usize,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||channels!=2{return Err(no("S302M stereo fixed rates"))}
 if packet_samples==0||packet_samples>MAX_FRAMES||input.is_empty()||input.len()%4!=0||input.len()>MAX_FIXTURE_BYTES{return Err(bad("S302M fixture geometry"))}
 let budget=MemoryBudget::new(128*1024);let cfg=config(rate,channels,Direction::Encode)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ENC{return Err(state("S302M wrong encoder"))}
 let Instance::Encode(mut enc)=chosen.open()?.instance else{return Err(state("S302M missing encoder"))};
 let mut raw=Vec::new();let mut t=pts;
 for b in input.chunks(packet_samples*4){
  let n=b.len()/4;
  match enc.push(frame(&budget,rate,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("S302M unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(pkt)=enc.pull()?else{return Err(state("S302M missing output"))};
  if pkt.pts()!=Some(Timestamp::new(t,clock(rate)))||pkt.dts()!=pkt.pts()||pkt.duration()!=Some(Timestamp::new(n as i64,clock(rate)))||!pkt.flags().key||pkt.payload().len()!=n*5+4||pkt.stream()!=StreamId(0)||pkt.epoch()!=Epoch(0){return Err(state("S302M packet contract"))}
  raw.extend_from_slice(pkt.payload().as_slice());if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("S302M unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("S302M PTS overflow"))?;
 }
 enc.finish()?;if !matches!(enc.pull()?,PullOutcome::Eof){return Err(state("S302M unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn known_pairs_and_phase(){
 let pcm=[0,0,1,0,255,255,0x34,0x12];
 let(h,w)=encode_pcm(&pcm,0).unwrap();
 assert_eq!(h,2);assert_eq!(w,[0,10,0,0,0,0,0x18,0,0,255,255,2,0xc4,0x80]);
 let(_,p)=predictor(&w,0).unwrap();assert_eq!(p,pcm);
 let(h,w)=encode_pcm(&pcm,191).unwrap();assert_eq!(h,1);assert_eq!(w[6]>>4,0);assert_eq!(w[11]>>4,1);
 let mut bad=w;bad[6]|=0x40;assert!(predictor(&bad,0).is_err());
 assert!(encode_pcm(&[0x72,0xf8,0x1f,0x4e],0).is_err());
 }
 #[test]fn pressure_quota_reset(){
 let input=MemoryBudget::new(1024);
 let mut s=EncSession::new(48000,MemoryBudget::new(9));let f=|t|frame(&input,48000,t,&[0,0,1,0]).unwrap();
 s.submit(&f(0)).unwrap();assert!(matches!(s.submit(&f(1)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(p)=s.receive().unwrap()else{panic!()};let first=p.payload().as_slice().to_vec();
 assert!(s.submit(&f(1)).is_err());drop(p);assert!(s.submit(&f(2)).is_err());s.submit(&f(1)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&f(100)).unwrap();let PullOutcome::Item(q)=s.receive().unwrap()else{panic!()};assert_eq!(q.payload().as_slice(),first);
 let mut d=Session::new(48000,2,MemoryBudget::new(4));let p=|t|packet(&input,48000,t,&first).unwrap();d.submit(&p(0)).unwrap();assert!(matches!(d.submit(&p(1)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!()};assert_eq!(a.bytes(),&[0,0,1,0]);assert!(d.submit(&p(1)).is_err());drop(a);assert!(d.submit(&p(2)).is_err());d.submit(&p(1)).unwrap();
 }
}
