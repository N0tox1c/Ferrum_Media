//! Fraps v2/v4 YUVJ420 BT709 and v3/v5 BGR24 compressed intra frames.
//! Independently written from public MultimediaWiki Fraps format description
//! (https://wiki.multimedia.cx/index.php/Fraps) and synthetic oracle probes.
//! Deterministic histogram tree (include zero-frequency leaves, stable ties),
//! little-endian bit words, vertical modular predictor; no repeat frames,
//! unknown flags, palette, arbitrary plane padding or temporal claims.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch,Frame,MemoryBudget,Packet,SharedBytes,StreamId,TimeBase,Timestamp,MediaError,ErrorKind,Result};
use fm_core::codec::{Decoder,PullOutcome,PushOutcome,SubmitStatus};
use fm_core::params::{MediaParams,ProfileId,CodecParams,CodedSize,VideoParams,CodingHints};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,DecodeFactory,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::stream::StreamOptions;
use fm_core::layout::PixelId;
const ID:&str="native.fraps.huffman-intra.decode";const PROFILE:&str="huffman-intra";
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"Fraps Huffman intra packet/shape")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"Fraps Huffman bounds")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"Fraps Huffman lifecycle")}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn supported(s:VideoShape)->bool{s.bytes().is_ok()&&(s.format==PixelId::Bgr24||(s.format==PixelId::Yuv420p8&&s.width%2==0&&s.height%2==0))}
fn word(b:&[u8],i:usize)->Result<u32>{Ok(u32::from_le_bytes(b.get(i..i+4).ok_or_else(bad)?.try_into().unwrap()))}
fn plane(b:&[u8],w:usize,h:usize,base:u8)->Result<Vec<u8>>{
 if b.len()<1028||b.len()%4!=0{return Err(bad())}
 let mut queue=Vec::with_capacity(256);let mut tree=Vec::with_capacity(511);
 for i in 0..256{queue.push((u64::from(word(b,i*4)?),i));tree.push(None)}
 queue.sort_by_key(|&(freq,sym)|(freq,sym));let sum: u64=queue.iter().map(|x|x.0).sum();if sum==0||sum>i32::MAX as u64{return Err(bad())}
 while queue.len()>1{
  let(a,x)=queue.remove(0);let(c,y)=queue.remove(0);let weight=a+c;
  let idx=tree.len();tree.push(Some((x,y)));
  let pos=queue.partition_point(|&(n,_)|n<=weight);queue.insert(pos,(weight,idx));
 }
 let root=queue[0].1;let words=&b[1024..];let mut pos=0usize;
 let bit=|p:&mut usize|->Result<usize>{if *p>=words.len()*8{return Err(bad())}let v=word(words,(*p/32)*4)?;let k=((v>>(31-*p%32))&1)as usize;*p+=1;Ok(k)};
 let mut out:Vec<u8>=Vec::new();out.try_reserve_exact(w*h).map_err(|_|cap())?;
 for i in 0..w*h{
  let mut node=root;while let Some((l,r))=tree[node]{node=if bit(&mut pos)?==0{l}else{r}}
  let prev=if i>=w{out[i-w]}else{base};out.push(prev.wrapping_add(node as u8));
 }
 if pos.div_ceil(32)*32!=words.len()*8{return Err(bad())}
 while pos<words.len()*8{if bit(&mut pos)?!=0{return Err(bad())}}
 Ok(out)
}
pub fn decode(s:VideoShape,b:&[u8])->Result<Vec<u8>>{
 if !supported(s)||b.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(bad())}
 let v=*b.first().ok_or_else(bad)?;if !matches!((v,s.format),(2|4,PixelId::Yuv420p8)|(3|5,PixelId::Bgr24)){return Err(bad())}
 let head=match b.get(..4){Some([_,0,0,0])=>4,Some([_,0,0,64]) if b.get(4..8)==Some(&[0;4])=>8,_=>return Err(bad())};
 if b.get(head..head+4)!=Some(b"FPSx"){return Err(bad())}
 let offsets=[word(b,head+4)? as usize,word(b,head+8)? as usize,word(b,head+12)? as usize];let body=b.get(head..).ok_or_else(bad)?;
 if offsets[0]!=16||offsets[1]<=offsets[0]||offsets[2]<=offsets[1]||offsets[2]>=body.len(){return Err(bad())}
 let ranges=[offsets[0]..offsets[1],offsets[1]..offsets[2],offsets[2]..body.len()];
 let(w,h)=(s.width as usize,s.height as usize);let mut a=Vec::new();
 for(i,r)in ranges.into_iter().enumerate(){let chroma=s.format==PixelId::Yuv420p8&&i!=0;a.push(plane(body.get(r).ok_or_else(bad)?,if chroma{w/2}else{w},if chroma{h/2}else{h},if chroma{128}else{0})?)}
 let mut out=Vec::new();out.try_reserve_exact(s.bytes()?).map_err(|_|cap())?;
 if s.format==PixelId::Yuv420p8{for p in a{out.extend(p)}}else{for y in(0..h).rev(){for x in 0..w{let i=y*w+x;let g=a[1][i];out.extend_from_slice(&[a[0][i].wrapping_add(g),g,a[2][i].wrapping_add(g)])}}}Ok(out)
}
fn config(c:&OpenConfig)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="fraps"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps.is_some(){return None}let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};supported(shape).then_some(shape)
}
struct Native(MemoryBudget);
struct Backend{shape:VideoShape,budget:MemoryBudget,pending:Option<Frame>,end:bool}
impl CodecBackend<Packet,Frame> for Backend{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.end{return Err(state())}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let t=p.pts().ok_or_else(bad)?;if t.base()!=clock()||p.dts()!=Some(t)||p.duration()!=Some(Timestamp::new(1,clock()))||!p.flags().key||p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(bad())}
  let raw=decode(self.shape,p.payload().as_slice())?;let bytes=SharedBytes::copy_from_slice(&self.budget,&raw)?;
  self.pending=Some(canonical_frame(self.shape,"fraps",p.stream(),p.epoch(),p.pts(),p.duration(),bytes)?);Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.pending=None;self.end=false;Ok(())}
}
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=config(c).ok_or_else(bad)?;Ok(Box::new(Backend{shape:s,budget:self.0.clone(),pending:None,end:false}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ID.into(),"fraps".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())}
fn cfg(s:VideoShape,profile:&str,d:Direction)->Result<OpenConfig>{OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"fraps",StreamOptions{time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:None}),coding:CodingHints{profile:Some(ProfileId::Named(profile.into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)}
fn packet(b:&MemoryBudget,p:&[u8],epoch:u64,key:bool)->Result<Packet>{let t=Some(Timestamp::new(-7,clock()));Packet::new(StreamId(0),Epoch(epoch),SharedBytes::copy_from_slice(b,p)?,PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())}
pub fn fixture(s:VideoShape,p:&[u8])->Result<Vec<u8>>{
 let budget=MemoryBudget::new(96*1024*1024);let cat=crate::catalog(&budget)?;let config=cfg(s,PROFILE,Direction::Decode)?;let sel=cat.select(&config)?;
 if sel.capability().id()!=ID||cat.select(&cfg(s,"bad",Direction::Decode)?).is_ok()||cat.select(&cfg(s,PROFILE,Direction::Encode)?).is_ok(){return Err(state())}
 let Instance::Decode(mut dec)=sel.open()?.instance else{return Err(state())};
 if !matches!(dec.push(packet(&budget,p,0,true)?).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state())}
 dec.finish()?;let PullOutcome::Item(f)=dec.pull()?else{return Err(state())};if f.pts()!=Some(Timestamp::new(-7,clock()))||f.duration()!=Some(Timestamp::new(1,clock())){return Err(state())}
 fm_core::stream_contract::validate_frame_against_stream(config.stream(),&f)?;
 let Frame::Video(v)=f else{return Err(state())};let out=copy_tight(&v,s)?;
 if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state())}dec.reset(Epoch(1))?;
 if dec.push(packet(&budget,p,1,false)?).is_ok(){return Err(state())}Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn equal_frequency_codes(){let mut p=Vec::new();for _ in 0..256{p.extend_from_slice(&1u32.to_le_bytes())}p.extend_from_slice(&[3,2,1,0]);assert_eq!(plane(&p,2,2,0).unwrap(),[0,1,2,4]);}}
