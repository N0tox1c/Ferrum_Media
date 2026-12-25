//! Bounded DTS Core decoder: raw BE 24/32/48 kHz, mono/stereo, 768 kbit/s;
//! 24/32/48 kHz 3.0 and 5.1(side), 24/32/48 kHz quad(side), 5.0(side) explicitly named, 1536 kbit/s;
//! one normal 512-sample frame per packet. No CRC/extension; LFE only mode 2 in named profiles.
//! Alternate named 2.1 / 3.1 / 4.1-side at 24/32/48 kHz, mode-2 LFE, 1536 kbit/s.
//! Additional six indexed clocks for non-LFE modes; 22.05/44.1 kHz 5.1.
//! Alternate named 2.1 / 3.1 / 4.1-side also at 22.05/44.1 kHz.
//! Decode-only 5.1 at 16 kHz; lower 8/11.025/12 kHz fail foreign LFE relative quality.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus,PushOutcome,Decoder};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::stream::StreamOptions;
use oxideav_dts as dts;
pub const PACKET_BYTES:usize=1024;
fn packet_bytes(rate:u32,ch:u16)->usize { ((if ch>2{2}else{1})*48_000*PACKET_BYTES/rate as usize)&!1 }
// Fixed nominal RATE can legitimately round encoded frame extent differently.
// Admit exactly the native floor-to-even and independently verified FFmpeg
// ceiling-to-four-byte sizes for these indexed clocks, never arbitrary FSIZE.
fn reference_packet_bytes(rate:u32,ch:u16)->usize{let bits=if ch>2{1536000u64}else{768000u64};let d=u64::from(rate)*4;(((bits*64+d-1)/d)*4)as usize}
fn permitted_extent(rate:u32,ch:u16,n:usize)->bool{n==packet_bytes(rate,ch)||matches!(rate,8000|11025|12000|16000|22050|44100)&&n==reference_packet_bytes(rate,ch)}
pub const MAX_CODED:usize=1024*1024;
const SAMPLES:usize=512;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
#[derive(Clone,Copy)]
struct Profile{rate:u32,ch:u16,base:TimeBase,alt_lfe:bool,br:u32}
impl Profile{
 fn new(rate:u32,ch:u16)->Option<Self>{if !(matches!(rate,8000|11025|12000|16000|22050|24000|32000|44100|48000)&&matches!(ch,1|2|3|4|5)||matches!(rate,16000|22050|24000|32000|44100|48000)&&ch==6){return None}Some(Self{rate,ch,base:TimeBase::new(1,rate).ok()?,alt_lfe:false,br:if ch>2{1536000}else{768000}})}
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
 fn probe(cfg:&OpenConfig)->Option<Self>{let s=cfg.stream();if s.kind()!=MediaKind::Audio||s.codec_name()!="dts"||cfg.direction()!=Direction::Decode||cfg.threads()!=1||cfg.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}let params=s.params()?;let MediaParams::Audio(a)=&params.media else{return None};let rate=a.sample_rate_hz?;let ch=a.channels?;let p=[512000,640000,768000,1024000].into_iter().filter_map(|br|Self::lower(rate,ch,br)).find(|p|p.coding()==params.coding).or_else(||Self::alt(rate,ch).filter(|p|p.coding()==params.coding)).or_else(||Self::new(rate,ch))?;if a.sample_id!=Some(SampleId::S32Le)||a.packing!=Some(SamplePacking::Interleaved)||params.coding!=p.coding()||s.time_base()!=Some(p.base){return None}Some(p)}
 fn packet_bytes(self)->usize{((u64::from(self.br)*64/u64::from(self.rate))as usize)&!1}
 fn permits_extent(self,n:usize)->bool{if self.is_lower(){let d=u64::from(self.rate)*4;let reference=(((u64::from(self.br)*64+d-1)/d)*4)as usize;return n==self.packet_bytes()||n==reference}permitted_extent(self.rate,self.ch,n)&&(!self.alt_lfe||n==self.packet_bytes())}
 fn sfreq(self)->u8{match self.rate{8000=>1,11025=>6,12000=>11,16000=>2,22050=>7,24000=>12,32000=>3,44100=>8,48000=>13,_=>unreachable!()}}
 fn coding(self)->fm_core::params::CodingHints{use fm_core::params::ProfileId;if self.is_lower(){let layout=match self.ch{1=>"mono",2=>"stereo",3=>"3.0",4=>"quad-side",5=>"5.0-side",6=>"5.1-side",_=>unreachable!()};return fm_core::params::CodingHints{profile:Some(ProfileId::Named(format!("{}-{}kbps",layout,self.br/1000))),..Default::default()}}if self.alt_lfe{return fm_core::params::CodingHints{profile:Some(ProfileId::Named(match self.ch{3=>"2.1-1536kbps",4=>"3.1-1536kbps",5=>"4.1-side-1536kbps",_=>unreachable!()}.into())),..Default::default()}}match self.ch{3=>fm_core::params::CodingHints{profile:Some(ProfileId::Named("3.0-1536kbps".into())),..Default::default()},4=>fm_core::params::CodingHints{profile:Some(ProfileId::Named("quad-side-1536kbps".into())),..Default::default()},6=>fm_core::params::CodingHints{profile:Some(ProfileId::Named("5.1-side-1536kbps".into())),..Default::default()},5=>fm_core::params::CodingHints{profile:Some(ProfileId::Named("5.0-side-1536kbps".into())),..Default::default()},_=>Default::default()}}
 fn layout(self)->ChannelLayout{use fm_core::frame::Speaker::*;if self.alt_lfe{return ChannelLayout::ordered(match self.ch{3=>&[FrontLeft,FrontRight,LowFrequency],4=>&[FrontLeft,FrontRight,FrontCenter,LowFrequency],5=>&[FrontLeft,FrontRight,LowFrequency,SideLeft,SideRight],_=>unreachable!()}).unwrap()}match self.ch{1=>ChannelLayout::Mono,2=>ChannelLayout::Stereo,3=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter]).unwrap(),4=>ChannelLayout::ordered(&[FrontLeft,FrontRight,SideLeft,SideRight]).unwrap(),6=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,LowFrequency,SideLeft,SideRight]).unwrap(),5=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,SideLeft,SideRight]).unwrap(),_=>unreachable!()}}
 fn amode(self)->u8{match self.primary(){1=>0,2=>2,3=>5,4=>8,5=>9,_=>unreachable!()}}
 fn rate_index(self)->u8{match self.br{512000=>12,640000=>14,768000=>15,1024000=>17,1536000=>24,_=>unreachable!()}}
 // Codec plane order for AMODE9 is C,L,R,SL,SR,[LFE]; API order FL,FR,FC,[LFE],SL,SR.
 fn lane(self,i:usize)->usize{if self.alt_lfe{return match self.ch{3=>i,4=>[1,2,0,3][i],5=>[0,1,4,2,3][i],_=>unreachable!()}}match self.ch{3=>[1,2,0][i],5=>[1,2,0,3,4][i],6=>[1,2,0,5,3,4][i],_=>i}}

}
struct DecodeSlot{profile:Profile,budget:MemoryBudget,decoder:dts::CoreStreamDecoder,pending:Option<Frame>,end:bool,next:Option<i64>}
impl DecodeSlot{
 fn decode(&mut self,p:&Packet)->Result<Frame>{
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.dts().is_some_and(|x|Some(x)!=p.pts()){return Err(no("DTS packet flags or annotations"))}
  let pts=p.pts().ok_or_else(||bad("DTS PTS required"))?;let dur=p.duration().ok_or_else(||bad("DTS duration required"))?;
  if pts.base()!=self.profile.base||dur.base()!=self.profile.base||dur.ticks()!=SAMPLES as i64||self.next.is_some_and(|x|x!=pts.ticks()){return Err(bad("DTS packet sample clock discontinuity"))}
  let next=pts.ticks().checked_add(dur.ticks()).ok_or_else(||MediaError::new(ErrorKind::Overflow,"DTS clock overflow"))?;
  let x=p.payload().as_slice();if !self.profile.permits_extent(x.len()){return Err(bad("DTS frame extent"))}
  let h=dts::parse_frame_header(x).map_err(|_|bad("DTS frame header"))?;
  if h.sync_word_encoding!=dts::SyncWordEncoding::RawBigEndian||h.frame_type!=dts::FrameType::Normal||h.sample_count_per_block!=32||h.blocks_per_frame!=15||usize::from(h.frame_size_bytes)!=x.len()||h.amode!=self.profile.amode()||h.sfreq_index!=self.profile.sfreq()||h.rate_index!=self.profile.rate_index()||h.crc_present||h.downmix||h.dynamic_range||h.time_stamp||h.aux_data||h.hdcd||h.ext_descr!=0||h.ext_coding||h.aspf||h.lfe!=if self.profile.has_lfe(){dts::LfeMode::Mode2}else{dts::LfeMode::None}||!h.predictor_history||h.multirate_inter||h.version!=7||h.copy_history!=0||h.source_pcm_resolution_index!=0||h.front_sum||h.surround_sum||h.dialog_normalization!=0{return Err(no("DTS unsupported Core header profile"))}
  let extent=SAMPLES*self.profile.ch as usize*4;if extent>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("DTS PCM quota"))}
  // Decode into an isolated copy; no history/clock changes if payload fails.
  let mut trial=self.decoder.clone();let mut pcm=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||trial.decode_frame(x,&h))).map_err(|_|bad("DTS backend bounded failure"))?.map_err(|_|bad("DTS invalid coded frame"))?;
  if self.profile.has_lfe(){pcm.push(trial.take_last_lfe_pcm());}if pcm.len()!=self.profile.ch as usize||pcm.iter().any(|v|v.len()!=SAMPLES){return Err(bad("DTS PCM extent"))}
  let mut raw=Vec::with_capacity(extent);for i in 0..SAMPLES{for ch in 0..pcm.len(){raw.extend_from_slice(&pcm[self.profile.lane(ch)][i].to_le_bytes())}}
  let desc=AudioDesc{rate:self.profile.rate,channels:self.profile.layout(),samples_per_channel:SAMPLES,packing:PcmLayout::Interleaved};
  let frame=Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),desc,SampleId::S32Le,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(Some(dur),Default::default())?)?);self.decoder=trial;self.next=Some(next);Ok(frame)
 }
}
impl CodecBackend<Packet,Frame> for DecodeSlot{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{if self.end{return Err(state("DTS draining"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}self.pending=Some(self.decode(p)?);Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.pending=None;self.end=false;self.next=None;self.decoder=dts::CoreStreamDecoder::new(usize::from(self.profile.primary()));Ok(())}
}
#[derive(Clone)]struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Profile::probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let p=Profile::probe(c).ok_or_else(||no("DTS decode profile"))?;Ok(Box::new(DecodeSlot{profile:p,budget:self.0.clone(),decoder:dts::CoreStreamDecoder::new(usize::from(p.primary())),pending:None,end:false,next:None}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new("rust.oxideav-dts.dts.decode".into(),"dts".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,"0.0.2".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())}
/// Fixture splits a raw stream into exactly-sized coded packets and exercises the registry SPI.
pub fn fixture(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !matches!(rate,24000|32000|48000){return Err(no("DTS previous clock profile"))}
 fixture_impl(Profile::new(rate,channels).ok_or_else(||no("DTS profile"))?,pts,input)
}
pub fn fixture_alt81(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{if !matches!(rate,24000|32000|48000){return Err(no("DTS previous alternate LFE clock"))}fixture_impl(Profile::alt(rate,channels).ok_or_else(||no("DTS alternate LFE decode profile"))?,pts,input)}
pub fn fixture_alt86(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{if !matches!(rate,22050|44100){return Err(no("DTS alternate indexed LFE clock"))}fixture_impl(Profile::alt(rate,channels).ok_or_else(||no("DTS alternate indexed LFE profile"))?,pts,input)}
pub fn fixture_clock85(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{if !matches!(rate,8000|11025|12000|16000|22050|44100)||(channels==6&&matches!(rate,8000|11025|12000|16000)){return Err(no("DTS indexed-clock decode profile"))}fixture_impl(Profile::new(rate,channels).ok_or_else(||no("DTS indexed-clock decode profile"))?,pts,input)}
pub fn fixture_low_lfe86(rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{if channels!=6||rate!=16000{return Err(no("DTS lower-clock LFE decode-only profile"))}fixture_impl(Profile::new(rate,channels).ok_or_else(||no("DTS lower-clock LFE decode-only profile"))?,pts,input)}
pub fn fixture_bitrate87(rate:u32,channels:u16,br:u32,pts:i64,input:&[u8])->Result<Vec<u8>>{fixture_impl(Profile::lower(rate,channels,br).ok_or_else(||no("DTS lower-bitrate decode profile"))?,pts,input)}
fn fixture_impl(p:Profile,pts:i64,input:&[u8])->Result<Vec<u8>>{let rate=p.rate;let channels=p.ch;if input.is_empty()||input.len()>MAX_CODED{return Err(bad("DTS fixture extent"))}let budget=MemoryBudget::new(MAX_CODED*4);
 let s=StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"dts",StreamOptions{time_base:Some(p.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(channels),sample_id:Some(SampleId::S32Le),packing:Some(SamplePacking::Interleaved)}),coding:p.coding()}),..Default::default()})?;
 let cfg=OpenConfig::new(s,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)?;let mut b=CatalogBuilder::new();register(&mut b,&budget)?;let cat=b.freeze();let Instance::Decode(mut dec)=cat.select(&cfg)?.open()?.instance else{return Err(state("DTS decoder unavailable"))};let mut raw=Vec::new();let d=Some(Timestamp::new(SAMPLES as i64,p.base));let mut t=pts;
 let mut left=input;while !left.is_empty(){let h=dts::parse_frame_header(left).map_err(|_|bad("DTS fixture header"))?;let n=usize::from(h.frame_size_bytes);if !p.permits_extent(n)||left.len()<n{return Err(bad("DTS fixture extent"))}let (x,rest)=left.split_at(n);left=rest;let ts=Some(Timestamp::new(t,p.base));let pkt=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,x)?,PacketHeader{pts:ts,duration:d,..Default::default()},Default::default())?;match dec.push(pkt){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("DTS fixture backpressure")),Err(e)=>return Err(e.error)}let PullOutcome::Item(f)=dec.pull()? else{return Err(state("DTS frame missing"))};fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;if f.pts()!=ts||f.duration()!=d{return Err(state("DTS output clock"))}let Frame::Audio(a)=f else{return Err(state("DTS audio missing"))};raw.extend_from_slice(a.bytes());t=t.checked_add(SAMPLES as i64).ok_or_else(||bad("DTS fixture clock"))?;}
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("DTS fixture drain"))}Ok(raw)
}
#[cfg(test)]
mod clock85_tests{
 use super::*;
 #[test]fn decode_only_low_lfe_and_alternate_clock_contract(){
  let p=Profile::new(16000,6).unwrap();assert!(p.has_lfe());assert_eq!(p.primary(),5);assert!(Profile::new(12000,6).is_none());
  let make=|direction|OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"dts",StreamOptions{time_base:Some(p.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(p.rate),channels:Some(p.ch),sample_id:Some(SampleId::S32Le),packing:Some(SamplePacking::Interleaved)}),coding:p.coding()}),..Default::default()}).unwrap(),direction,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
  let b=MemoryBudget::new(1<<20);let cat=crate::catalog(&b).unwrap();assert!(cat.select(&make(Direction::Decode)).is_ok());assert!(cat.select(&make(Direction::Encode)).is_err());
  for rate in [22050,44100]{for ch in [3,4,5]{let alt=Profile::alt(rate,ch).unwrap();assert!(alt.has_lfe());assert_eq!(alt.primary(),ch-1);assert_ne!(alt.coding(),Profile::new(rate,ch).unwrap().coding());}}
 }
 #[test]fn lower_bitrate_exact_named_and_width_contract(){
  let p=Profile::lower(48000,2,640000).unwrap();assert_eq!(p.rate_index(),14);assert_eq!(p.packet_bytes(),852);assert!(p.permits_extent(852));assert!(p.permits_extent(856));assert!(!p.permits_extent(854));assert_ne!(p.coding(),Profile::new(48000,2).unwrap().coding());assert!(Profile::lower(48000,2,512000).is_none());assert!(Profile::lower(48000,2,768000).is_none());assert!(Profile::lower(32000,6,1024000).is_none());
  let cfg=|direction|OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"dts",StreamOptions{time_base:Some(p.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(p.rate),channels:Some(p.ch),sample_id:Some(SampleId::S32Le),packing:Some(SamplePacking::Interleaved)}),coding:p.coding()}),..Default::default()}).unwrap(),direction,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
  let b=MemoryBudget::new(1<<20);let cat=crate::catalog(&b).unwrap();assert!(cat.select(&cfg(Direction::Decode)).is_ok());assert!(cat.select(&cfg(Direction::Encode)).is_ok());
  let low=Profile::lower(22050,6,768000).unwrap();assert_eq!(low.rate_index(),15);assert!(low.has_lfe());assert_eq!(low.packet_bytes(),2228);assert!(low.permits_extent(2232));
 }
 #[test]fn indexed_clock_two_exact_word_extents(){
  for (rate,ch,native,reference) in [(11025,1,4458,4460),(11025,5,8916,8920),(22050,2,2228,2232),(22050,6,4458,4460),(44100,1,1114,1116),(44100,5,2228,2232)]{
   assert_eq!(packet_bytes(rate,ch),native);assert_eq!(reference_packet_bytes(rate,ch),reference);assert!(permitted_extent(rate,ch,native));assert!(permitted_extent(rate,ch,reference));assert!(!permitted_extent(rate,ch,reference+2));
  }
  assert!(permitted_extent(48000,2,1024));assert!(!permitted_extent(48000,2,1028));
  for rate in [8000,11025,12000]{assert!(Profile::new(rate,6).is_none());}for rate in [16000,22050,44100]{assert!(Profile::new(rate,6).is_some());}
 }
}
