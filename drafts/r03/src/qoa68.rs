//! QOA packet decoder and independent native encoder per CC0 public specification draft 0.2 (2023-03-31), https://qoaformat.org/qoa-specification-draft-02.pdf.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder, Encoder, PullOutcome, SubmitStatus, PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,DecodeFactory,EncodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
use fm_core::stream::StreamOptions;


const ID:&str="native.qoa.decode";
const MAX_PACKET_BYTES:usize=4136;
pub const MAX_FIXTURE_BYTES:usize=MAX_PACKET_BYTES;
pub const MAX_PCM_BYTES:usize=5120*2*2;
#[derive(Clone,Copy,Debug,Eq,PartialEq,Default)]
struct Lms { history:[i32;4], weights:[i32;4] }
// round((quantized_scale + 1)^2.75) from the normative public formula.
const SCALE:[i32;16]=[1, 7, 21, 45, 84, 138, 211, 304, 421, 562, 731, 928, 1157, 1419, 1715, 2048];
fn extent(b:&[u8],rate:u32,ch:usize)->Result<usize>{
 if b.len()<8||b.len()>MAX_PACKET_BYTES||!matches!(ch,1|2)||b[0] as usize!=ch||u32::from_be_bytes([0,b[1],b[2],b[3]])!=rate {return Err(bad("QOA packet header/configuration mismatch"))}
 let n=usize::from(u16::from_be_bytes([b[4],b[5]]));
 let size=usize::from(u16::from_be_bytes([b[6],b[7]]));
 if !(1..=5120).contains(&n)||size!=b.len()||size!=8+16*ch+8*n.div_ceil(20)*ch{return Err(bad("QOA exact frame and slice extent required"))}
 Ok(n)
}
fn predictor(b:&[u8],rate:u32,ch:usize)->Result<Vec<u8>> {
 let n=extent(b,rate,ch)?; let mut lms=[Lms::default();2];
 for (state,h) in lms.iter_mut().zip(b[8..8+16*ch].chunks_exact(16)) {
  for i in 0..4 {
   state.history[i]=i32::from(i16::from_be_bytes([h[2*i],h[2*i+1]]));
   state.weights[i]=i32::from(i16::from_be_bytes([h[8+2*i],h[9+2*i]]));
  }
 }
 let mut raw=vec![0;n*ch*2];
 for (i,word) in b[8+16*ch..].chunks_exact(8).enumerate(){
  let w=u64::from_be_bytes(word.try_into().unwrap());
  let c=i%ch;let first=i/ch*20;let count=(n-first).min(20);
  let sf=SCALE[(w>>60) as usize];
  let h=&mut lms[c];
  for j in 0..count {
   let q=((w>>(57-3*j))&7) as usize;
   let mag=(sf*[3,10,18,28][q/2]+2)/4;let r=if q%2==0{mag}else{-mag};
   let sum=h.history.iter().zip(h.weights).map(|(&a,v)|i64::from(a)*i64::from(v)).sum::<i64>();
   if i32::try_from(sum).is_err(){return Err(no("QOA predictor accumulator outside bounded signed32 profile"))}
   let value=((sum>>13)+i64::from(r)).clamp(-32768,32767) as i32;
   let p=((first+j)*ch+c)*2;raw[p..p+2].copy_from_slice(&(value as i16).to_le_bytes());
   for k in 0..4 {h.weights[k]=h.weights[k].checked_add(if h.history[k]<0 {-(r>>4)}else{r>>4}).ok_or_else(||bad("QOA weight overflow"))?;}
   h.history.rotate_left(1);h.history[3]=value;
  }
 }
 Ok(raw)
}
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,16000|22050|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked QOA rate")}
fn probe(c:&OpenConfig,dir:Direction)->Option<(u32,u16)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="qoa"||c.direction()!=dir||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 (p.coding==Default::default()&&s.time_base()==Some(clock(r))&&matches!(a.channels,Some(1|2))&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some((r,a.channels?))
}
struct Session{rate:u32,channels:u16,budget:MemoryBudget,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,out:None,next:None,drain:false}}}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("QOA decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);let n=extent(b,self.rate,ch)?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("QOA packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("QOA PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("QOA clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("QOA clock overflow"))?;
  if n*ch*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("QOA PCM quota"))}
  let raw=predictor(b,self.rate,ch)?;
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
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch)=probe(c,Direction::Decode).ok_or_else(||no("QOA profile required"))?;Ok(Box::new(Session::new(rate,ch,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"qoa".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;
 b.register(Capability::new("native.qoa.encode".into(),"qoa".into(),vec![],MediaKind::Audio,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;
 Ok(())
}
fn config(rate:u32,ch:u16,direction:Direction)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"qoa",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,ch:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(extent(bytes,rate,ch)? as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||!matches!(channels,1|2){return Err(no("QOA mono/stereo and fixed sample rates only"))}
 let ch=channels as usize;let n=extent(input,rate,ch)?;
 let budget=MemoryBudget::new(64*1024);let cfg=config(rate,channels,Direction::Decode)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("QOA fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("QOA decode missing"))};
 let mut raw=Vec::new();let t=pts;
 for b in [input]{
  match dec.push(packet(&budget,rate,ch,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("QOA unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("QOA missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;

  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("QOA decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("QOA PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("QOA unexpected output"))}

 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("QOA unexpected drain"))}Ok(raw)
}

// Independent native encoder extension: the R00 FFmpeg source inventory has
// no QOA encoder. Each access unit is self-contained and begins with a fresh
// predictor. Per slice, try all 16 scale factors; greedily minimize per-sample
// reconstruction error, then choose the least aggregate squared error.
fn encode_payload(input:&[u8],rate:u32,ch:usize)->Result<Vec<u8>> {
 if !matches!(ch,1|2)||!admitted_rate(rate)||input.is_empty()||input.len()%(2*ch)!=0||input.len()>5120*2*ch{return Err(bad("QOA PCM frame extent"))}
 let n=input.len()/(2*ch);
 let extent=8+ch*16+n.div_ceil(20)*ch*8;
 let sample=|j:usize,c:usize| i32::from(i16::from_le_bytes(input[(j*ch+c)*2..(j*ch+c)*2+2].try_into().unwrap()));
 let mut b=Vec::with_capacity(extent);
 b.push(ch as u8);b.extend_from_slice(&rate.to_be_bytes()[1..]);b.extend_from_slice(&(n as u16).to_be_bytes());b.extend_from_slice(&(extent as u16).to_be_bytes());
 let mut lms=[Lms::default();2];
 for (c,h) in lms[..ch].iter_mut().enumerate(){
  h.history=[sample(0,c);4];h.weights=[0,0,0,8192];
  for &v in h.history.iter().chain(&h.weights){b.extend_from_slice(&(v as i16).to_be_bytes());}
 }
 for first in (0..n).step_by(20){
  for (c,anchor) in lms[..ch].iter_mut().enumerate(){
   let mut best:Option<(i64,u64,Lms)>=None;
   for (idx,&sf) in SCALE.iter().enumerate(){
    let mut h=*anchor;let mut word=(idx as u64)<<60;let mut err=0i64;let mut valid=true;
    for j in 0..(n-first).min(20){
     let sum=h.history.iter().zip(h.weights).map(|(&a,v)|i64::from(a)*i64::from(v)).sum::<i64>();
     if i32::try_from(sum).is_err(){valid=false;break}
     let target=i64::from(sample(first+j,c));
     let mut chosen=(i64::MAX,i64::MAX,0usize,0i32,0i32);
     for q in 0..8 {
      let mag=(sf*[3,10,18,28][q/2]+2)/4;let r=if q%2==0{mag}else{-mag};
      let unbounded=(sum>>13)+i64::from(r);
      let val=unbounded.clamp(-32768,32767) as i32;
      let error=(target-i64::from(val)).pow(2);
      let next_hint=(target-unbounded).abs();
      if (error,next_hint)<(chosen.0,chosen.1){chosen=(error,next_hint,q,r,val);}
     }
     let (e,_,q,r,v)=chosen;err+=e;word|=(q as u64)<<(57-3*j);
     for k in 0..4{h.weights[k]=h.weights[k].checked_add(if h.history[k]<0{-(r>>4)}else{r>>4}).ok_or_else(||bad("QOA encode weight overflow"))?;}
     h.history.rotate_left(1);h.history[3]=v;
    }
    // Regularize large predictor weights to limit unstable future slices.
    let norm=h.weights.iter().map(|&v|i64::from(v).pow(2)).sum::<i64>();
    let score=err+(norm-250_000_000).max(0)*4;
    if valid && best.as_ref().map_or(true,|z|score<z.0){best=Some((score,word,h))}
   }
   let (_,word,h)=best.ok_or_else(||no("QOA encode predictor exceeds bounded profile"))?;
   b.extend_from_slice(&word.to_be_bytes());*anchor=h;
  }
 }
 Ok(b)
}
struct Encoding{rate:u32,channels:u16,budget:MemoryBudget,out:Option<Packet>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Encoding{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self{rate,channels,budget,out:None,next:None,drain:false}}}
impl CodecBackend<Frame,Packet> for Encoding{
 fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
  if self.drain{return Err(state("QOA encoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let Frame::Audio(a)=frame else{return Err(no("QOA encoder requires audio"))};
  let d=a.desc();let ch=usize::from(self.channels);let n=d.samples_per_channel;
  if d.rate!=self.rate||d.channels!=if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}||d.packing!=PcmLayout::Interleaved||a.format()!=SampleId::S16Le||!(1..=5120).contains(&n)||a.bytes().len()!=n*ch*2{return Err(bad("QOA PCM descriptor mismatch"))}
  if !frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(no("QOA frame annotations"))}
  let pts=frame.pts().ok_or_else(||bad("QOA PTS required"))?;
  if pts.base()!=clock(self.rate)||frame.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(frame.stream(),frame.epoch(),pts.ticks())){return Err(bad("QOA frame clock discontinuity"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("QOA PTS overflow"))?;
  let size=8+16*ch+8*n.div_ceil(20)*ch;
  if size>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("QOA bitstream quota"))}
  let raw=encode_payload(a.bytes(),self.rate,ch)?;
  self.out=Some(Packet::new(frame.stream(),frame.epoch(),SharedBytes::copy_from_slice(&self.budget,&raw)?,PacketHeader{pts:Some(pts),dts:Some(pts),duration:frame.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
  self.next=Some((frame.stream(),frame.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.rate,self.channels,self.budget.clone());Ok(())}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let (rate,ch)=probe(c,Direction::Encode).ok_or_else(||no("QOA encode profile required"))?;Ok(Box::new(Encoding::new(rate,ch,self.0.clone())))}
}
fn pcm_frame(b:&MemoryBudget,rate:u32,ch:u16,pts:i64,input:&[u8])->Result<Frame>{
 if !admitted_rate(rate)||!matches!(ch,1|2)||input.is_empty()||input.len()%(usize::from(ch)*2)!=0||input.len()>5120*usize::from(ch)*2{return Err(bad("QOA fixture PCM extent"))}
 let n=input.len()/(usize::from(ch)*2);let t=clock(rate);
 Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(pts,t)),AudioDesc{rate,channels:if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved},SampleId::S16Le,SharedBytes::copy_from_slice(b,input)?,FrameAnnotations::new(Some(Timestamp::new(n as i64,t)),Default::default())?)?))
}
pub fn encode_fixture(rate:u32,ch:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let budget=MemoryBudget::new(64*1024);if !admitted_rate(rate)||!matches!(ch,1|2){return Err(no("QOA encode profile"))}
 let cat=crate::catalog(&budget)?;let cfg=config(rate,ch,Direction::Encode)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!="native.qoa.encode"{return Err(state("QOA wrong encoder"))}
 let Instance::Encode(mut enc)=chosen.open()?.instance else{return Err(state("QOA missing encoder"))};
 let frame=pcm_frame(&budget,rate,ch,pts,input)?;
 let t=frame.pts();let d=frame.duration();
 match enc.push(frame){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("QOA unexpected pressure")),Err(e)=>return Err(e.error)}
 enc.finish()?;let PullOutcome::Item(p)=enc.pull()?else{return Err(state("QOA encoder output missing"))};
 if !p.flags().key||p.pts()!=t||p.dts()!=t||p.duration()!=d||!matches!(enc.pull()?,PullOutcome::Eof){return Err(state("QOA encoder packet contract"))}
 Ok(p.payload().as_slice().to_vec())
}
#[cfg(test)]
mod tests{
 use super::*;
 fn mono()->Vec<u8>{let mut a=vec![1,0,0xac,0x44,0,20,0,32];a.resize(32,0);a}
 #[test]fn silence_anchor_and_partial_frames(){
  let mut b=mono();assert_eq!(predictor(&b,44100,1).unwrap(),[1,0].repeat(20));
  b[5]=1;assert_eq!(predictor(&b,44100,1).unwrap(),[1,0]);b[5]=0;assert!(predictor(&b,44100,1).is_err());
  b[5]=1;assert!(predictor(&b,48000,1).is_err());assert!(predictor(&b[..31],44100,1).is_err());
 }
 #[test]fn bounded_arithmetic(){
  let mut b=mono();b[8..24].fill(0x80);
  for x in b[8..24].chunks_exact_mut(2){x[1]=0;}
  assert!(predictor(&b,44100,1).is_err());
 }
 #[test]fn encode_quality_and_independent_frames(){
  let input:Vec<_>=(0..713).flat_map(|i|[((i*17)%9000-4500) as i16,((i*31)%12000-6000) as i16]).flat_map(i16::to_le_bytes).collect();
  let wire=encode_payload(&input,48000,2).unwrap();
  assert_eq!(wire,encode_payload(&input,48000,2).unwrap());
  let decoded=predictor(&wire,48000,2).unwrap();
  assert_eq!(decoded.len(),input.len());
  assert!(decoded.chunks_exact(2).zip(input.chunks_exact(2)).map(|(a,b)|{let d=i64::from(i16::from_le_bytes(a.try_into().unwrap()))-i64::from(i16::from_le_bytes(b.try_into().unwrap()));d*d}).sum::<i64>()<1000*1000*1426);
  assert!(encode_payload(&input[..input.len()-1],48000,2).is_err());
  assert!(encode_payload(&input,8000,2).is_err());
 }
 #[test]fn encoder_slot_contract(){
  let input=MemoryBudget::new(2048);let mem=MemoryBudget::new(32);
  let mut e=Encoding::new(44100,1,mem);let data=[0u8;40];
  let p=|t|pcm_frame(&input,44100,1,t,&data).unwrap();
  e.submit(&p(0)).unwrap();
  assert!(matches!(e.submit(&p(20)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(a)=e.receive().unwrap()else{panic!()};assert!(a.flags().key);
  assert!(e.submit(&p(20)).is_err());drop(a);assert!(e.submit(&p(19)).is_err());
  e.submit(&p(20)).unwrap();
  e.discard(Epoch(1)).unwrap();e.submit(&p(-20)).unwrap();
  e.finish().unwrap();let PullOutcome::Item(q)=e.receive().unwrap()else{panic!()};assert_eq!(q.pts().unwrap().ticks(),-20);
  assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));
 }
 #[test]fn pressure_reset_and_clock(){
  let mem=MemoryBudget::new(40);let input=MemoryBudget::new(300);
  let mut s=Session::new(44100,1,mem);
  let wire=mono();let p=|t|packet(&input,44100,1,t,&wire).unwrap();
  s.submit(&p(0)).unwrap();
  assert!(matches!(s.submit(&p(20)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(frame)=s.receive().unwrap()else{panic!()};
  assert!(s.submit(&p(20)).is_err());drop(frame);assert!(s.submit(&p(19)).is_err());
  s.submit(&p(20)).unwrap();
  let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap()else{panic!()};assert_eq!(a.bytes(),[1,0].repeat(20));drop(a);
  s.discard(Epoch(1)).unwrap();s.submit(&p(-20)).unwrap();
  s.finish().unwrap();let PullOutcome::Item(_)=s.receive().unwrap()else{panic!()};
  assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
 }
}
