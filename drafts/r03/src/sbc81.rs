//! Native SBC packet codec using admitted MIT nanoaudio scalar-only backend.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder, Encoder, PullOutcome, SubmitStatus, PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,DecodeFactory,EncodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
use fm_core::stream::StreamOptions;


use nanoaudio_sbc::{SbcDecoder,SbcEncoder,SbcParameters,SbcChannelMode,SbcAllocation};
use nanoaudio_core::codec::{Decoder as NcDecoder,Encoder as NcEncoder};
const ID:&str="native.sbc.decode";
pub const MAX_FIXTURE_BYTES:usize=256*1024;
pub const MAX_PCM_BYTES:usize=256*1024;
fn params(rate:u32,ch:u16)->SbcParameters{SbcParameters{sample_rate:rate,channel_mode:if ch==1{SbcChannelMode::Mono}else{SbcChannelMode::JointStereo},allocation:SbcAllocation::Loudness,blocks:16,subbands:8,bitpool:if ch==1{32}else{53}}}
fn extent(b:&[u8],rate:u32,ch:usize)->Result<usize>{
 let p=SbcParameters::parse(b).map_err(|_|bad("SBC frame header"))?;
 if b.first()!=Some(&0x9c)||p.sample_rate!=rate||usize::from(p.channels())!=ch||p.blocks!=16||p.subbands!=8||p.bitpool>53||(rate==16000&&p.channel_mode==SbcChannelMode::Stereo)||p.allocation!=SbcAllocation::Loudness||!matches!(p.channel_mode,SbcChannelMode::Mono|SbcChannelMode::Stereo|SbcChannelMode::JointStereo)||p.frame_length()!=b.len(){return Err(no("SBC bounded exact frame profile"))}
 Ok(p.samples_per_channel())
}
// Named standard SBC profiles: exact mode/allocation/block/subband geometry
// and qualified high-quality bitpool; legacy default retains its old wire set.
fn named(rate:u32,ch:u16,name:&str)->Option<SbcParameters>{
 if name=="msbc-raw"{return (rate==16000&&ch==1).then_some(SbcParameters::MSBC)}
 if !admitted_rate(rate)||name.len()>32{return None}let v:Vec<&str>=name.split('-').collect();if !matches!(v.len(),5|6)||v[0]!="sbc"{return None}
 let mode=match v[1]{"mono"=>SbcChannelMode::Mono,"dual"=>SbcChannelMode::DualChannel,"stereo"=>SbcChannelMode::Stereo,"joint"=>SbcChannelMode::JointStereo,_=>return None};
 let allocation=match v[2]{"loud"=>SbcAllocation::Loudness,"snr"=>SbcAllocation::Snr,_=>return None};
 let blocks=match v[3]{"b4"=>4,"b8"=>8,"b12"=>12,"b16"=>16,_=>return None};
 let subbands=match v[4]{"s4"=>4,"s8"=>8,_=>return None};
 let bitpool=if v.len()==6{match (subbands,mode,v[5]){(4,SbcChannelMode::Mono|SbcChannelMode::DualChannel,"p16")=>16,(4,SbcChannelMode::Stereo|SbcChannelMode::JointStereo,"p32")=>32,(8,SbcChannelMode::Mono|SbcChannelMode::DualChannel,"p32")=>32,(8,SbcChannelMode::Stereo|SbcChannelMode::JointStereo,"p64")=>64,_=>return None}}else{match (subbands,mode){(4,SbcChannelMode::Mono|SbcChannelMode::DualChannel)=>32,(4,_)=>53,(8,SbcChannelMode::Mono|SbcChannelMode::DualChannel)=>40,(8,_)=>80,_=>return None}};
 // Independently measured pulse crossdecode failures, not admitted.
 if rate==16000&&mode==SbcChannelMode::JointStereo&&allocation==SbcAllocation::Loudness&&subbands==8&&((bitpool==80&&matches!(blocks,12|16))||(bitpool==64&&blocks==16)){return None}
 let p=SbcParameters{sample_rate:rate,channel_mode:mode,allocation,blocks,subbands,bitpool};if u16::from(p.channels())!=ch||p.validate().is_err(){return None}Some(p)
}
fn extent_profile(b:&[u8],rate:u32,ch:usize,exact:Option<SbcParameters>)->Result<usize>{
 let Some(p)=exact else{return extent(b,rate,ch)};let q=SbcParameters::parse(b).map_err(|_|bad("SBC named header"))?;
 if p.is_msbc(){
  // Raw mSBC only: 57 bytes, AD 00 00, two zero terminal pad bits.
  // No Bluetooth H2 transport header, packet sequence or 60-byte wrapper.
  if b.len()!=57||b.get(..3)!=Some(&[0xad,0,0])||b[56]&3!=0||p!=q{return Err(no("mSBC raw exact profile"))}
 }else if b.first()!=Some(&0x9c)||p!=q||b.len()!=p.frame_length(){return Err(no("SBC exact named profile"))}Ok(p.samples_per_channel())
}
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,16000|32000|44100|48000)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked SBC rate")}
fn probe(c:&OpenConfig,dir:Direction)->Option<(u32,u16,Option<SbcParameters>)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="sbc"||c.direction()!=dir||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 let ch=a.channels?;if s.time_base()!=Some(clock(r))||!matches!(ch,1|2)||a.sample_id!=Some(SampleId::S16Le)||a.packing!=Some(SamplePacking::Interleaved){return None}
 if p.coding==Default::default(){return Some((r,ch,None))}
 let Some(fm_core::params::ProfileId::Named(name))=&p.coding.profile else{return None};let hint=fm_core::params::CodingHints{profile:Some(fm_core::params::ProfileId::Named(name.clone())),..Default::default()};if p.coding!=hint{return None}let exact=named(r,ch,name)?;if dir==Direction::Encode&&exact.is_msbc(){return None} // fullband noise source gate fails; decode only
 Some((r,ch,Some(exact)))
}
struct Session{decoder:SbcDecoder,rate:u32,channels:u16,exact:Option<SbcParameters>,budget:MemoryBudget,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self::with_profile(rate,channels,budget,None)}fn with_profile(rate:u32,channels:u16,budget:MemoryBudget,exact:Option<SbcParameters>)->Self{Self{decoder:SbcDecoder::new(),rate,channels,exact,budget,out:None,next:None,drain:false}}}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("SBC decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let ch=usize::from(self.channels);let n=extent_profile(b,self.rate,ch,self.exact)?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("SBC packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("SBC PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("SBC clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("SBC clock overflow"))?;
  if n*ch*2>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("SBC PCM quota"))}
  let mut candidate=self.decoder.clone();let mut samples=[0i16;256];
  let done=candidate.decode(b,&mut samples).map_err(|_|bad("SBC backend decode"))?;
  if done.consumed!=b.len()||done.produced!=n*ch{return Err(bad("SBC backend extent"))}
  let raw:Vec<u8>=samples[..done.produced].iter().flat_map(|x|x.to_le_bytes()).collect();
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::S16Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.decoder=candidate;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::with_profile(self.rate,self.channels,self.budget.clone(),self.exact);Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let (rate,ch,exact)=probe(c,Direction::Decode).ok_or_else(||no("SBC profile required"))?;Ok(Box::new(Session::with_profile(rate,ch,self.0.clone(),exact)))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"sbc".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;
 b.register(Capability::new("native.sbc.encode".into(),"sbc".into(),vec![],MediaKind::Audio,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;
 Ok(())
}
fn config(rate:u32,ch:u16,direction:Direction)->Result<OpenConfig>{config_profile(rate,ch,direction,None)}
fn config_profile(rate:u32,ch:u16,direction:Direction,name:Option<&str>)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"sbc",StreamOptions{time_base:Some(clock(rate)),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:fm_core::params::CodingHints{profile:name.map(|x|fm_core::params::ProfileId::Named(x.into())),..Default::default()}}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,ch:usize,t:i64,bytes:&[u8])->Result<Packet>{packet_profile(b,rate,ch,t,bytes,None)}
fn packet_profile(b:&MemoryBudget,rate:u32,ch:usize,t:i64,bytes:&[u8],exact:Option<SbcParameters>)->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(extent_profile(bytes,rate,ch,exact)? as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{fixture_impl(rate,channels,pts,input,None)}
pub fn fixture82(rate:u32,channels:u16,name:&str,pts:i64,input:&[u8])->Result<Vec<u8>>{fixture_impl(rate,channels,pts,input,Some(name))}
pub fn msbc_fixture83(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{fixture_impl(rate,channels,pts,input,Some("msbc-raw"))}
fn fixture_impl(rate:u32,channels:u16,pts:i64,input:&[u8],name:Option<&str>)->Result<Vec<u8>>{
 let exact=match name{Some(x)=>Some(named(rate,channels,x).ok_or_else(||no("SBC named profile"))?),None=>None};
 if !admitted_rate(rate)||!matches!(channels,1|2){return Err(no("SBC mono/stereo and fixed rates only"))}
 let ch=channels as usize;if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("SBC fixture input extent"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config_profile(rate,channels,Direction::Decode,name)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("SBC fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("SBC decode missing"))};
 let mut raw=Vec::new();let mut t=pts;let mut left=input;
 while !left.is_empty(){
  let p=SbcParameters::parse(left).map_err(|_|bad("SBC fixture header"))?;
  let len=p.frame_length();if left.len()<len{return Err(bad("SBC fixture truncated frame"))}
  let (b,rest)=left.split_at(len);left=rest;let n=extent_profile(b,rate,ch,exact)?;
  match dec.push(packet_profile(&budget,rate,ch,t,b,exact)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("SBC unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("SBC missing decoded frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;

  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("SBC decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("SBC PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("SBC unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("SBC fixture PTS overflow"))?;

 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("SBC unexpected drain"))}Ok(raw)
}

struct Encoding{encoder:SbcEncoder,rate:u32,channels:u16,exact:Option<SbcParameters>,budget:MemoryBudget,out:Option<Packet>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Encoding{fn new(rate:u32,channels:u16,budget:MemoryBudget)->Self{Self::with_profile(rate,channels,budget,None)}fn with_profile(rate:u32,channels:u16,budget:MemoryBudget,exact:Option<SbcParameters>)->Self{Self{encoder:SbcEncoder::new(exact.unwrap_or_else(||params(rate,channels))).expect("validated SBC params"),rate,channels,exact,budget,out:None,next:None,drain:false}}}
impl CodecBackend<Frame,Packet> for Encoding{
 fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
  if self.drain{return Err(state("SBC encoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let Frame::Audio(a)=frame else{return Err(no("SBC encoder requires audio"))};
  let d=a.desc();let ch=usize::from(self.channels);let n=d.samples_per_channel;
  if d.rate!=self.rate||d.channels!=if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}||d.packing!=PcmLayout::Interleaved||a.format()!=SampleId::S16Le||n!=self.exact.unwrap_or_else(||params(self.rate,self.channels)).samples_per_channel()||a.bytes().len()!=n*ch*2{return Err(bad("SBC PCM descriptor mismatch"))}
  if !frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(no("SBC frame annotations"))}
  let pts=frame.pts().ok_or_else(||bad("SBC PTS required"))?;
  if pts.base()!=clock(self.rate)||frame.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(frame.stream(),frame.epoch(),pts.ticks())){return Err(bad("SBC frame clock discontinuity"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("SBC PTS overflow"))?;
  let size=self.exact.unwrap_or_else(||params(self.rate,self.channels)).frame_length();
  if size>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("SBC bitstream quota"))}
  let mut candidate=self.encoder.clone();
  let pcm:Vec<i16>=a.bytes().chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
  let mut raw=vec![0u8;size];
  let done=candidate.encode(&pcm,&mut raw).map_err(|_|bad("SBC backend encode"))?;
  if done.consumed!=pcm.len()||done.produced!=size{return Err(bad("SBC backend extent"))}
  extent_profile(&raw,self.rate,ch,self.exact)?;
  self.out=Some(Packet::new(frame.stream(),frame.epoch(),SharedBytes::copy_from_slice(&self.budget,&raw)?,PacketHeader{pts:Some(pts),dts:Some(pts),duration:frame.duration(),..Default::default()},Default::default())?);
  self.encoder=candidate;self.next=Some((frame.stream(),frame.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::with_profile(self.rate,self.channels,self.budget.clone(),self.exact);Ok(())}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let (rate,ch,exact)=probe(c,Direction::Encode).ok_or_else(||no("SBC encode profile required"))?;Ok(Box::new(Encoding::with_profile(rate,ch,self.0.clone(),exact)))}
}
fn pcm_frame(b:&MemoryBudget,rate:u32,ch:u16,pts:i64,input:&[u8])->Result<Frame>{pcm_frame_profile(b,rate,ch,pts,input,None)}
fn pcm_frame_profile(b:&MemoryBudget,rate:u32,ch:u16,pts:i64,input:&[u8],exact:Option<SbcParameters>)->Result<Frame>{
 if !admitted_rate(rate)||!matches!(ch,1|2)||input.is_empty()||input.len()%(usize::from(ch)*2)!=0||input.len()!=exact.unwrap_or_else(||params(rate,ch)).samples_per_channel()*usize::from(ch)*2{return Err(bad("SBC fixture PCM extent"))}
 let n=input.len()/(usize::from(ch)*2);let t=clock(rate);
 Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(pts,t)),AudioDesc{rate,channels:if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved},SampleId::S16Le,SharedBytes::copy_from_slice(b,input)?,FrameAnnotations::new(Some(Timestamp::new(n as i64,t)),Default::default())?)?))
}
pub fn encode_fixture(rate:u32,ch:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{encode_impl(rate,ch,pts,input,None)}
pub fn encode_fixture82(rate:u32,ch:u16,name:&str,pts:i64,input:&[u8])->Result<Vec<u8>>{encode_impl(rate,ch,pts,input,Some(name))}
fn encode_impl(rate:u32,ch:u16,pts:i64,input:&[u8],name:Option<&str>)->Result<Vec<u8>>{
 let exact=match name{Some(x)=>Some(named(rate,ch,x).ok_or_else(||no("SBC named profile"))?),None=>None};let n=exact.unwrap_or_else(||params(rate,ch)).samples_per_channel();
 let budget=MemoryBudget::new(64*1024);if !admitted_rate(rate)||!matches!(ch,1|2){return Err(no("SBC encode profile"))}
 let cat=crate::catalog(&budget)?;let cfg=config_profile(rate,ch,Direction::Encode,name)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!="native.sbc.encode"{return Err(state("SBC wrong encoder"))}
 let Instance::Encode(mut enc)=chosen.open()?.instance else{return Err(state("SBC missing encoder"))};
 let stride=n*usize::from(ch)*2;if input.is_empty()||input.len()>MAX_PCM_BYTES||input.len()%stride!=0{return Err(bad("SBC whole PCM frames required"))}
 let mut output=Vec::new();let mut t=pts;
 for b in input.chunks_exact(stride){
  let frame=pcm_frame_profile(&budget,rate,ch,t,b,exact)?;
  let at=frame.pts();let d=frame.duration();
  match enc.push(frame){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("SBC unexpected pressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(p)=enc.pull()?else{return Err(state("SBC encoder output missing"))};
  if p.pts()!=at||p.dts()!=at||p.duration()!=d||!matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("SBC encoder packet contract"))}
  output.extend_from_slice(p.payload().as_slice());t=t.checked_add(n as i64).ok_or_else(||bad("SBC fixture clock overflow"))?;
 }
 enc.finish()?;if !matches!(enc.pull()?,PullOutcome::Eof){return Err(state("SBC drain contract"))}
 Ok(output)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn codec_and_backpressure(){
  let mem=MemoryBudget::new(1024);let input=vec![0u8;256];
  let mut e=Encoding::new(44100,1,mem.clone());
  let f=|t|pcm_frame(&mem,44100,1,t,&input).unwrap();
  e.submit(&f(0)).unwrap();assert!(matches!(e.submit(&f(128)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};let wire=p.payload().as_slice().to_vec();
  assert!(e.submit(&f(127)).is_err());e.submit(&f(128)).unwrap();e.discard(Epoch(1)).unwrap();e.submit(&f(0)).unwrap();
  let PullOutcome::Item(q)=e.receive().unwrap()else{panic!()};assert_eq!(q.payload().as_slice(),wire);
  let mut d=Session::new(44100,1,mem.clone());let p=|t|packet(&mem,44100,1,t,&wire).unwrap();
  d.submit(&p(0)).unwrap();assert!(matches!(d.submit(&p(128)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!()};assert_eq!(a.desc().samples_per_channel,128);
  assert!(d.submit(&p(127)).is_err());d.submit(&p(128)).unwrap();
 }
 #[test]fn msbc_raw_decode_only_and_lower_bitpool_contract(){
  let p=named(16000,1,"msbc-raw").unwrap();assert_eq!(p.samples_per_channel(),120);assert_eq!(p.frame_length(),57);
  let d=config_profile(16000,1,Direction::Decode,Some("msbc-raw")).unwrap();let e=config_profile(16000,1,Direction::Encode,Some("msbc-raw")).unwrap();assert_eq!(probe(&d,Direction::Decode),Some((16000,1,Some(p))));assert!(probe(&e,Direction::Encode).is_none());
  let mut w=vec![0u8;57];SbcEncoder::new(p).unwrap().encode(&[0i16;120],&mut w).unwrap();assert_eq!(extent_profile(&w,16000,1,Some(p)).unwrap(),120);let mut reserved=w.clone();reserved[1]=1;assert!(extent_profile(&reserved,16000,1,Some(p)).is_err());let mut padded=w.clone();padded[56]|=1;assert!(extent_profile(&padded,16000,1,Some(p)).is_err());
  let m=MemoryBudget::new(1024);let mut session=Session::with_profile(16000,1,m.clone(),Some(p));let packet=packet_profile(&m,16000,1,0,&w,Some(p)).unwrap();session.submit(&packet).unwrap();let PullOutcome::Item(Frame::Audio(a))=session.receive().unwrap()else{panic!()};assert_eq!(a.desc().samples_per_channel,120);assert!(a.bytes().iter().all(|x|*x==0));
  let low=named(44100,2,"sbc-dual-snr-b4-s4-p16").unwrap();assert_eq!(low.bitpool,16);assert!(named(44100,2,"sbc-dual-snr-b4-s4-p32").is_none());assert!(named(44100,2,"sbc-dual-snr-b4-s8-p16").is_none());assert_ne!(low,named(44100,2,"sbc-dual-snr-b4-s4").unwrap());
 }
 #[test]fn mid_pool_eight_band_named_profiles(){
  let p=named(44100,2,"sbc-stereo-snr-b12-s8-p64").unwrap();assert_eq!(p.bitpool,64);assert_eq!(p.samples_per_channel(),96);
  let m=named(32000,1,"sbc-mono-loud-b8-s8-p32").unwrap();assert_eq!(m.bitpool,32);assert_eq!(m.samples_per_channel(),64);
  assert!(named(16000,2,"sbc-joint-loud-b12-s8-p64").is_some());assert!(named(16000,2,"sbc-joint-loud-b16-s8-p64").is_none());assert!(named(16000,2,"sbc-joint-loud-b12-s8").is_none());assert!(named(44100,2,"sbc-stereo-snr-b12-s8-p32").is_none());
  let budget=MemoryBudget::new(2048);let mut enc=Encoding::with_profile(44100,2,budget.clone(),Some(p));let input=vec![0u8;384];let f=pcm_frame_profile(&budget,44100,2,0,&input,Some(p)).unwrap();enc.submit(&f).unwrap();let PullOutcome::Item(packet)=enc.receive().unwrap()else{panic!()};assert_eq!(packet.duration(),Some(Timestamp::new(96,clock(44100))));let old=named(44100,2,"sbc-stereo-snr-b12-s8").unwrap();assert!(extent_profile(packet.payload().as_slice(),44100,2,Some(old)).is_err());let mut d=Session::with_profile(44100,2,budget,Some(p));d.submit(&packet).unwrap();let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!()};assert_eq!(a.desc().samples_per_channel,96);
 }
 #[test]fn named_short_frame_and_exact_configuration_reset(){
  let mem=MemoryBudget::new(1024);let name="sbc-dual-snr-b4-s4";let p=named(44100,2,name).unwrap();assert_eq!(p.samples_per_channel(),16);assert_eq!(p.bitpool,32);
  let cfg=config_profile(44100,2,Direction::Encode,Some(name)).unwrap();assert_eq!(probe(&cfg,Direction::Encode),Some((44100,2,Some(p))));
  assert!(named(16000,2,"sbc-joint-loud-b12-s8").is_none());assert!(named(16000,2,"sbc-joint-loud-b16-s8").is_none());assert!(named(44100,1,name).is_none());
  let raw=vec![0u8;64];let f=|t|pcm_frame_profile(&mem,44100,2,t,&raw,Some(p)).unwrap();let mut e=Encoding::with_profile(44100,2,mem.clone(),Some(p));
  assert!(matches!(e.submit(&f(0)).unwrap(),SubmitStatus::Accepted));let PullOutcome::Item(packet)=e.receive().unwrap()else{panic!()};let wire=packet.payload().as_slice().to_vec();assert_eq!(packet.duration(),Some(Timestamp::new(16,clock(44100))));assert!(e.submit(&f(128)).is_err());e.discard(Epoch(1)).unwrap();e.submit(&f(0)).unwrap();let PullOutcome::Item(q)=e.receive().unwrap()else{panic!()};assert_eq!(q.payload().as_slice(),wire);
  let mut d=Session::with_profile(44100,2,mem.clone(),Some(p));let pwrong=named(44100,2,"sbc-dual-loud-b4-s4").unwrap();let mut wrong=vec![0u8;pwrong.frame_length()];SbcEncoder::new(pwrong).unwrap().encode(&[0i16;32],&mut wrong).unwrap();let bad=packet_profile(&mem,44100,2,0,&wrong,Some(pwrong)).unwrap();assert!(d.submit(&bad).is_err());assert!(d.next.is_none());d.submit(&packet).unwrap();let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!()};assert_eq!(a.desc().samples_per_channel,16);d.discard(Epoch(1)).unwrap();assert!(matches!(d.submit(&packet).unwrap(),SubmitStatus::Accepted));
 }
 #[test]fn reject_crc_and_exact_extent(){
  let raw=vec![0u8;256];let mut enc=SbcEncoder::new(params(48000,1)).unwrap();let mut b=vec![0u8;params(48000,1).frame_length()];enc.encode(&[0i16;128],&mut b).unwrap();
  assert_eq!(extent(&b,48000,1).unwrap(),128);assert!(extent(&b[..b.len()-1],48000,1).is_err());assert!(extent(&b,44100,1).is_err());b[3]^=1;
  let m=MemoryBudget::new(1024);let mut s=Session::new(48000,1,m.clone());let p=packet(&m,48000,1,0,&b).unwrap();assert!(s.submit(&p).is_err());assert!(pcm_frame(&m,48000,1,0,&raw[..255]).is_err());
 }
}
