//! Native Smacker Huffman-packed DPCM audio packets.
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

const DEC:&str="native.smackaud.decode";
pub const MAX_FIXTURE_BYTES:usize=256*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}

// Independent Smacker format description: packed 8-bit Huffman trees,
// lane-byte seeds, LSB bit order, low-byte delta before high-byte delta.
// https://wiki.multimedia.cx/index.php/Smacker#Huffman_DPCM
// Explicit terminal tree bit and modulo reconstruction confirmed against
// synthetic authored SMK files and the frozen FFmpeg 9.1 decoder.
const MAX_PACKET:usize=32768;
const MAX_PCM:usize=32768;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Spec{rate:u32,ch:u16,bytes:usize}
impl Spec{
 fn new(rate:u32,ch:u16,bits:u8)->Option<Self>{
  (matches!(rate,8000|11025|22050|44100|48000)&&matches!(ch,1|2)&&matches!(bits,8|16)).then_some(Self{rate,ch,bytes:usize::from(bits/8)})
 }
 fn sample(self)->SampleId{if self.bytes==1{SampleId::U8}else{SampleId::S16Le}}
 fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
 fn clock(self)->TimeBase{TimeBase::new(1,self.rate).expect("checked Smacker rate")}
 fn stride(self)->usize{self.ch as usize*self.bytes}
 fn pcm_len(self,n:usize)->usize{n*self.stride()}
 fn extent(self,b:&[u8])->Result<(usize,usize)>{
  if b.len()<5||b.len()>MAX_PACKET{return Err(bad("Smacker coded packet extent"))}
  let bytes=u32::from_le_bytes(b[..4].try_into().unwrap()) as usize;
  if bytes==0||bytes>MAX_PCM||bytes%self.stride()!=0{return Err(bad("Smacker PCM length"))}
  Ok((4,bytes/self.stride()))
 }
 fn decode(self,b:&[u8])->Result<Vec<u8>>{
  let(h,n)=self.extent(b)?;let mut r=Bits{b:&b[h..],i:0};
  if r.take(1)?!=1||r.take(1)?!=u8::from(self.ch==2)||r.take(1)?!=u8::from(self.bytes==2){return Err(no("Smacker data/channel/width flags"))}
  let mut trees=Vec::with_capacity(self.stride());
  for _ in 0..self.stride(){trees.push(Tree::read(&mut r)?);}
  let mut last=[0u16;2];
  for c in (0..self.ch as usize).rev(){
   last[c]=if self.bytes==1{u16::from(r.take(8)?)}else{u16::from_be_bytes([r.take(8)?,r.take(8)?])};
  }
  let mut raw=Vec::with_capacity(self.pcm_len(n));
  let mut append=|value:u16|{if self.bytes==1{raw.push(value as u8)}else{raw.extend(value.to_le_bytes());}};
  for c in 0..self.ch as usize{append(last[c]);}
  for _ in 1..n{for c in 0..self.ch as usize{
   let low=trees[c*self.bytes].value(&mut r)?;
   let high=if self.bytes==2{trees[c*self.bytes+1].value(&mut r)?}else{0};
   last[c]=last[c].wrapping_add(u16::from_le_bytes([low,high]));
   append(last[c]);
  }}
  let remaining=r.remaining();
  if remaining>=8||r.take(remaining)?!=0{return Err(bad("Smacker noncanonical trailing bits"))}
  Ok(raw)
 }
}
struct Bits<'a>{b:&'a[u8],i:usize}
impl Bits<'_>{
 fn remaining(&self)->usize{self.b.len()*8-self.i}
 fn take(&mut self,n:usize)->Result<u8>{
  if n>8||n>self.remaining(){return Err(bad("Smacker truncated bits"))}
  let mut v=0;for shift in 0..n{v|=((self.b[self.i/8]>>(self.i%8))&1)<<shift;self.i+=1;}Ok(v)
 }
}
#[derive(Clone,Copy,Debug)]
enum Node{Leaf(u8),Branch([usize;2])}
struct Tree(Vec<Node>);
impl Tree{
 fn insert(nodes:&mut Vec<Node>,leaves:&mut [bool;256],r:&mut Bits<'_>,d:u8)->Result<usize>{
  if nodes.len()>=511||d>32{return Err(bad("Smacker Huffman depth/node bound"))}
  let i=nodes.len();nodes.push(Node::Leaf(0));
  nodes[i]=if r.take(1)?==0{
   let v=r.take(8)?;if leaves[v as usize]{return Err(bad("Smacker duplicate Huffman leaf"))}
   leaves[v as usize]=true;Node::Leaf(v)
  }else{
   let a=Self::insert(nodes,leaves,r,d+1)?;let b=Self::insert(nodes,leaves,r,d+1)?;
   Node::Branch([a,b])
  };
  Ok(i)
 }
 fn read(r:&mut Bits<'_>)->Result<Self>{
  if r.take(1)?!=1{return Err(no("Smacker absent Huffman tree"))}
  let mut nodes=Vec::new();Self::insert(&mut nodes,&mut [false;256],r,0)?;
  if r.take(1)?!=0{return Err(bad("Smacker missing tree terminal bit"))}
  Ok(Self(nodes))
 }
 fn value(&self,r:&mut Bits<'_>)->Result<u8>{
  let mut i=0;loop{match self.0[i]{Node::Leaf(v)=>return Ok(v),Node::Branch(next)=>i=next[r.take(1)? as usize]}}
 }
}
fn profile(c:&OpenConfig,dir:Direction)->Option<Spec>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||!matches!(s.codec_name(),"smackaud"|"smackaudio")||c.direction()!=dir||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
 let bits=match a.sample_id?{SampleId::U8=>8,SampleId::S16Le=>16,_=>return None};
 let spec=Spec::new(a.sample_rate_hz?,a.channels?,bits)?;
 (p.coding==Default::default()&&s.time_base()==Some(spec.clock())&&a.packing==Some(SamplePacking::Interleaved)).then_some(spec)
}
type Next=Option<(StreamId,Epoch,i64)>;
fn timing(spec:Spec,n:usize,stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,duration:Option<Timestamp>,next:Next)->Result<(Timestamp,Next)>{
 let t=pts.ok_or_else(||bad("Smacker DPCM PTS required"))?;
 let n=n as i64;
 if t.base()!=spec.clock()||duration!=Some(Timestamp::new(n,spec.clock()))||next.is_some_and(|x|x!=(stream,epoch,t.ticks())){return Err(bad("Smacker DPCM clock/identity discontinuity requires reset"))}
 let end=t.ticks().checked_add(n).ok_or_else(||bad("Smacker DPCM clock overflow"))?;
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
  if self.drain{return Err(state("Smacker DPCM draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let s=self.spec;let(_,n)=s.extent(p.payload().as_slice())?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("Smacker DPCM packet annotations"))}
  let(t,next)=timing(s,n,p.stream(),p.epoch(),p.pts(),p.duration(),self.next)?;
  if p.dts().is_some_and(|d|d!=t){return Err(bad("Smacker DPCM DTS mismatch"))}
  if s.pcm_len(n)>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("Smacker DPCM PCM quota"))}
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
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=profile(c,Direction::Decode).ok_or_else(||no("Smacker DPCM profile required"))?;Ok(Box::new(Session::<Frame>::new(s,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(DEC.into(),"smackaud".into(),vec!["smackaudio".into()],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(s:Spec,direction:Direction)->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"smackaud",StreamOptions{time_base:Some(s.clock()),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(s.rate),channels:Some(s.ch),sample_id:Some(s.sample()),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,s:Spec,t:i64,bytes:&[u8])->Result<Packet>{
 let(_,n)=s.extent(bytes)?;let pts=Some(Timestamp::new(t,s.clock()));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(n as i64,s.clock())),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,ch:u16,bits:u8,pts:i64,input:&[u8])->Result<Vec<u8>>{
 let s=Spec::new(rate,ch,bits).ok_or_else(||no("Smacker DPCM 8/16-bit mono/stereo supported rates only"))?;
 if input.is_empty()||input.len()>MAX_FIXTURE_BYTES{return Err(bad("Smacker DPCM fixture extent"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(s,Direction::Decode)?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=DEC{return Err(state("Smacker DPCM wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("Smacker DPCM decoder missing"))};
 let mut output=Vec::new();let mut t=pts;let mut rest=input;
 while !rest.is_empty(){
  if rest.len()<2{return Err(bad("Smacker DPCM fixture length"))}
  let len=usize::from(u16::from_le_bytes([rest[0],rest[1]]));
  if rest.len()<len+2{return Err(bad("Smacker DPCM fixture truncated"))}
  let(b,next)=rest[2..].split_at(len);rest=next;
  let(_,n)=s.extent(b)?;
  match dec.push(packet(&budget,s,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("Smacker DPCM backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("Smacker DPCM missing frame"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,s.clock()))||f.duration()!=Some(Timestamp::new(n as i64,s.clock())){return Err(state("Smacker DPCM frame clock"))}
  let Frame::Audio(a)=f else{return Err(state("Smacker DPCM missing PCM"))};output.extend(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("Smacker DPCM extra frame"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("Smacker DPCM PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("Smacker DPCM drain"))}
 Ok(output)
}
#[cfg(test)]mod tests{
 use super::*;
 fn pkt(spec:Spec,base:u16,value:u8,n:usize)->Vec<u8>{
  let mut b=Vec::new();let mut i=0;
  let mut put=|v:u8,k:usize|{for j in 0..k{if i%8==0{b.push(0u8)}b[i/8]|=((v>>j)&1)<<(i%8);i+=1;}};
  put(1,1);put(u8::from(spec.ch==2),1);put(u8::from(spec.bytes==2),1);
  for _ in 0..spec.stride(){put(1,1);put(0,1);put(value,8);put(0,1);}
  for _ in 0..spec.ch{if spec.bytes==2{put((base>>8) as u8,8)}put(base as u8,8);}
  let mut out=(spec.pcm_len(n) as u32).to_le_bytes().to_vec();out.extend(b);out
 }
 #[test]fn modulo_and_constant_tree(){
  let s=Spec::new(22050,1,16).unwrap();let b=pkt(s,0xfffe,1,3);
  assert_eq!(s.decode(&b).unwrap(),[0xfe,0xff,0xff,0x00,0x00,0x02]);
  let s=Spec::new(22050,1,8).unwrap();let mut b=pkt(s,254,1,4);
  assert_eq!(s.decode(&b).unwrap(),[254,255,0,1]);b.push(0);assert!(s.decode(&b).is_err());
 }
 #[test]fn pressure_extent_clock(){
  let s=Spec::new(22050,1,8).unwrap();let b=pkt(s,1,2,4);let mem=MemoryBudget::new(4);let input=MemoryBudget::new(1024);
  let mut d=Session::<Frame>::new(s,mem);let p=|t|packet(&input,s,t,&b).unwrap();
  d.submit(&p(0)).unwrap();assert!(matches!(d.submit(&p(4)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(frame)=d.receive().unwrap()else{panic!()};assert!(d.submit(&p(4)).is_err());drop(frame);assert!(d.submit(&p(3)).is_err());
  d.submit(&p(4)).unwrap();d.discard(Epoch(1)).unwrap();d.submit(&p(-7)).unwrap();
 }
}
