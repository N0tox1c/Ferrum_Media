//! Bounded ATSC A/52 elementary syncframe profile. Full-rate 32/44.1/48 kHz mono/stereo decode; 32/44.1/48 kHz encode,
//! Named mono+LFE 32/44.1/48 kHz and FL+FR+LFE+BC 32/48 kHz decode.
//! Named 3.0(back)/4.0 32/44.1/48 kHz; named 2.1 32/44.1/48 kHz and 3.1/4.1 32/48 kHz decode;
//! plus named 32/44.1/48 kHz 3.0/quad(side)/5.0(side)/5.1(side) decode (E-AC-3 44.1kHz 5.1 excluded); no downmix, dependent streams, metadata conversion or automatic resync.
//! Decode returns interleaved F32 converted from the backend's S16 precision.
//! AC-3 encodes mono only; E-AC-3 encodes mono/stereo and named 672kbit/s 5.1(side) 32kHz with prefiltered LFE and AHT. The mono/stereo profiles use
//! 384 kbit/s, S16LE, 1536-frame submits,
//! 256 samples of encoder delay with explicitly signalled drain padding.
//! A valid skip annotation propagates unchanged; the decoder emits coded PCM,
//! not automatically trimmed audible samples. Stereo AC-3 encoding is not
//! registered: independent quality measurements missed the fixed SNR floor.
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,DecodeFactory,EncodeFactory,Direction,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
use fm_core::{Epoch,ErrorKind,Frame,MediaError,MemoryBudget,Packet,Result,SharedBytes,StreamId,TimeBase,Timestamp};
use fm_core::packet::{PacketAnnotations,PacketFlags,PacketHeader,SideData};
use fm_core::side_semantics::{SkipReason,SkipSamplesV1,SKIP_SAMPLES_V1};
use oxideav_core as ox;
const BLOCK:usize=1536;
const PRIMING:i64=256;
const TRAILING:i64=1280;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn overflow()->MediaError{MediaError::new(ErrorKind::Overflow,"Dolby sample clock overflow")}
#[derive(Clone,Copy)] struct Config { id:&'static str,rate:u32,ch:u16,base:TimeBase,alt_lfe:bool,back_center:bool,extra_lfe:bool }
impl Config {
 fn new(id:&str,rate:u32,ch:u16)->Option<Self>{if !matches!(rate,32000|44100|48000)||!matches!(ch,1|2|3|4|5|6)||id=="eac3"&&rate==44100&&ch==6{return None}
 Some(Self{id:match id{"ac3"=>"ac3","eac3"=>"eac3",_=>return None},rate,ch,base:TimeBase::new(1,rate).ok()?,alt_lfe:false,back_center:false,extra_lfe:false})}
 fn layout(self)->ChannelLayout{use fm_core::frame::Speaker::*;if self.extra_lfe{return match self.ch{2=>ChannelLayout::ordered(&[FrontCenter,LowFrequency]).unwrap(),4=>ChannelLayout::ordered(&[FrontLeft,FrontRight,LowFrequency,BackCenter]).unwrap(),_=>unreachable!()}}if self.back_center{return match self.ch{3=>ChannelLayout::ordered(&[FrontLeft,FrontRight,BackCenter]).unwrap(),4=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,BackCenter]).unwrap(),_=>unreachable!()}}if self.alt_lfe{return match self.ch{
 3=>ChannelLayout::ordered(&[FrontLeft,FrontRight,LowFrequency]).unwrap(),
 4=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,LowFrequency]).unwrap(),
 5=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackCenter]).unwrap(),
 _=>unreachable!()}}match self.ch{1=>ChannelLayout::Mono,2=>ChannelLayout::Stereo,3=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter]).unwrap(),4=>ChannelLayout::ordered(&[FrontLeft,FrontRight,SideLeft,SideRight]).unwrap(),5=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,SideLeft,SideRight]).unwrap(),6=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,LowFrequency,SideLeft,SideRight]).unwrap(),_=>unreachable!()}}
 fn coding(self)->fm_core::params::CodingHints{use fm_core::params::ProfileId;if self.extra_lfe{return fm_core::params::CodingHints{profile:Some(ProfileId::Named(if self.ch==2{"mono-lfe".into()}else{"2.1-back".into()})),..Default::default()}}if self.back_center{return fm_core::params::CodingHints{profile:Some(ProfileId::Named(if self.ch==3{"3.0-back".into()}else{"4.0".into()})),..Default::default()}}if self.alt_lfe{return fm_core::params::CodingHints{profile:Some(ProfileId::Named(match self.ch{3=>"2.1",4=>"3.1",5=>"4.1",_=>unreachable!()}.into())),..Default::default()}}match self.ch{3=>fm_core::params::CodingHints{profile:Some(ProfileId::Named("3.0".into())),..Default::default()},4=>fm_core::params::CodingHints{profile:Some(ProfileId::Named("quad-side".into())),..Default::default()},5=>fm_core::params::CodingHints{profile:Some(ProfileId::Named("5.0-side".into())),..Default::default()},6=>fm_core::params::CodingHints{profile:Some(ProfileId::Named("5.1-side".into())),..Default::default()},_=>Default::default()}}
 fn geometry(self)->(u8,bool){if self.extra_lfe{return(if self.ch==2{1}else{4},true)}if self.back_center{return(if self.ch==3{4}else{5},false)}if self.alt_lfe{return(match self.ch{3=>2,4=>3,5=>5,_=>unreachable!()},true)}match self.ch{1=>(1,false),2=>(2,false),3=>(3,false),4=>(6,false),5=>(7,false),6=>(7,true),_=>unreachable!()}}
 fn probe(o:&OpenConfig,id:&str,dir:Direction)->Option<Self>{let s=o.stream();
 if o.direction()!=dir||o.threads()!=1||o.options().is_some()||s.kind()!=MediaKind::Audio||s.codec_name()!=id||s.codec_tag().is_some()||
 s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let mut c=Self::new(id,a.sample_rate_hz?,a.channels?)?;
 if dir==Direction::Decode&&matches!(c.ch,2|4)&&(c.ch==2||c.rate!=44100){let trial=Self{extra_lfe:true,..c};if p.coding==trial.coding(){c=trial;}}
 if dir==Direction::Decode&&!c.extra_lfe&&matches!(c.ch,3|4)&&p.coding!=c.coding(){
   let trial=Self{back_center:true,..c};if p.coding==trial.coding(){c=trial;}
 }
 if dir==Direction::Decode&&!c.extra_lfe&&!c.back_center&&matches!(c.ch,3|4|5)&&(c.rate!=44100||c.ch==3)&&p.coding!=c.coding(){c.alt_lfe=true;}
 if dir==Direction::Encode&&!c.can_encode(){return None}
 let wanted=if dir==Direction::Decode{SampleId::F32Le}else{SampleId::S16Le};
 if p.coding!=c.coding()||s.time_base()!=Some(c.base)||a.sample_id!=Some(wanted)||a.packing!=Some(SamplePacking::Interleaved){return None}Some(c)}
 fn can_encode(self)->bool{match self.id{"ac3"=>self.ch==1,"eac3"=>matches!(self.ch,1|2)||self.ch==6&&self.rate==32000,_=>false}}
 fn bitrate(self)->u32{if self.ch==6{672000}else{384000}}
 fn params(self)->ox::CodecParameters{let mut p=ox::CodecParameters::audio(ox::CodecId::new(self.id));p.channels=Some(self.ch);p.sample_rate=Some(self.rate);p.sample_format=Some(ox::SampleFormat::S16);p.bit_rate=Some(384000);p}
 fn decoder(self)->Result<Box<dyn ox::Decoder>>{
  let mut p=self.params();
  // Backend chooses its downmix target from params.channels versus
  // the *full-band* channel count. FC+LFE has two output lanes but
  // one full-band speaker; requesting two triggers an unwanted stereo
  // downmix. Unset the backend request for native-layout passthrough.
  // Packet header geometry and resulting PCM extent remain checked.
  if self.extra_lfe&&self.ch==2{p.channels=None;}
  oxideav_ac3::decoder::make_decoder(&p).map_err(|_|no("Dolby decoder setup"))
 }
 fn backend(self)->Result<Box<dyn ox::Encoder>>{if !self.can_encode(){return Err(no("Dolby surround encoder unavailable"))}if self.id=="ac3"{return oxideav_ac3::encoder::make_encoder(&self.params()).map_err(|_|no("AC-3 encoder setup"))}
 let mut p=self.params();p.bit_rate=Some(self.bitrate().into());oxideav_ac3::eac3::encoder::make_encoder_with_aht(&p).map_err(|_|no("E-AC-3 AHT encoder setup"))}
 fn validate(self,b:&[u8])->Result<()>{
 if !(7..=4096).contains(&b.len())||b[..2]!=[0x0b,0x77]{return Err(bad("Dolby syncframe extent or signature"))}
 let ch=if self.id=="ac3"{let h=crate::ac3_parser::Ac3Header::parse(b)?;
 if h.frame_bytes!=b.len()||h.sample_rate!=self.rate||(h.acmod,h.lfe)!=self.geometry(){return Err(no("unsupported AC-3 syncframe geometry"))}h.channels
 }else{let n=2*(1+((usize::from(b[2]&7)<<8)|usize::from(b[3])));let acmod=(b[4]>>1)&7;
 if b[2]>>3!=0||n!=b.len()||b[4]>>4!=(match self.rate{48000=>3,44100=>7,32000=>11,_=>unreachable!()})||(acmod,b[4]&1!=0)!=self.geometry()||b[5]>>3!=16{return Err(no("E-AC-3 requires independent substream 0, six blocks and matching extent"))}[2,1,2,3,3,4,4,5][usize::from(acmod)]+u16::from(b[4]&1)};
 if ch!=self.ch{return Err(bad("Dolby channel change requires reset"))}
 if !oxideav_ac3::decoder::verify_packet_crc(b).map_err(|_|bad("Dolby CRC header"))?.all_ok(){return Err(bad("Dolby syncframe CRC mismatch"))}Ok(())}
}
struct Dec {c:Config,decoder:Box<dyn ox::Decoder>,budget:MemoryBudget,out:Option<Frame>,end:bool,failed:bool,next:Option<i64>,origin:Option<(StreamId,Epoch)>}
impl Dec{fn new(c:Config,budget:MemoryBudget)->Result<Self>{Ok(Self{c,decoder:c.decoder()?,budget,out:None,end:false,failed:false,next:None,origin:None})}}
impl CodecBackend<Packet,Frame> for Dec{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{if self.end||self.failed{return Err(state("Dolby decoder closed"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
 let c=self.c;let d=Timestamp::new(BLOCK as i64,c.base);let pts=p.pts().map(|t|t.ticks());
 if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty(){return Err(no("Dolby packet flags/annotations unsupported"))}
 if p.pts().is_some_and(|t|t.base()!=c.base)||p.dts().is_some()&&p.dts()!=p.pts()||p.duration().is_some_and(|t|t!=d)||self.next.zip(pts).is_some_and(|(a,b)|a!=b)||self.origin.is_some_and(|a|a!=(p.stream(),p.epoch())){return Err(bad("Dolby decoder timestamp/identity mismatch"))}
 let next=pts.or(self.next).map(|t|t.checked_add(BLOCK as i64).ok_or_else(overflow)).transpose()?;
 let mut tags=PacketAnnotations::default();
 if !p.side_data().is_empty(){
 use fm_core::side_semantics::{inspect_skip_samples_v1,SkipLookup};
 match inspect_skip_samples_v1(p.side_data()){
 SkipLookup::Present{value,..} if p.side_data().len()==1&&value.leading.checked_add(value.trailing).is_some_and(|n|n<=BLOCK as u64)=>tags.push_side(p.side_data()[0].clone())?,
 _=>return Err(no("Dolby requires a single valid skip-samples annotation"))}
 }
 let b=p.payload().as_slice();c.validate(b)?;let n=BLOCK*usize::from(c.ch);
 if n*4>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit("Dolby PCM output budget"))}
 self.failed=true;
 let pcm=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{self.decoder.send_packet(&ox::Packet::new(0,ox::TimeBase::new(1,c.rate as i64),b.to_vec()))?;self.decoder.receive_frame()})).map_err(|_|bad("Dolby decoder failed"))?.map_err(|_|bad("Dolby decoder rejected coded payload"))?;
 let ox::Frame::Audio(a)=pcm else{return Err(bad("Dolby backend returned non-audio"))};
 if a.samples!=BLOCK as u32||a.data.len()!=1||a.data[0].len()!=2*n{return Err(bad("Dolby decoded PCM extent mismatch"))}
 let mut buf=Vec::with_capacity(n*4);
 // The backend leaves AC mode 5+LFE as FL,FR,FC,BC,LFE.
 // API layout is canonical FL,FR,FC,LFE,BC.
 if c.extra_lfe&&c.ch==4{for f in a.data[0].chunks_exact(8){for j in [0,1,3,2]{buf.extend_from_slice(&(f32::from(i16::from_le_bytes([f[2*j],f[2*j+1]]))/32768.).to_le_bytes());}}}
 else if c.alt_lfe&&c.ch==5{for f in a.data[0].chunks_exact(10){for j in [0,1,2,4,3]{
    buf.extend_from_slice(&(f32::from(i16::from_le_bytes([f[2*j],f[2*j+1]]))/32768.).to_le_bytes());
 }}}else{for s in a.data[0].chunks_exact(2){buf.extend_from_slice(&(f32::from(i16::from_le_bytes([s[0],s[1]]))/32768.).to_le_bytes())}}
 let desc=AudioDesc{rate:c.rate,channels:c.layout(),samples_per_channel:BLOCK,packing:PcmLayout::Interleaved};
 self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),p.pts(),desc,SampleId::F32Le,SharedBytes::copy_from_slice(&self.budget,&buf)?,FrameAnnotations::new(Some(d),tags)?)?));
 self.next=next;self.origin=Some((p.stream(),p.epoch()));self.failed=false;Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<Frame>>{if self.failed{return Err(state("Dolby failure requires reset"))}Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{if self.failed{return Err(state("Dolby failure requires reset"))}self.end=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.c,self.budget.clone())?;Ok(())}
}
struct Session{
    c:Config,e:Box<dyn ox::Encoder>,budget:MemoryBudget,out:Option<Packet>,drain:bool,failed:bool,
    next_input:Option<i64>,origin:Option<(StreamId,Epoch,i64)>,coded_blocks:i64,tail_emitted:bool,
}
impl Session{
    fn new(c:Config,budget:MemoryBudget)->Result<Self>{Ok(Self{c,e:c.backend()?,budget,out:None,drain:false,failed:false,next_input:None,origin:None,coded_blocks:0,tail_emitted:false})}
    fn packet(&self,data:&[u8],pts:i64,tail:bool)->Result<Packet>{
        self.c.validate(data)?;
        if self.c.rate==44100{
            let i=(self.coded_blocks%49)as usize;
            let size=1670+2*(((i+1)*45)/49-(i*45)/49);
            if data.len()!=size{return Err(state("Dolby 44.1 kHz fractional coded frame cadence"))}
        }
        let (stream,epoch,_)=self.origin.ok_or_else(||state("Dolby origin absent"))?;
        let t=Timestamp::new(pts,self.c.base);
        let mut annotations=PacketAnnotations::default();
        if self.coded_blocks==0||tail{
            let skip=SkipSamplesV1{leading:if tail{0}else{PRIMING as u64},trailing:if tail{TRAILING as u64}else{0},
                leading_reason:if tail{SkipReason::UNSPECIFIED}else{SkipReason::ENCODER_DELAY},
                trailing_reason:if tail{SkipReason::ENCODER_PADDING}else{SkipReason::UNSPECIFIED}};
            annotations.push_side(SideData{kind:SKIP_SAMPLES_V1,data:SharedBytes::copy_from_slice(&self.budget,&skip.to_payload())?})?;
        }
        Packet::new(stream,epoch,SharedBytes::copy_from_slice(&self.budget,data)?,
            PacketHeader{pts:Some(t),dts:Some(t),duration:Some(Timestamp::new(BLOCK as i64,self.c.base)),flags:PacketFlags::default(),..Default::default()},annotations)
    }
    fn preflight(&self)->Result<()> {
        let max_coded = ((self.c.bitrate() as usize*1536/(self.c.rate as usize*8))+1)&!1;
        if max_coded+18>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit("Dolby coded payload budget"))}Ok(())
    }
}
impl CodecBackend<Frame,Packet> for Session{
    fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
        if self.drain||self.failed{return Err(state("Dolby encoder closed; requires reset"))}
        if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
        let Frame::Audio(a)=frame else{return Err(no("Dolby encoder requires host audio"))};
        let d=a.desc();let c=self.c;
        if d.rate!=c.rate||d.samples_per_channel!=BLOCK||a.format()!=SampleId::S16Le||
           d.packing!=PcmLayout::Interleaved||d.channels.positions()!=c.layout().positions()||
           a.bytes().len()!=2*BLOCK*usize::from(c.ch)||!frame.annotations().metadata().is_empty()||
           !frame.annotations().side_data().is_empty(){return Err(no("Dolby source frame geometry or metadata mismatch"))}
        let pts=frame.pts().ok_or_else(||no("Dolby requires known input PTS"))?;
        if pts.base()!=c.base||frame.duration()!=Some(Timestamp::new(BLOCK as i64,c.base))||
           self.next_input.is_some_and(|t|t!=pts.ticks())||
           self.origin.is_some_and(|(s,e,_)|s!=frame.stream()||e!=frame.epoch()){
            return Err(bad("Dolby clock/stream/epoch continuity requires reset"))
        }
        let next=pts.ticks().checked_add(BLOCK as i64).ok_or_else(overflow)?;
        let coded_pts=pts.ticks().checked_sub(PRIMING).ok_or_else(overflow)?;
        next.checked_add(TRAILING).ok_or_else(overflow)?;
        // Reserve representability of the final drain packet before backend mutation.
        let blocks=self.coded_blocks.checked_add(1).ok_or_else(overflow)?;
        self.preflight()?;
        self.failed=true;
        // Backend takes [L,C,R,Ls,Rs,LFE]; API [L,R,C,LFE,Ls,Rs].
        let reordered;
        let pcm=if c.ch==6{
            let mut out=Vec::with_capacity(a.bytes().len());
            for lane in a.bytes().chunks_exact(12){for j in [0,2,1,4,5,3]{out.extend_from_slice(&lane[2*j..2*j+2]);}}
            reordered=out;reordered.as_slice()
        }else{a.bytes()};
        let owned=encode_block(self.e.as_mut(),pcm)?;let data=&owned;
        if self.origin.is_none(){self.origin=Some((frame.stream(),frame.epoch(),pts.ticks()))}
        self.out=Some(self.packet(data,coded_pts,false)?);self.coded_blocks=blocks;self.next_input=Some(next);self.failed=false;
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{
        if self.failed{return Err(state("Dolby encoder failed; requires reset"))}
        if let Some(p)=self.out.take(){return Ok(PullOutcome::Item(p))}
        if !self.drain{return Ok(PullOutcome::NeedInput)}
        if self.tail_emitted||self.origin.is_none(){return Ok(PullOutcome::Eof)}
        self.preflight()?;
        let pts=self.next_input.ok_or_else(||state("Dolby next clock absent"))?.checked_sub(PRIMING).ok_or_else(overflow)?;
        self.failed=true;
        let owned=encode_block(self.e.as_mut(),&vec![0u8;BLOCK*usize::from(self.c.ch)*2])?;let data=&owned;
        let p=self.packet(data,pts,true)?;self.tail_emitted=true;self.failed=false;Ok(PullOutcome::Item(p))
    }
    fn finish(&mut self)->Result<()>{if self.failed{return Err(state("Dolby encoder failed; requires reset"))}self.drain=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.c,self.budget.clone())?;Ok(())}
}
fn encode_block(e:&mut dyn ox::Encoder,pcm:&[u8])->Result<Vec<u8>>{
 let f=ox::Frame::Audio(ox::AudioFrame{samples:BLOCK as u32,pts:None,data:vec![pcm.to_vec()]});
 let p=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{e.send_frame(&f)?;e.receive_packet()})).map_err(|_|bad("Dolby encoder failed"))?.map_err(|_|bad("Dolby encoder rejected PCM"))?;
 Ok(p.data.to_vec())
}
struct Native(&'static str,MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Config::probe(c,self.0,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(Dec::new(Config::probe(c,self.0,Direction::Decode).ok_or_else(||no("unsupported Dolby decode"))?,self.1.clone())?))}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Config::probe(c,self.0,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(Session::new(Config::probe(c,self.0,Direction::Encode).ok_or_else(||no("unsupported Dolby encode"))?,self.1.clone())?))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 for id in ["ac3","eac3"]{for (op,dir) in [(Operation::Decode,"decode"),(Operation::Encode,"encode")]{
 let factory=if op==Operation::Decode{Factory::Decode(Box::new(Native(id,budget.clone())))}else{Factory::Encode(Box::new(Native(id,budget.clone())))};
 b.register(Capability::new(format!("rust.oxideav.{id}.{dir}"),id.into(),vec![],MediaKind::Audio,op,Provider::NativeRust,"0.0.11".into(),0,Availability::DeclaredAvailable)?,factory)?;
 }}Ok(())
}
/// Qualification helper: actual guarded registry, coded records including trim.
/// Header u32 BE count of config bytes (zero), then records:
/// i64 BE PTS, u32 BE duration, u32 BE leading, u32 BE trailing, u32 BE extent, data.
pub fn fixture_encode(id:&str,rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
    if channels>2{return Err(no("Dolby mono/stereo fixture shape"))}
    fixture_profile(id,rate,channels,pts,input)
}
pub fn fixture_surround(id:&str,rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
    if id!="eac3"||channels!=6{return Err(no("Dolby surround fixture shape"))}
    fixture_profile(id,rate,channels,pts,input)
}
fn fixture_profile(id:&str,rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
    use fm_core::codec::{Encoder,PushOutcome};
    use fm_core::provider::{BackendPolicy,Instance};
    use fm_core::stream::StreamOptions;
    use fm_core::side_semantics::{inspect_skip_samples_v1,SkipLookup};
    let c=Config::new(id,rate,channels).ok_or_else(||no("Dolby fixture shape"))?;
    let block_bytes=BLOCK*usize::from(channels)*2;
    if input.is_empty()||input.len()>16*1024*1024||input.len()%block_bytes!=0{return Err(bad("Dolby fixture requires whole 1536-sample blocks"))}
    let budget=MemoryBudget::new(8*1024*1024);
    let s=fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,id,StreamOptions{
        time_base:Some(c.base),
        params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(channels),
            sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:c.coding()}),..Default::default()})?;
    let cfg=OpenConfig::new(s,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)?;
    let registry=crate::catalog(&budget)?;
    let Instance::Encode(mut enc)=registry.select(&cfg)?.open()?.instance else{return Err(state("Dolby fixture missing encoder"))};
    let mut out=0u32.to_be_bytes().to_vec();
    let mut expected=pts.checked_sub(PRIMING).ok_or_else(overflow)?;let mut first=true;
    let mut append=|p:Packet,tail:bool|->Result<()>{
        if p.pts()!=Some(Timestamp::new(expected,c.base))||p.dts()!=p.pts()||
           p.duration()!=Some(Timestamp::new(BLOCK as i64,c.base))||p.flags().corrupt||p.flags().discard{return Err(state("Dolby fixture packet timing"))}
        let (lead,trail)=match (first,tail,inspect_skip_samples_v1(p.side_data())){
            (true,false,SkipLookup::Present{value,..}) if value.leading==PRIMING as u64&&value.trailing==0&&value.leading_reason==SkipReason::ENCODER_DELAY=>(value.leading as u32,0),
            (false,true,SkipLookup::Present{value,..}) if value.trailing==TRAILING as u64&&value.leading==0&&value.trailing_reason==SkipReason::ENCODER_PADDING=>(0,value.trailing as u32),
            (false,false,SkipLookup::Absent)=>(0,0),
            _=>return Err(state("Dolby trim metadata mismatch")),
        };
        first=false;expected=expected.checked_add(BLOCK as i64).ok_or_else(overflow)?;
        let data=p.payload().as_slice();out.extend_from_slice(&p.pts().ok_or_else(||state("Dolby missing PTS"))?.ticks().to_be_bytes());
        out.extend_from_slice(&(BLOCK as u32).to_be_bytes());out.extend_from_slice(&lead.to_be_bytes());out.extend_from_slice(&trail.to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());out.extend_from_slice(data);Ok(())
    };
    for (i,b) in input.chunks_exact(block_bytes).enumerate(){
        let t=pts.checked_add((i*BLOCK) as i64).ok_or_else(overflow)?;
        let f=Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(t,c.base)),
            AudioDesc{rate,channels:c.layout(),samples_per_channel:BLOCK,packing:PcmLayout::Interleaved},SampleId::S16Le,
            SharedBytes::copy_from_slice(&budget,b)?,FrameAnnotations::new(Some(Timestamp::new(BLOCK as i64,c.base)),Default::default())?)?);
        if !matches!(enc.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state("Dolby fixture input rejected"))}
        let PullOutcome::Item(p)=enc.pull()? else{return Err(state("Dolby fixture output missing"))};append(p,false)?;
        if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(state("Dolby unexpected extra packet"))}
    }
    enc.finish()?;
    let PullOutcome::Item(p)=enc.pull()? else{return Err(state("Dolby fixture missing tail"))};append(p,true)?;
    if !matches!(enc.pull()?,PullOutcome::Eof){return Err(state("Dolby fixture missing EOF"))}
    Ok(out)
}

#[cfg(test)]
mod tests{
 use super::*;
 fn frame(c:Config,b:&MemoryBudget,pts:i64)->Frame{
 let data=vec![0u8;2*BLOCK*usize::from(c.ch)];
 Frame::Audio(AudioFrame::with_typed_annotations(StreamId(4),Epoch(1),Some(Timestamp::new(pts,c.base)),AudioDesc{rate:c.rate,channels:c.layout(),samples_per_channel:BLOCK,packing:PcmLayout::Interleaved},SampleId::S16Le,SharedBytes::copy_from_slice(b,&data).unwrap(),FrameAnnotations::new(Some(Timestamp::new(BLOCK as i64,c.base)),Default::default()).unwrap()).unwrap())
 }
 #[test]fn limited_profiles(){for (id,r,ch) in [("ac3",24000,1),("eac3",48000,7),("other",48000,2)]{assert!(Config::new(id,r,ch).is_none())}
 for id in ["ac3","eac3"]{let c=Config::new(id,48000,1).unwrap();for data in [&[][..],&[0x0b,0x77][..],&[0;7][..],&[0;4097][..]]{assert!(c.validate(data).is_err())}}}
 #[test]fn surround_config_is_explicit(){
 use fm_core::frame::Speaker::*;
 for id in ["ac3","eac3"] {
    let c=Config::new(id,48000,6).unwrap();assert_eq!(c.geometry(),(7,true));
    assert_eq!(c.layout().positions(),&[FrontLeft,FrontRight,FrontCenter,LowFrequency,SideLeft,SideRight]);
    let cfg=|coding,dir|OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,id,fm_core::stream::StreamOptions{time_base:Some(c.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(c.rate),channels:Some(c.ch),sample_id:Some(if dir==Direction::Decode{SampleId::F32Le}else{SampleId::S16Le}),packing:Some(SamplePacking::Interleaved)}),coding}),..Default::default()}).unwrap(),dir,fm_core::provider::BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
    assert!(Config::probe(&cfg(Default::default(),Direction::Decode),id,Direction::Decode).is_none());
    assert!(Config::probe(&cfg(c.coding(),Direction::Decode),id,Direction::Decode).is_some());
    assert_eq!(Config::probe(&cfg(c.coding(),Direction::Encode),id,Direction::Encode).is_some(),false);
    assert_eq!(Config::new(id,44100,6).is_some(),id=="ac3");assert!(Config::new(id,24000,6).is_none());
 }
 }
 #[test]fn extra_lfe_named_decode_only_geometry(){
  use fm_core::frame::Speaker::*;
  for id in ["ac3","eac3"]{for rate in [32000,44100,48000]{for ch in [2,4]{
   let c=Config{extra_lfe:true,..Config::new(id,rate,ch).unwrap()};let cfg=|dir|OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,id,fm_core::stream::StreamOptions{time_base:Some(c.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(ch),sample_id:Some(if dir==Direction::Decode{SampleId::F32Le}else{SampleId::S16Le}),packing:Some(SamplePacking::Interleaved)}),coding:c.coding()}),..Default::default()}).unwrap(),dir,fm_core::provider::BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
   assert!(Config::probe(&cfg(Direction::Encode),id,Direction::Encode).is_none());if rate==44100&&ch==4{assert!(Config::probe(&cfg(Direction::Decode),id,Direction::Decode).is_none());continue;}
   let p=Config::probe(&cfg(Direction::Decode),id,Direction::Decode).unwrap();assert!(p.extra_lfe);assert_eq!(p.geometry(),(if ch==2{1}else{4},true));assert_eq!(p.layout().positions(),if ch==2{&[FrontCenter,LowFrequency][..]}else{&[FrontLeft,FrontRight,LowFrequency,BackCenter][..]});assert!(p.decoder().is_ok());
  }}}
 }
 #[test]fn native_roundtrip_retains_coded_clock_and_skip_metadata(){
 use fm_core::side_semantics::{SkipLookup,inspect_skip_samples_v1};
 for (id,ch) in [("ac3",1),("eac3",2)]{let c=Config::new(id,48000,ch).unwrap();let b=MemoryBudget::new(1024*1024);
 let mut enc=Session::new(c,b.clone()).unwrap();let mut dec=Dec::new(c,b.clone()).unwrap();
 let f=frame(c,&b,-130);
 assert!(matches!(enc.submit(&f).unwrap(),SubmitStatus::Accepted));assert!(matches!(enc.submit(&f).unwrap(),SubmitStatus::NeedOutput));
 enc.finish().unwrap();
 for (i,(leading,trailing)) in [(256,0),(0,1280)].into_iter().enumerate(){let PullOutcome::Item(p)=enc.receive().unwrap()else{panic!("missing packet")};
 assert!(matches!(dec.submit(&p).unwrap(),SubmitStatus::Accepted));assert!(matches!(dec.submit(&p).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(a)=dec.receive().unwrap()else{panic!("missing frame")};
 assert_eq!(a.pts().unwrap().ticks(),-386+1536*i as i64);assert_eq!(a.duration().unwrap().ticks(),1536);
 let SkipLookup::Present{value,..}=inspect_skip_samples_v1(a.annotations().side_data())else{panic!("no trim")};assert_eq!((value.leading,value.trailing),(leading,trailing));
 assert!(matches!(dec.receive().unwrap(),PullOutcome::NeedInput));}
 assert!(matches!(enc.receive().unwrap(),PullOutcome::Eof));dec.finish().unwrap();assert!(matches!(dec.receive().unwrap(),PullOutcome::Eof));
 enc.discard(Epoch(2)).unwrap();dec.discard(Epoch(2)).unwrap();assert!(enc.origin.is_none()&&dec.origin.is_none());}}
 #[test]fn rejects_clock_before_mutation(){let c=Config::new("eac3",48000,1).unwrap();let b=MemoryBudget::new(65536);let mut enc=Session::new(c,b.clone()).unwrap();
 assert!(enc.submit(&frame(c,&b,i64::MAX-1500)).is_err());assert!(enc.origin.is_none()&&!enc.failed);
 assert!(enc.submit(&frame(c,&b,i64::MIN+200)).is_err());assert!(enc.origin.is_none()&&!enc.failed);
 }
}
