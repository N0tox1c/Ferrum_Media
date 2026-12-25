//! Native bounded LucasArts VIMA variable-width ADPCM packets.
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

const DEC:&str="native.adpcm_vima.decode";
pub const MAX_FIXTURE_BYTES:usize=256*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}

// Independent empirical VIMA format description, variable bit width and
// channel-plane hints: https://wiki.multimedia.cx/index.php/VIMA
// SANM packet wrapper: https://wiki.multimedia.cx/index.php/SANM
// Width changes and signed magnitude/escape behavior were independently
// checked against synthetic FFmpeg 9.1 probes. The prediction sum is
// computed directly from the common IMA step size (no predict table).
const MAX_PACKET:usize=32768;
const MAX_FRAMES:usize=4096;
fn width(i:usize)->usize{match i{0..=44=>4,45..=58=>5,59..=73=>6,_=>7}}
fn adjustment(w:usize,m:usize)->i32{
 match w{
  4=>match m{0..=3=>-1,4=>1,5=>2,6=>4,_=>6},
  5=>match m{0..=7=>-1,8..=10=>1,11..=12=>2,13=>4,14=>5,_=>6},
  6=>match m{0..=15=>-1,16..=20=>1,21..=24=>2,25..=27=>4,28..=29=>5,_=>6},
  7=>match m{0..=31=>-1,32..=41=>1,42..=49=>2,50..=55=>4,56..=59=>5,_=>6},
  _=>unreachable!()
 }
}
struct Bits<'a>{b:&'a[u8],i:usize}
impl Bits<'_>{
 fn remaining(&self)->usize{self.b.len()*8-self.i}
 fn take(&mut self,n:usize)->Result<u16>{
  if n>16||n>self.remaining(){return Err(bad("VIMA truncated bit code"))}
  let mut v=0;for _ in 0..n{v=(v<<1)|u16::from((self.b[self.i/8]>>(7-self.i%8))&1);self.i+=1;}Ok(v)
 }
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Spec{rate:u32,ch:u16}
impl Spec{
 fn new(rate:u32,ch:u16)->Option<Self>{
  (matches!(rate,8000|11025|16000|22050|32000|44100|48000)&&matches!(ch,1|2)).then_some(Self{rate,ch})
 }
 fn sample(self)->SampleId{SampleId::S16Le}
 fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
 fn clock(self)->TimeBase{TimeBase::new(1,self.rate).expect("checked VIMA rate")}
 fn pcm_len(self,n:usize)->usize{n*self.ch as usize*2}
 fn extent(self,b:&[u8])->Result<(usize,usize)>{
  if b.len()<4||b.len()>MAX_PACKET{return Err(bad("VIMA coded packet extent"))}
  // Both SANM Wave packet variants preserve their original big-endian
  // count header at codec admission; the extended marker carries an
  // opaque file ID that does not affect packet-local predictors.
  let off=if b[..4]==[0xff;4]{8}else{0};
  let hint=off+4;
  let h=hint+3*self.ch as usize;
  if b.len()<=h{return Err(bad("VIMA coded packet header extent"))}
  let n=u32::from_be_bytes(b[off..hint].try_into().unwrap()) as usize;
  if !(12..=MAX_FRAMES).contains(&n){return Err(no("VIMA bounded sample count"))}
  if (b[hint]&0x80!=0)!=(self.ch==2){return Err(no("VIMA hint/channel mismatch"))}
  let first=if self.ch==2{!b[hint]}else{b[hint]};
  if first>88||self.ch==2&&b[hint+3]>88{return Err(bad("VIMA step index hint"))}
  Ok((h,n))
 }
 fn decode(self,b:&[u8])->Result<Vec<u8>>{
  let(h,n)=self.extent(b)?;let mut r=Bits{b:&b[h..],i:0};let ch=self.ch as usize;
  let mut raw=vec![0u8;self.pcm_len(n)];let hint_at=h-3*ch;
  for c in 0..ch{
   let hint=b[hint_at+c*3];let mut idx=usize::from(if c==0&&ch==2{!hint}else{hint});
   let mut last=i32::from(i16::from_be_bytes([b[hint_at+1+c*3],b[hint_at+2+c*3]]));
   for j in 0..n{
    let w=width(idx);let code=usize::from(r.take(w)?);
    let sign=1<<(w-1);let m=code&(sign-1);
    if m==sign-1 {last=i32::from(r.take(16)? as i16);}
    else if m!=0 {
     let step=crate::ima::STEP[idx];
     // Fractional binary weighting of the magnitude bits, truncating each
     // term before summation; the zero symbol is exactly zero delta.
     let mut d=step>>(w-1);
     for k in 0..w-1{if m&(1<<k)!=0{d+=step>>(w-2-k);}}
     last=(last+if code&sign==0{d}else{-d}).clamp(-32768,32767);
    }
    idx=(idx as i32+adjustment(w,m)).clamp(0,88) as usize;
    let at=(j*ch+c)*2;raw[at..at+2].copy_from_slice(&(last as i16).to_le_bytes());
   }
  }
  let remaining=r.remaining();
  if remaining>=8||r.take(remaining)?!=0{return Err(bad("VIMA noncanonical trailing bits"))}
  Ok(raw)
 }
}
fn profile(c:&OpenConfig,dir:Direction)->Option<Spec>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="adpcm_vima"||c.direction()!=dir||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let spec=Spec::new(a.sample_rate_hz?,a.channels?)?;
 (p.coding==Default::default()&&s.time_base()==Some(spec.clock())&&a.sample_id==Some(SampleId::S16Le)&&a.packing==Some(SamplePacking::Interleaved)).then_some(spec)
}
type Next=Option<(StreamId,Epoch,i64)>;
fn timing(spec:Spec,n:usize,stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,duration:Option<Timestamp>,next:Next)->Result<(Timestamp,Next)>{
 let t=pts.ok_or_else(||bad("VIMA ADPCM PTS required"))?;
 let n=n as i64;
 if t.base()!=spec.clock()||duration!=Some(Timestamp::new(n,spec.clock()))||next.is_some_and(|x|x!=(stream,epoch,t.ticks())){return Err(bad("VIMA ADPCM clock/identity discontinuity requires reset"))}
 let end=t.ticks().checked_add(n).ok_or_else(||bad("VIMA ADPCM clock overflow"))?;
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
  if self.drain{return Err(state("VIMA ADPCM draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let s=self.spec;let(_,n)=s.extent(p.payload().as_slice())?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("VIMA ADPCM packet annotations"))}
  let(t,next)=timing(s,n,p.stream(),p.epoch(),p.pts(),p.duration(),self.next)?;
  if p.dts().is_some_and(|d|d!=t){return Err(bad("VIMA ADPCM DTS mismatch"))}
  if s.pcm_len(n)>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("VIMA ADPCM PCM quota"))}
  let raw=s.decode(p.payload().as_slice())?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(t),
   AudioDesc{rate:s.rate,channels:s.layout(),samples_per_channel:n,packing:PcmLayout::Interleaved},s.sample(),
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
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=profile(c,Direction::Decode).ok_or_else(||no("VIMA ADPCM profile required"))?;Ok(Box::new(Session::<Frame>::new(s,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(DEC.into(),"adpcm_vima".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(s:Spec,direction:Direction)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"adpcm_vima",StreamOptions{time_base:Some(s.clock()),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(s.rate),channels:Some(s.ch),sample_id:Some(s.sample()),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,s:Spec,t:i64,bytes:&[u8])->Result<Packet>{
 let(_,n)=s.extent(bytes)?;let pts=Some(Timestamp::new(t,s.clock()));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(n as i64,s.clock())),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,ch:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let s=Spec::new(rate,ch).ok_or_else(||no("VIMA ADPCM mono/stereo supported rates only"))?;
 if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("VIMA ADPCM fixture extent"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(s,Direction::Decode)?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=DEC{return Err(state("VIMA ADPCM wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("VIMA ADPCM decoder missing"))};
 let mut output=Vec::new();let mut t=pts;let mut rest=input;
 while !rest.is_empty(){
  if rest.len()<2{return Err(bad("VIMA ADPCM fixture length"))}
  let len=usize::from(u16::from_le_bytes([rest[0],rest[1]]));
  if rest.len()<len+2{return Err(bad("VIMA ADPCM fixture truncated"))}
  let(b,next)=rest[2..].split_at(len);rest=next;
  let(_,n)=s.extent(b)?;
  match dec.push(packet(&budget,s,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("VIMA ADPCM backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("VIMA ADPCM missing frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,s.clock()))||f.duration()!=Some(Timestamp::new(n as i64,s.clock())){return Err(state("VIMA ADPCM frame clock"))}
  let Frame::Audio(a)=f else{return Err(state("VIMA ADPCM missing PCM"))};output.extend(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("VIMA ADPCM extra frame"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("VIMA ADPCM PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("VIMA ADPCM drain"))}
 Ok(output)
}
#[cfg(test)]mod tests{
 use super::*;
 fn zero(ch:u16)->Vec<u8>{
  let mut b=12u32.to_be_bytes().to_vec();if ch==2{b.extend([255,0,100,0,0,200]);b.extend([0u8;12])}else{b.extend([0,0,100]);b.extend([0u8;6]);}b
 }
 #[test]fn hints_and_width_changes(){
  let s=Spec::new(22050,2).unwrap();let mut b=zero(2);assert_eq!(s.decode(&b).unwrap(),[100,0,200,0].repeat(12));
  b[7]=89;assert!(s.decode(&b).is_err());assert!(Spec::new(22050,1).unwrap().decode(&zero(2)).is_err());
  assert_eq!([width(44),width(45),width(58),width(59),width(73),width(74)],[4,5,5,6,6,7]);
  // One four-bit escape followed by a signed raw sample. Subsequent
  // 11 zero magnitudes retain the new predictor.
  let s=Spec::new(22050,1).unwrap();let mut b=12u32.to_be_bytes().to_vec();b.extend([0,0,0,0x7f,0xe0,0x00]);b.extend([0;5]);
  assert_eq!(s.decode(&b).unwrap(),[0x00,0xfe].repeat(12));
 }
 #[test]fn pressure_extent_clock(){
  let s=Spec::new(22050,1).unwrap();let b=zero(1);let mem=MemoryBudget::new(24);let input=MemoryBudget::new(1024);
  let mut d=Session::<Frame>::new(s,mem);let p=|t|packet(&input,s,t,&b).unwrap();
  d.submit(&p(0)).unwrap();assert!(matches!(d.submit(&p(12)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(frame)=d.receive().unwrap()else{panic!()};assert!(d.submit(&p(12)).is_err());drop(frame);assert!(d.submit(&p(11)).is_err());
  d.submit(&p(12)).unwrap();d.discard(Epoch(1)).unwrap();d.submit(&p(-7)).unwrap();
 }
}
