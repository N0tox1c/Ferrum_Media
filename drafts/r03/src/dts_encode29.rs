//! DTS Core encoder: native pinned oxideav-dts, 24/32/48 kHz mono/stereo,
//! plus 24/32/48 kHz 3.0, 24/32/48 kHz quad(side), 24/32/48 kHz 5.0(side), 24/32/48 kHz 5.1(side) explicitly named 1536 kbit/s profiles;
//! 768 kbit/s raw BE. Exactly 512 input samples/frame; vendor has 1280
//! samples of analysis lookahead, no extra coded samples for whole frames.
//! Frame queues and per-epoch ingress bounded; no hidden partial padding.
//! Alternate named 2.1 / 3.1 / 4.1-side at 24/32/48 kHz, mode-2 LFE, 1536 kbit/s.
//! Additional six indexed clocks for non-LFE modes; 22.05/44.1 kHz 5.1.
//! Alternate named 2.1 / 3.1 / 4.1-side also at 22.05/44.1 kHz.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus,PushOutcome,Encoder};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,EncodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use fm_core::stream::StreamOptions;
use oxideav_dts as dts;
use std::collections::VecDeque;
const SAMPLES:usize=512;
const PACKET_BYTES:usize=1024;
const MAX_FRAMES:usize=1024;
const LOOK_FRAMES:usize=3;
const ID:&str="rust.oxideav-dts.dts.encode";
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
#[derive(Clone,Copy)]
struct Profile{rate:u32,ch:u16,base:TimeBase,alt_lfe:bool,br:u32}
impl Profile {
 fn new(rate:u32,ch:u16)->Option<Self>{if !(matches!(rate,8000|11025|12000|16000|22050|24000|32000|44100|48000)&&matches!(ch,1|2|3|4|5)||matches!(rate,22050|24000|32000|44100|48000)&&ch==6){return None}Some(Self{rate,ch,base:TimeBase::new(1,rate).ok()?,alt_lfe:false,br:if ch>2{1536000}else{768000}})}
 fn alt(rate:u32,ch:u16)->Option<Self>{if !matches!(rate,22050|24000|32000|44100|48000)||!matches!(ch,3|4|5){return None}Some(Self{rate,ch,base:TimeBase::new(1,rate).ok()?,alt_lfe:true,br:1536000})}
 // Lower fixed-rate named profiles, admitted only after the unchanged
 // independent fullband/impulse/LFE source gates passed for this geometry.
 fn lower(rate:u32,ch:u16,br:u32)->Option<Self>{
  if !matches!(rate,8000|11025|12000|16000|22050|24000|32000|44100|48000){return None}
  let admitted=match (ch,br){(1,512000|640000)=>true,(2,512000)=>rate<=32000,(2,640000)=>true,
   (3,768000)=>rate<=32000,(3,1024000)=>true,(4,768000)=>rate<=24000,(4,1024000)=>rate<=32000,
   (5,768000)=>rate<=22050,(5,1024000)=>rate<=24000,(6,768000)=>rate==22050,(6,1024000)=>matches!(rate,22050|24000),_=>false};
  if !admitted{return None}Some(Self{rate,ch,base:TimeBase::new(1,rate).ok()?,alt_lfe:false,br})
 }
 fn is_lower(self)->bool{self.br!=if self.ch>2{1536000}else{768000}}
 fn has_lfe(self)->bool{self.alt_lfe||self.ch==6}
 fn primary(self)->u16{self.ch-u16::from(self.has_lfe())}
 fn probe(cfg:&OpenConfig)->Option<Self>{
  let s=cfg.stream();
  if s.kind()!=MediaKind::Audio||s.codec_name()!="dts"||cfg.direction()!=Direction::Encode||cfg.threads()!=1||cfg.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
  let params=s.params()?;let MediaParams::Audio(a)=&params.media else{return None};let rate=a.sample_rate_hz?;let ch=a.channels?;let p=[512000,640000,768000,1024000].into_iter().filter_map(|br|Self::lower(rate,ch,br)).find(|p|p.coding()==params.coding).or_else(||Self::alt(rate,ch).filter(|p|p.coding()==params.coding)).or_else(||Self::new(rate,ch))?;
  if a.sample_id!=Some(SampleId::S32Le)||a.packing!=Some(SamplePacking::Interleaved)||params.coding!=p.coding()||s.time_base()!=Some(p.base){return None}
  Some(p)
 }
 fn packet_bytes(self)->usize{((u64::from(self.br)*64/u64::from(self.rate))as usize)&!1}
 fn sfreq(self)->u8{match self.rate{8000=>1,11025=>6,12000=>11,16000=>2,22050=>7,24000=>12,32000=>3,44100=>8,48000=>13,_=>unreachable!()}}
 fn coding(self)->fm_core::params::CodingHints{use fm_core::params::ProfileId;if self.is_lower(){let layout=match self.ch{1=>"mono",2=>"stereo",3=>"3.0",4=>"quad-side",5=>"5.0-side",6=>"5.1-side",_=>unreachable!()};return fm_core::params::CodingHints{profile:Some(ProfileId::Named(format!("{}-{}kbps",layout,self.br/1000))),..Default::default()}}if self.alt_lfe{return fm_core::params::CodingHints{profile:Some(ProfileId::Named(match self.ch{3=>"2.1-1536kbps",4=>"3.1-1536kbps",5=>"4.1-side-1536kbps",_=>unreachable!()}.into())),..Default::default()}}match self.ch{3=>fm_core::params::CodingHints{profile:Some(ProfileId::Named("3.0-1536kbps".into())),..Default::default()},6=>fm_core::params::CodingHints{profile:Some(ProfileId::Named("5.1-side-1536kbps".into())),..Default::default()},4=>fm_core::params::CodingHints{profile:Some(ProfileId::Named("quad-side-1536kbps".into())),..Default::default()},5=>fm_core::params::CodingHints{profile:Some(ProfileId::Named("5.0-side-1536kbps".into())),..Default::default()},_=>Default::default()}}
 fn layout(self)->ChannelLayout{use fm_core::frame::Speaker::*;if self.alt_lfe{return ChannelLayout::ordered(match self.ch{3=>&[FrontLeft,FrontRight,LowFrequency],4=>&[FrontLeft,FrontRight,FrontCenter,LowFrequency],5=>&[FrontLeft,FrontRight,LowFrequency,SideLeft,SideRight],_=>unreachable!()}).unwrap()}match self.ch{1=>ChannelLayout::Mono,2=>ChannelLayout::Stereo,3=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter]).unwrap(),6=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,LowFrequency,SideLeft,SideRight]).unwrap(),4=>ChannelLayout::ordered(&[FrontLeft,FrontRight,SideLeft,SideRight]).unwrap(),5=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,SideLeft,SideRight]).unwrap(),_=>unreachable!()}}
 fn amode(self)->u8{match self.primary(){1=>0,2=>2,3=>5,4=>8,5=>9,_=>unreachable!()}}
 fn rate_index(self)->u8{match self.br{512000=>12,640000=>14,768000=>15,1024000=>17,1536000=>24,_=>unreachable!()}}
 fn bitrate(self)->u32{self.br}
 // Codec plane order for AMODE9 is C,L,R,SL,SR; API order is FL,FR,FC,SL,SR.
 fn lane(self,i:usize)->usize{if self.alt_lfe{return match self.ch{3=>i,4=>[1,2,0,3][i],5=>[0,1,4,2,3][i],_=>unreachable!()}}match self.ch{3=>[1,2,0][i],5=>[1,2,0,3,4][i],6=>[1,2,0,5,3,4][i],_=>i}}

 fn backend(self)->Result<dts::CoreEncoder>{
  let c=dts::EncoderConfig::new(self.rate,usize::from(self.primary())).map_err(|_|no("DTS encoder config"))?
   .with_lfe(self.has_lfe()).with_filter(dts::FilterBankSelection::NonPerfectReconstruction).with_adpcm(false).with_bit_rate(self.bitrate()).map_err(|_|no("DTS bitrate"))?;
  let e=dts::CoreEncoder::new(c).map_err(|_|no("DTS Core encoder setup"))?;
  if e.frame_bytes()!=self.packet_bytes(){return Err(state("DTS configured packet extent"))}
  Ok(e)
 }
}
struct Session{
 p:Profile,budget:MemoryBudget,e:dts::CoreEncoder,out:VecDeque<Packet>,
 origin:Option<(StreamId,Epoch,i64)>,sent:usize,produced:usize,drain:bool,flushed:bool
}
impl Session {
 fn new(p:Profile,budget:MemoryBudget)->Result<Self>{Ok(Self{p,budget,e:p.backend()?,out:VecDeque::new(),origin:None,sent:0,produced:0,drain:false,flushed:false})}
 fn check_budget(&self,n:usize)->Result<()> {
  if n>LOOK_FRAMES||n*self.p.packet_bytes()>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("DTS encode packet quota"))}Ok(())
 }
 fn make_packets(&self,v:Vec<Vec<u8>>,expect:usize,origin:(StreamId,Epoch,i64))->Result<VecDeque<Packet>> {
  if v.len()!=expect||expect>LOOK_FRAMES{return Err(state("DTS backend output count"))}
  let mut out=VecDeque::with_capacity(expect);
  for (i,b) in v.into_iter().enumerate(){
   if b.len()!=self.p.packet_bytes(){return Err(bad("DTS encode packet extent"))}
   let h=dts::parse_frame_header(&b).map_err(|_|bad("DTS encoded frame header"))?;
   if h.sync_word_encoding!=dts::SyncWordEncoding::RawBigEndian||h.frame_type!=dts::FrameType::Normal||h.sample_count_per_block!=32||h.blocks_per_frame!=15||h.frame_size_bytes!=self.p.packet_bytes() as u16||h.amode!=self.p.amode()||h.sfreq_index!=self.p.sfreq()||h.rate_index!=self.p.rate_index()||h.crc_present||h.downmix||h.dynamic_range||h.time_stamp||h.aux_data||h.hdcd||h.ext_descr!=0||h.ext_coding||h.aspf||h.lfe!=if self.p.has_lfe(){dts::LfeMode::Mode2}else{dts::LfeMode::None}||!h.predictor_history||h.multirate_inter||h.version!=7||h.copy_history!=0||h.source_pcm_resolution_index!=0||h.front_sum||h.surround_sum||h.dialog_normalization!=0{return Err(state("DTS emitted unexpected Core profile"))}
   let pts=origin.2.checked_add(((self.produced+i)*SAMPLES)as i64).ok_or_else(||bad("DTS packet PTS overflow"))?;
   let t=Timestamp::new(pts,self.p.base);
   out.push_back(Packet::new(origin.0,origin.1,SharedBytes::copy_from_slice(&self.budget,&b)?,
    PacketHeader{pts:Some(t),dts:Some(t),duration:Some(Timestamp::new(SAMPLES as i64,self.p.base)),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
  }Ok(out)
 }
}
impl CodecBackend<Frame,Packet> for Session{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.drain{return Err(state("DTS encoder draining"))}if !self.out.is_empty(){return Ok(SubmitStatus::NeedOutput)}
  if self.sent>=MAX_FRAMES{return Err(cap("DTS encode frame cap"))}
  let Frame::Audio(a)=f else{return Err(no("DTS host audio required"))};let d=a.desc();
  if d.rate!=self.p.rate||d.samples_per_channel!=SAMPLES||a.format()!=SampleId::S32Le||d.packing!=PcmLayout::Interleaved||d.channels.positions()!=self.p.layout().positions()||a.bytes().len()!=SAMPLES*4*usize::from(self.p.ch)||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("DTS PCM geometry/annotations"))}
  let pts=f.pts().ok_or_else(||bad("DTS PTS required"))?;
  let origin=self.origin.unwrap_or((f.stream(),f.epoch(),pts.ticks()));
  if pts.base()!=self.p.base||f.duration()!=Some(Timestamp::new(SAMPLES as i64,self.p.base))||(origin.0,origin.1)!=(f.stream(),f.epoch())||origin.2.checked_add((self.sent*SAMPLES)as i64)!=Some(pts.ticks())||pts.ticks().checked_add(SAMPLES as i64).is_none(){return Err(bad("DTS sample clock or identity continuity requires reset"))}
  let expect=usize::from(self.sent-self.produced>=LOOK_FRAMES);
  self.check_budget(expect)?;
  let mut raw=[[0.0f64;SAMPLES];6];
  for(i,b)in a.bytes().chunks_exact(4).enumerate(){raw[i%usize::from(self.p.ch)][i/usize::from(self.p.ch)]=f64::from(i32::from_le_bytes(b.try_into().unwrap()))/2147483648.0;}
  let mut planes:Vec<&[f64]>=vec![&[];usize::from(self.p.ch)];for i in 0..planes.len(){planes[self.p.lane(i)]=&raw[i];}
  // Trial history isolates clock/state if allocator or codec fails.
  let mut trial=self.e.clone();let packets=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||trial.push(&planes))).map_err(|_|bad("DTS encoder backend failure"))?.map_err(|_|bad("DTS encoder rejected PCM"))?;
  let out=self.make_packets(packets,expect,origin)?;
  self.e=trial;self.out=out;self.origin=Some(origin);self.sent+=1;self.produced+=expect;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{
  if let Some(p)=self.out.pop_front(){return Ok(PullOutcome::Item(p))}
  if !self.drain{return Ok(PullOutcome::NeedInput)}
  if self.flushed||self.sent==0{return Ok(PullOutcome::Eof)}
  let expect=self.sent-self.produced;self.check_budget(expect)?;
  let origin=self.origin.ok_or_else(||state("DTS origin missing"))?;
  let mut trial=self.e.clone();let packets=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||trial.flush())).map_err(|_|bad("DTS encoder drain failure"))?;
  self.out=self.make_packets(packets,expect,origin)?;self.e=trial;self.produced+=expect;self.flushed=true;
  Ok(match self.out.pop_front(){Some(p)=>PullOutcome::Item(p),None=>PullOutcome::Eof})
 }
 fn finish(&mut self)->Result<()>{if self.drain{return Err(state("DTS encoder already sealed"))}self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.p,self.budget.clone())?;Ok(())}
}
struct Native(MemoryBudget);
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Profile::probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(Session::new(Profile::probe(c).ok_or_else(||no("DTS encode profile"))?,self.0.clone())?))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"dts".into(),vec![],MediaKind::Audio,Operation::Encode,Provider::NativeRust,"0.0.2".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn frame(p:Profile,b:&MemoryBudget,t:i64,bytes:&[u8])->Result<Frame>{
 Ok(Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(t,p.base)),AudioDesc{rate:p.rate,channels:p.layout(),samples_per_channel:SAMPLES,packing:PcmLayout::Interleaved},SampleId::S32Le,SharedBytes::copy_from_slice(b,bytes)?,FrameAnnotations::new(Some(Timestamp::new(SAMPLES as i64,p.base)),Default::default())?)?))
}
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !matches!(rate,24000|32000|48000)||matches!(channels,3|6)||rate==24000&&matches!(channels,4|5)||rate==48000&&channels==5{return Err(no("DTS previous encode profile"))}
 fixture_profile(rate,channels,pts,input)
}
pub fn fixture_new(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !matches!(rate,24000|32000|48000)||!matches!(channels,3|6)||channels==6&&rate!=32000{return Err(no("DTS new encode profile"))}
 fixture_profile(rate,channels,pts,input)
}
pub fn fixture_extension(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !(rate==24000&&matches!(channels,4|5)){return Err(no("DTS extension encode profile"))}
 fixture_profile(rate,channels,pts,input)
}
pub fn fixture_lfe79(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !(rate==24000&&channels==6){return Err(no("DTS LFE extension encode profile"))}
 fixture_profile(rate,channels,pts,input)
}
pub fn fixture_rd80(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !(rate==48000&&matches!(channels,5|6)){return Err(no("DTS RD encode profile"))}
 fixture_profile(rate,channels,pts,input)
}
pub fn fixture_alt81(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{if !matches!(rate,24000|32000|48000){return Err(no("DTS previous alternate LFE clock"))}fixture_impl(Profile::alt(rate,channels).ok_or_else(||no("DTS alternate LFE encode profile"))?,pts,input)}
pub fn fixture_alt86(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{if !matches!(rate,22050|44100){return Err(no("DTS alternate indexed LFE clock"))}fixture_impl(Profile::alt(rate,channels).ok_or_else(||no("DTS alternate indexed LFE profile"))?,pts,input)}
pub fn fixture_clock85(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !matches!(rate,8000|11025|12000|16000|22050|44100){return Err(no("DTS indexed-clock encode profile"))}
 fixture_profile(rate,channels,pts,input)
}
pub fn fixture_bitrate87(rate:u32,channels:u16,br:u32,pts:i64,input:&[u8])->Result<Vec<u8>>{fixture_impl(Profile::lower(rate,channels,br).ok_or_else(||no("DTS lower-bitrate encode profile"))?,pts,input)}
fn fixture_profile(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{fixture_impl(Profile::new(rate,channels).ok_or_else(||no("DTS encode profile"))?,pts,input)}
fn fixture_impl(p:Profile,pts:i64,input:&[u8])->Result<Vec<u8>>{let rate=p.rate;let channels=p.ch;
 let block=4*SAMPLES*usize::from(channels);
 if input.is_empty()||input.len()%block!=0||input.len()/block>MAX_FRAMES{return Err(bad("DTS requires whole PCM frames"))}
 let budget=MemoryBudget::new(64*1024);
 let s=StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"dts",StreamOptions{time_base:Some(p.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(channels),sample_id:Some(SampleId::S32Le),packing:Some(SamplePacking::Interleaved)}),coding:p.coding()}),..Default::default()})?;
 let cfg=OpenConfig::new(s,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("wrong DTS encode provider"))}
 let Instance::Encode(mut enc)=chosen.open()?.instance else{return Err(state("DTS encode provider absent"))};
 let mut raw=Vec::new();let mut emitted=0usize;
 let mut append=|pkt:Packet|->Result<()>{
  let t=Timestamp::new(pts.checked_add((emitted*SAMPLES)as i64).ok_or_else(||bad("DTS fixture clock"))?,p.base);
  if pkt.pts()!=Some(t)||pkt.dts()!=Some(t)||pkt.duration()!=Some(Timestamp::new(SAMPLES as i64,p.base))||pkt.stream()!=StreamId(0)||pkt.epoch()!=Epoch(0)||pkt.payload().len()!=p.packet_bytes(){return Err(state("DTS packet clock/identity/extent"))}
  raw.extend_from_slice(pkt.payload().as_slice());emitted+=1;Ok(())
 };
 for (i,x) in input.chunks_exact(block).enumerate(){
  let t=pts.checked_add((i*SAMPLES)as i64).ok_or_else(||bad("DTS fixture clock"))?;
  match enc.push(frame(p,&budget,t,x)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("DTS fixture pressure")),Err(e)=>return Err(e.error)}
  loop{match enc.pull()?{PullOutcome::Item(pkt)=>append(pkt)?,PullOutcome::NeedInput=>break,PullOutcome::Eof=>return Err(state("DTS premature EOF"))}}
 }
 enc.finish()?;
 loop{match enc.pull()?{PullOutcome::Item(pkt)=>append(pkt)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("DTS flush missing packets"))}}
 if emitted!=input.len()/block{return Err(state("DTS emitted sample count"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn surround_named_profile_and_wrong_speaker_rejection(){
  use fm_core::frame::Speaker::*;
  let p=Profile::new(32000,5).unwrap();let b=MemoryBudget::new(1<<20);let mut s=Session::new(p,b.clone()).unwrap();
  assert_eq!(p.layout().positions(),&[FrontLeft,FrontRight,FrontCenter,SideLeft,SideRight]);assert_eq!(p.packet_bytes(),3072);
  assert!(Profile::new(48000,5).is_some());
  let cfg=|coding|OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"dts",StreamOptions{time_base:Some(p.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(p.rate),channels:Some(5),sample_id:Some(SampleId::S32Le),packing:Some(SamplePacking::Interleaved)}),coding}),..Default::default()}).unwrap(),Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
  assert!(Profile::probe(&cfg(Default::default())).is_none());assert!(Profile::probe(&cfg(p.coding())).is_some());
  let x=vec![0;5*4*SAMPLES];let wrong=ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,BackLeft,BackRight]).unwrap();
  let f=Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(0,p.base)),AudioDesc{rate:32000,channels:wrong,samples_per_channel:SAMPLES,packing:PcmLayout::Interleaved},SampleId::S32Le,SharedBytes::copy_from_slice(&b,&x).unwrap(),FrameAnnotations::new(Some(Timestamp::new(SAMPLES as i64,p.base)),Default::default()).unwrap()).unwrap());
  assert!(s.submit(&f).is_err());assert_eq!(s.sent,0);
  assert!(matches!(s.submit(&frame(p,&b,0,&x).unwrap()).unwrap(),SubmitStatus::Accepted));
 }
 #[test]fn alternate_lfe_profiles_require_exact_speaker_identity(){
  use fm_core::frame::Speaker::*;
  for ch in [3,4,5]{for rate in [24000,32000,48000]{
   let p=Profile::alt(rate,ch).unwrap();let old=Profile::new(rate,ch).unwrap();assert_ne!(p.coding(),old.coding());assert_ne!(p.layout().positions(),old.layout().positions());assert!(p.has_lfe());assert_eq!(p.primary(),ch-1);assert_eq!(p.amode(),match ch{3=>2,4=>5,5=>8,_=>unreachable!()});
   let cfg=|coding|OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"dts",StreamOptions{time_base:Some(p.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(SampleId::S32Le),packing:Some(SamplePacking::Interleaved)}),coding}),..Default::default()}).unwrap(),Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
   assert!(Profile::probe(&cfg(p.coding())).unwrap().alt_lfe);assert!(!Profile::probe(&cfg(old.coding())).unwrap().alt_lfe);assert!(Profile::probe(&cfg(Default::default())).is_none());
   let b=MemoryBudget::new(1<<20);let mut s=Session::new(p,b.clone()).unwrap();let raw=vec![0;ch as usize*4*SAMPLES];assert!(s.submit(&frame(old,&b,0,&raw).unwrap()).is_err());assert_eq!(s.sent,0);assert!(matches!(s.submit(&frame(p,&b,0,&raw).unwrap()).unwrap(),SubmitStatus::Accepted));
   assert_eq!(p.layout().positions().iter().position(|x|*x==LowFrequency),Some(match ch{3|5=>2,4=>3,_=>unreachable!()}));
  }}
 }
 #[test]fn quad32_contract(){
  use fm_core::frame::Speaker::*;
  let p=Profile::new(32000,4).unwrap();assert_eq!(p.layout().positions(),&[FrontLeft,FrontRight,SideLeft,SideRight]);assert_eq!(p.packet_bytes(),3072);
  assert!(Profile::new(24000,4).is_some());
 }
 #[test]fn lfe_history_chunking_compaction_and_reset(){
  // Thirty frames exceed the backend compact threshold. Independent,
  // deterministic technical transients and a band-limited LFE lane.
  for rate in [24000,32000]{
   let p=Profile::new(rate,6).unwrap();let n=30*SAMPLES;let mut x=vec![vec![0.0;n];6];
   for i in 0..n{for c in 0..5{if i%911==c*131{x[c][i]=0.1;}}x[5][i]=0.03*(2.0*std::f64::consts::PI*53.0*i as f64/rate as f64).sin();}
   let mut whole=p.backend().unwrap();let planes:Vec<&[f64]>=x.iter().map(|a|a.as_slice()).collect();let mut expected=whole.push(&planes).unwrap();expected.extend(whole.flush());assert_eq!(expected.len(),30);
   let mut chunked=p.backend().unwrap();let mut actual=vec![];for k in 0..30{let q:Vec<&[f64]>=x.iter().map(|a|&a[k*SAMPLES..(k+1)*SAMPLES]).collect();actual.extend(chunked.push(&q).unwrap());}actual.extend(chunked.flush());assert_eq!(expected,actual);
   let budget=MemoryBudget::new(1<<20);let mut session=Session::new(p,budget).unwrap();assert!(!session.e.push(&planes).unwrap().is_empty());session.discard(Epoch(1)).unwrap();let mut reset=session.e;let mut same=reset.push(&planes).unwrap();same.extend(reset.flush());assert_eq!(expected,same);
  }
  assert!(Profile::new(48000,6).is_some());
 }
 #[test]fn pressure_lookahead_clock_reset(){
  let p=Profile::new(48000,1).unwrap();let b=MemoryBudget::new(1<<20);let mut s=Session::new(p,b.clone()).unwrap();
  let x=vec![0;4*SAMPLES];let f=|i:i64|frame(p,&b,i*512,&x).unwrap();
  for i in 0..3{assert!(matches!(s.submit(&f(i)).unwrap(),SubmitStatus::Accepted));assert!(matches!(s.receive().unwrap(),PullOutcome::NeedInput));}
  assert!(s.submit(&f(4)).is_err());
  assert!(matches!(s.submit(&f(3)).unwrap(),SubmitStatus::Accepted));
  assert!(matches!(s.submit(&f(4)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(first)=s.receive().unwrap()else{panic!("missing packet")};assert_eq!(first.pts().unwrap().ticks(),0);
  s.finish().unwrap();for i in 1..4{let PullOutcome::Item(pkt)=s.receive().unwrap()else{panic!("missing tail")};assert_eq!(pkt.pts().unwrap().ticks(),i*512);}
  assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));s.discard(Epoch(1)).unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::NeedInput));
 }
 #[test]fn quota_failure_does_not_consume_input_or_flush(){
  let p=Profile::new(48000,1).unwrap();let b=MemoryBudget::new(3*PACKET_BYTES);let input=MemoryBudget::new(1<<20);let mut s=Session::new(p,b.clone()).unwrap();
  let x=vec![0;4*SAMPLES];let f=|i:i64|frame(p,&input,i*512,&x).unwrap();
  for i in 0..3{assert!(matches!(s.submit(&f(i)).unwrap(),SubmitStatus::Accepted));}
  let hold=SharedBytes::copy_from_slice(&b,&vec![0;2*PACKET_BYTES+1]).unwrap();
  assert!(s.submit(&f(3)).is_err());drop(hold);
  assert!(matches!(s.submit(&f(3)).unwrap(),SubmitStatus::Accepted));
  let PullOutcome::Item(first)=s.receive().unwrap()else{panic!("missing packet")};
  s.finish().unwrap();assert!(s.receive().is_err());drop(first);
  for i in 1..4{let PullOutcome::Item(pkt)=s.receive().unwrap()else{panic!("missing tail")};assert_eq!(pkt.pts().unwrap().ticks(),i*512);}
  assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
 }

}
