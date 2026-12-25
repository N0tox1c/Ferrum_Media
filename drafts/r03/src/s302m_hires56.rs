//! SMPTE 302M PCM-only stereo 48 kHz high resolution. Packed S24LE; 20-bit values are left-aligned and must have zero low nibble.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder, Encoder, PullOutcome, SubmitStatus, PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::{AudioParams,CodecParams,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,EncodeFactory,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
use fm_core::stream::StreamOptions;

const DEC:&str="native.s302m.hires.decode";
const ENC:&str="native.s302m.hires.encode";
const MAX_FRAMES:usize=4096;
pub const MAX_FIXTURE_BYTES:usize=256*1024;
type History=usize; // AES3 block phase for the encoder; decoder is packet-local.
fn pair_bytes(bits:u8)->usize{(usize::from(bits)+4)/4}
fn extent(b:&[u8],bits:u8)->Result<usize>{
 if !matches!(bits,20|24)||b.len()<=4||b[2..4]!=[0,if bits==20{0x10}else{0x20}]{return Err(bad("S302M stereo high-resolution header required"))}
 let len=u16::from_be_bytes([b[0],b[1]]) as usize;let unit=pair_bytes(bits);
 if len!=b.len()-4||len%unit!=0||len/unit>MAX_FRAMES{return Err(bad("S302M packet extent"))}
 Ok(len/unit)
}
fn pcm_only(a:u32,b:u32)->Result<()>{
 // Refuse the aligned 16-bit burst sync word in this PCM-only profile.
 if a>>8==0xf872&&b>>8==0x4e1f{return Err(no("S302M non-PCM sync preamble"))}
 Ok(())
}
fn read_sample(b:&[u8],pos:&mut usize,bits:u8)->u32{
 let mut sample=0u32;
 for i in 0..bits{sample|=u32::from((b[*pos/8]>>(7-*pos%8))&1)<<i;*pos+=1;}
 sample<<(24-bits)
}
fn read_flag(b:&[u8],pos:&mut usize)->u8{
 let mut v=0u8;for _ in 0..4{v=(v<<1)|((b[*pos/8]>>(7-*pos%8))&1);*pos+=1;}v
}
fn put_bit(b:&mut [u8],pos:&mut usize,bit:u8){b[*pos/8]|=bit<<(7-*pos%8);*pos+=1;}
fn put_sample(b:&mut [u8],pos:&mut usize,sample:u32,bits:u8,flag:u8){
 let sample=sample>>(24-bits);for i in 0..bits{put_bit(b,pos,((sample>>i)&1)as u8)}for i in (0..4).rev(){put_bit(b,pos,(flag>>i)&1)}
}
fn packed(b:&[u8])->u32{u32::from_le_bytes([b[0],b[1],b[2],0])}
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{rate==48000}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked S302M rate")}
fn profile(c:&OpenConfig,direction:Direction)->Option<(u32,u8)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="s302m"||c.direction()!=direction||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 let bits=match p.coding.profile{Some(ProfileId::Numeric(20))=>20,Some(ProfileId::Numeric(24))=>24,_=>return None};
 (p.coding.level.is_none()&&p.coding.bitrate_bps.is_none()&&s.time_base()==Some(clock(r))&&a.channels==Some(2)&&a.sample_id==Some(SampleId::S24Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,bits))
}
struct Session{rate:u32,bits:u8,budget:MemoryBudget,hist:History,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,bits:u8,budget:MemoryBudget)->Self{Self{rate,bits,budget,hist:Default::default(),out:None,next:None,drain:false}}}
fn predictor(b:&[u8],bits:u8,hist:History)->Result<(History,Vec<u8>)>{
 let n=extent(b,bits)?;let mut raw=Vec::with_capacity(n*6);
 for p in b[4..].chunks_exact(pair_bytes(bits)){
  let mut pos=0;let l=read_sample(p,&mut pos,bits);let lf=read_flag(p,&mut pos);let r=read_sample(p,&mut pos,bits);let rf=read_flag(p,&mut pos);
  if lf>1||rf!=0{return Err(no("S302M unsupported AES3 subframe flags"))}
  pcm_only(l,r)?;
  raw.extend(&l.to_le_bytes()[..3]);raw.extend(&r.to_le_bytes()[..3]);
 }
 Ok((hist,raw))
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("S302M decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let n=extent(b,self.bits)?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("S302M packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("S302M PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("S302M clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("S302M clock overflow"))?;
  if n*6>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("S302M PCM quota"))}
  let (hist,raw)=predictor(b,self.bits,self.hist)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:ChannelLayout::Stereo,samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::S24Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.hist=hist;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.bits,self.budget.clone());Ok(())}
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
fn config(rate:u32,ch:u16,bits:u8,direction:Direction)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"s302m",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S24Le),packing:Some(SamplePacking::Interleaved)}),coding:CodingHints{profile:Some(ProfileId::Numeric(u16::from(bits))),..Default::default()}}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,bits:u8,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(extent(bytes,bits)? as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn decode_fixture(rate:u32,channels:u16,bits:u8,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||channels!=2||!matches!(bits,20|24){return Err(no("S302M stereo and fixed sample rates only"))}
 if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("S302M fixture exact whole interleaved channel samples required"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels,bits,Direction::Decode)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=DEC{return Err(state("S302M fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("S302M decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 let mut left=input;
 while !left.is_empty(){
  if left.len()<4{return Err(bad("S302M truncated header"))}
  let size=u16::from_be_bytes([left[0],left[1]]) as usize+4;
  if size>left.len(){return Err(bad("S302M truncated payload"))}
  let(b,rest)=left.split_at(size);left=rest;
  let n=extent(b,bits)?;
  match dec.push(packet(&budget,rate,bits,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("S302M unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("S302M missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("S302M decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("S302M PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("S302M unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("S302M PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("S302M unexpected drain"))}Ok(raw)
}

fn encode_pcm(b:&[u8],bits:u8,mut hist:History)->Result<(History,Vec<u8>)>{
 if !matches!(bits,20|24)||b.is_empty()||b.len()%6!=0||b.len()/6>MAX_FRAMES{return Err(bad("S302M PCM extent"))}
 let unit=pair_bytes(bits);let mut raw=Vec::with_capacity(4+b.len()/6*unit);
 raw.extend(((b.len()/6*unit)as u16).to_be_bytes());raw.extend([0,if bits==20{0x10}else{0x20}]);
 for a in b.chunks_exact(6){
  let l=packed(&a[..3]);let r=packed(&a[3..]);pcm_only(l,r)?;
  if bits==20&&(l|r)&15!=0{return Err(bad("S302M noncanonical left-aligned 20-bit PCM"))}
  let mut wire=[0u8;7];let mut pos=0;
  put_sample(&mut wire,&mut pos,l,bits,if hist==0{1}else{0});put_sample(&mut wire,&mut pos,r,bits,0);
  raw.extend(&wire[..unit]);hist=(hist+1)%192;
 }
 Ok((hist,raw))
}
struct EncSession{rate:u32,bits:u8,budget:MemoryBudget,hist:History,out:Option<Packet>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl EncSession{fn new(rate:u32,bits:u8,budget:MemoryBudget)->Self{Self{rate,bits,budget,hist:History::default(),out:None,next:None,drain:false}}}
impl CodecBackend<Frame,Packet> for EncSession{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.drain{return Err(state("S302M encoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let Frame::Audio(a)=f else{return Err(no("S302M audio required"))};let d=a.desc();let n=d.samples_per_channel;
  if d.rate!=self.rate||d.channels!=ChannelLayout::Stereo||a.format()!=SampleId::S24Le||d.packing!=PcmLayout::Interleaved||n==0||n>MAX_FRAMES||a.bytes().len()!=n*6{return Err(no("S302M PCM geometry"))}
  if !f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("S302M frame annotations"))}
  let pts=f.pts().ok_or_else(||bad("S302M PTS"))?;
  if pts.base()!=clock(self.rate)||f.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(f.stream(),f.epoch(),pts.ticks())){return Err(bad("S302M clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("S302M clock overflow"))?;
  if 4+n*pair_bytes(self.bits)>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("S302M packet quota"))}
  let(hist,wire)=encode_pcm(a.bytes(),self.bits,self.hist)?;
  self.out=Some(Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&wire)?,PacketHeader{pts:Some(pts),dts:Some(pts),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
  self.hist=hist;self.next=Some((f.stream(),f.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.bits,self.budget.clone());Ok(())}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if profile(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let(rate,bits)=profile(c,Direction::Encode).ok_or_else(||no("S302M profile required"))?;Ok(Box::new(EncSession::new(rate,bits,self.0.clone())))}
}
fn frame(b:&MemoryBudget,rate:u32,t:i64,bytes:&[u8])->Result<Frame>{
 Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(t,clock(rate))),
 AudioDesc{rate,channels:ChannelLayout::Stereo,samples_per_channel:bytes.len()/6,packing:PcmLayout::Interleaved},
 SampleId::S24Le,SharedBytes::copy_from_slice(b,bytes)?,FrameAnnotations::new(Some(Timestamp::new((bytes.len()/6) as i64,clock(rate))),Default::default())?)?))
}
pub fn encode_fixture(rate:u32,channels:u16,bits:u8,pts:i64,packet_samples:usize,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||channels!=2||!matches!(bits,20|24){return Err(no("S302M stereo fixed rates"))}
 if packet_samples==0||packet_samples>MAX_FRAMES||input.is_empty()||input.len()%6!=0||input.len()>MAX_FIXTURE_BYTES{return Err(bad("S302M fixture geometry"))}
 let budget=MemoryBudget::new(128*1024);let cfg=config(rate,channels,bits,Direction::Encode)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ENC{return Err(state("S302M wrong encoder"))}
 let Instance::Encode(mut enc)=chosen.open()?.instance else{return Err(state("S302M missing encoder"))};
 let mut raw=Vec::new();let mut t=pts;
 for b in input.chunks(packet_samples*6){
  let n=b.len()/6;
  match enc.push(frame(&budget,rate,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("S302M unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(pkt)=enc.pull()?else{return Err(state("S302M missing output"))};
  if pkt.pts()!=Some(Timestamp::new(t,clock(rate)))||pkt.dts()!=pkt.pts()||pkt.duration()!=Some(Timestamp::new(n as i64,clock(rate)))||!pkt.flags().key||pkt.payload().len()!=n*pair_bytes(bits)+4||pkt.stream()!=StreamId(0)||pkt.epoch()!=Epoch(0){return Err(state("S302M packet contract"))}
  raw.extend_from_slice(pkt.payload().as_slice());if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("S302M unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("S302M PTS overflow"))?;
 }
 enc.finish()?;if !matches!(enc.pull()?,PullOutcome::Eof){return Err(state("S302M unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn known_pairs_and_canonical(){
 let p20=[0,0,0,0x10,0,0,0xf0,0xff,0xff,0x40,0x23,1];
 let(h,w)=encode_pcm(&p20,20,0).unwrap();
 assert_eq!(h,2);assert_eq!(w,[0,12,0,0x10,0,0,1,128,0,0,255,255,0xf0,0x2c,0x48,0]);
 assert_eq!(predictor(&w,20,0).unwrap().1,p20);assert!(predictor(&w,24,0).is_err());
 let p24=[0,0,0,1,0,0,255,255,255,0x34,0x12,0];
 let(_,w)=encode_pcm(&p24,24,0).unwrap();
 assert_eq!(w,[0,14,0,0x20,0,0,0,0x18,0,0,0,255,255,255,2,0xc4,0x80,0]);assert_eq!(predictor(&w,24,0).unwrap().1,p24);
 assert!(encode_pcm(&p24,20,0).is_err());assert!(encode_pcm(&[0,0x72,0xf8,0,0x1f,0x4e],24,0).is_err());
 }
 #[test]fn pressure_quota_reset(){
 let input=MemoryBudget::new(1024);
 let mut s=EncSession::new(48000,24,MemoryBudget::new(11));let f=|t|frame(&input,48000,t,&[0,0,0,1,0,0]).unwrap();
 s.submit(&f(0)).unwrap();assert!(matches!(s.submit(&f(1)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(p)=s.receive().unwrap()else{panic!()};let first=p.payload().as_slice().to_vec();
 assert!(s.submit(&f(1)).is_err());drop(p);assert!(s.submit(&f(2)).is_err());s.submit(&f(1)).unwrap();
 s.discard(Epoch(1)).unwrap();s.submit(&f(100)).unwrap();let PullOutcome::Item(q)=s.receive().unwrap()else{panic!()};assert_eq!(q.payload().as_slice(),first);
 let mut d=Session::new(48000,24,MemoryBudget::new(6));let p=|t|packet(&input,48000,24,t,&first).unwrap();d.submit(&p(0)).unwrap();assert!(matches!(d.submit(&p(1)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!()};assert_eq!(a.bytes(),&[0,0,0,1,0,0]);assert!(d.submit(&p(1)).is_err());drop(a);assert!(d.submit(&p(2)).is_err());d.submit(&p(1)).unwrap();
 }
}
