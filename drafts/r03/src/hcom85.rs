//! Native HCOM 8-bit Huffman and modulo-delta audio packet decoder.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder, PullOutcome, SubmitStatus, PushOutcome};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::stream::StreamOptions;

const ID:&str="native.hcom.decode";
const MAX_PACKET_BYTES:usize=4096;
const MAX_NODES:usize=511;
pub const MAX_FIXTURE_BYTES:usize=256*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn admitted_rate(rate:u32)->bool{matches!(rate,5512|7350|11025|22050)}
fn clock(rate:u32)->TimeBase{TimeBase::new(1,rate).expect("checked HCOM rate")}

// Background format: legacy FSSD MacBinary HCOM mono U8 Huffman audio
// (https://nagasm.org/ASL/sound05/index.html, Sound File Formats).
// Dictionary layout and absolute/modulo-delta modes were independently
// established using synthetic SoX-generated examples and authored FFmpeg
// 9.1 black-box probes. The dictionary is transmitted by the caller, not
// copied from reference code. The initial predictor byte is not emitted
// at this codec packet boundary; container-level sample counts are separate.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
enum Node{Leaf(u8),Branch([usize;2])}
#[derive(Clone,Debug)]
struct Tree{nodes:Vec<Node>,delta:bool,seed:u8}
impl Tree{
 fn parse(x:&[u8])->Result<Self>{
  if x.len()<19{return Err(bad("HCOM dictionary extent"))}
  let n=usize::from(u16::from_be_bytes([x[0],x[1]]));
  if !(3..=MAX_NODES).contains(&n)||n%2!=1||x.len()!=7+4*n{return Err(bad("HCOM exact odd tree extent"))}
  let mode=u32::from_be_bytes(x[2..6].try_into().unwrap());
  if mode>1{return Err(no("HCOM unsupported coding mode"))}
  let mut nodes=Vec::with_capacity(n);
  for x in x[6..6+4*n].chunks_exact(4){
   let a=i16::from_be_bytes([x[0],x[1]]);let b=i16::from_be_bytes([x[2],x[3]]);
   nodes.push(if a==-1{
    Node::Leaf(u8::try_from(b).map_err(|_|bad("HCOM leaf value"))?)
   }else{
    if a<0||b<0||a==b||a as usize>=n||b as usize>=n{return Err(bad("HCOM branch index"))}
    Node::Branch([a as usize,b as usize])
   });
  }
  if !matches!(nodes[0],Node::Branch(_)){return Err(no("HCOM nontrivial tree required"))}
  // A rooted full binary tree, no aliases, cycles, duplicate leaves or
  // unreachable nodes. Bounded maximum prefix depth.
  let mut seen=[false;MAX_NODES];let mut leaf=[false;256];let mut stack=vec![(0usize,0u8)];let mut count=0;
  while let Some((i,d))=stack.pop(){
   if seen[i]||d>32{return Err(bad("HCOM cycle/shared node or excessive depth"))}
   seen[i]=true;count+=1;
   match nodes[i]{
    Node::Leaf(v)=>{if leaf[v as usize]{return Err(bad("HCOM duplicate leaf"))}leaf[v as usize]=true;},
    Node::Branch([a,b])=>{stack.push((a,d+1));stack.push((b,d+1));}
   }
  }
  if count!=n{return Err(bad("HCOM unreachable dictionary node"))}
  Ok(Self{nodes,delta:mode==1,seed:x[6+4*n]})
 }
 fn symbols(&self,b:&[u8],mut f:impl FnMut(u8))->Result<usize>{
  if b.is_empty()||b.len()>MAX_PACKET_BYTES{return Err(bad("HCOM packet extent"))}
  let mut at=0;let mut n=0;
  for &byte in b{for k in (0..8).rev(){
   let Node::Branch(next)=self.nodes[at] else{return Err(state("HCOM unreachable nonbranch"))};
   at=next[usize::from((byte>>k)&1)];
   if let Node::Leaf(v)=self.nodes[at]{f(v);n+=1;at=0;}
  }}
  if at!=0||n==0{return Err(bad("HCOM packet must end at a complete code boundary"))}
  Ok(n)
 }
 fn decode(&self,b:&[u8],seed:u8,n:usize)->Result<(Vec<u8>,u8)>{
  let mut raw=Vec::with_capacity(n);let mut last=seed;
  let actual=self.symbols(b,|v|{last=if self.delta{last.wrapping_add(v)}else{v};raw.push(last);})?;
  if actual!=n{return Err(state("HCOM symbol count changed"))}
  Ok((raw,last))
 }
}
fn probe(c:&OpenConfig)->Option<(u32,Tree)>{
 let s=c.stream();
 if s.kind()!=MediaKind::Audio||s.codec_name()!="hcom"||c.direction()!=Direction::Decode||c.threads()!=1
 ||c.options().is_some()||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let r=a.sample_rate_hz.filter(|r|admitted_rate(*r))?;
 if p.coding!=Default::default()||s.time_base()!=Some(clock(r))||a.channels!=Some(1)||a.sample_id!=Some(SampleId::U8)||a.packing!=Some(SamplePacking::Interleaved){return None}
 Some((r,Tree::parse(s.extradata()?.as_slice()).ok()?))
}
struct Session{rate:u32,tree:Tree,last:u8,budget:MemoryBudget,out:Option<Frame>,next:Option<(StreamId,Epoch,i64)>,drain:bool}
impl Session{fn new(rate:u32,tree:Tree,budget:MemoryBudget)->Self{Self{rate,last:tree.seed,tree,budget,out:None,next:None,drain:false}}}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.drain{return Err(state("HCOM decoder draining"))}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let b=p.payload().as_slice();let n=self.tree.symbols(b, |_|{})?;
  if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.position().is_some(){return Err(no("HCOM packet annotations"))}
  let pts=p.pts().ok_or_else(||bad("HCOM PTS required"))?;
  if pts.base()!=clock(self.rate)||p.dts().is_some_and(|d|d!=pts)||p.duration()!=Some(Timestamp::new(n as i64,clock(self.rate)))||self.next.is_some_and(|x|x!=(p.stream(),p.epoch(),pts.ticks())){return Err(bad("HCOM clock/identity discontinuity requires reset"))}
  let next=pts.ticks().checked_add(n as i64).ok_or_else(||bad("HCOM clock overflow"))?;
  if n>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("HCOM PCM quota"))}
  let(raw,last)=self.tree.decode(b,self.last,n)?;
  self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),
   AudioDesc{rate:self.rate,channels:ChannelLayout::Mono,samples_per_channel:n,packing:PcmLayout::Interleaved},
   SampleId::U8,SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(p.duration(),Default::default())?)?));
  self.last=last;self.next=Some((p.stream(),p.epoch(),next));Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.drain=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.drain=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.out=None;self.next=None;self.last=self.tree.seed;self.drain=false;Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let(rate,tree)=probe(c).ok_or_else(||no("HCOM profile required"))?;Ok(Box::new(Session::new(rate,tree,self.0.clone())))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 b.register(Capability::new(ID.into(),"hcom".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
fn config(b:&MemoryBudget,rate:u32,extra:&[u8])->Result<OpenConfig>{
 OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"hcom",StreamOptions{time_base:Some(clock(rate)),extradata:Some(SharedBytes::copy_from_slice(b,extra)?),params:Some(CodecParams{
 media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(1),sample_id:Some(SampleId::U8),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(b:&MemoryBudget,rate:u32,n:usize,t:i64,bytes:&[u8])->Result<Packet>{
 let pts=Some(Timestamp::new(t,clock(rate)));
 Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(b,bytes)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(n as i64,clock(rate))),..Default::default()},Default::default())
}
pub fn fixture(rate:u32,ch:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
 if !admitted_rate(rate)||ch!=1{return Err(no("HCOM mono and legacy rates only"))}
 if input.len()<2||input.len()>MAX_FIXTURE_BYTES{return Err(bad("HCOM fixture input extent"))}
 let len=usize::from(u16::from_le_bytes([input[0],input[1]]));
 if len>input.len()-2{return Err(bad("HCOM fixture truncated dictionary"))}
 let(extra,mut left)=input[2..].split_at(len);let tree=Tree::parse(extra)?;
 if left.is_empty(){return Err(bad("HCOM fixture needs packet"))}
 let budget=MemoryBudget::new(64*1024);let cfg=config(&budget,rate,extra)?;let cat=crate::catalog(&budget)?;let chosen=cat.select(&cfg)?;
 if chosen.capability().id()!=ID{return Err(state("HCOM fixture wrong provider"))}
 let Instance::Decode(mut dec)=chosen.open()?.instance else{return Err(state("HCOM decode missing"))};
 let mut raw=Vec::new();let mut t=pts;
 while !left.is_empty(){
  if left.len()<2{return Err(bad("HCOM truncated fixture packet length"))}
  let size=usize::from(u16::from_le_bytes([left[0],left[1]]));
  if size>left.len()-2{return Err(bad("HCOM truncated fixture packet"))}
  let(b,rest)=left[2..].split_at(size);left=rest;
  let n=tree.symbols(b, |_|{})?;
  match dec.push(packet(&budget,rate,n,t,b)?){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("HCOM unexpected backpressure")),Err(e)=>return Err(e.error)}
  let PullOutcome::Item(f)=dec.pull()?else{return Err(state("HCOM decoded frame missing"))};
  fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
  if f.pts()!=Some(Timestamp::new(t,clock(rate)))||f.duration()!=Some(Timestamp::new(n as i64,clock(rate))){return Err(state("HCOM decoded clock mismatch"))}
  let Frame::Audio(a)=f else{return Err(state("HCOM PCM missing"))};raw.extend_from_slice(a.bytes());
  if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("HCOM unexpected output"))}
  t=t.checked_add(n as i64).ok_or_else(||bad("HCOM PTS overflow"))?;
 }
 dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("HCOM unexpected drain"))}Ok(raw)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn extra(mode:u32,seed:u8)->Vec<u8>{
  let mut x=3u16.to_be_bytes().to_vec();x.extend(mode.to_be_bytes());
  for i in [1i16,2,-1,5,-1,240]{x.extend(i.to_be_bytes());}
  x.push(seed);x
 }
 #[test]fn absolute_delta_and_tree_validation(){
  let tree=Tree::parse(&extra(0,128)).unwrap();let(raw,_)=tree.decode(&[0xa5],128,8).unwrap();assert_eq!(raw,[240,5,240,5,5,240,5,240]);
  let tree=Tree::parse(&extra(1,128)).unwrap();let(raw,_)=tree.decode(&[0xa5],128,8).unwrap();assert_eq!(raw,[112,117,101,106,111,95,100,84]);
  let mut x=extra(1,128);x[7]=0;assert!(Tree::parse(&x).is_err());assert!(Tree::parse(&extra(2,0)).is_err());
 }
 #[test]fn state_pressure_and_reset(){
  let tree=Tree::parse(&extra(1,128)).unwrap();let mem=MemoryBudget::new(8);let input=MemoryBudget::new(32);
  let mut d=Session::new(22050,tree,mem);let p=|t|packet(&input,22050,8,t,&[0xff]).unwrap();
  d.submit(&p(0)).unwrap();assert!(matches!(d.submit(&p(8)).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!()};let first=a.bytes().to_vec();
  assert!(d.submit(&p(8)).is_err());drop(a);assert!(d.submit(&p(7)).is_err());d.submit(&p(8)).unwrap();
  d.discard(Epoch(1)).unwrap();d.submit(&p(0)).unwrap();let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!()};assert_eq!(a.bytes(),first);
 }
}
