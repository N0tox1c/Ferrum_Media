//! Native UtVideo 8-bit YUV420/422/444 multislice and RGB/RGBA single/multislice left prediction.
//! Independent frame-local Huffman coding; no other slice counts,
//! interlace, other prediction modes or container claim.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
const PROFILE:&str="left-yuv-rgb-multislice8-progressive";
const DEC:&str="native.utvideo.left-yuv-rgb-multislice8.decode";
const ENC:&str="native.utvideo.left-yuv-rgb-multislice8.encode";
const MAX_PACKET:usize=1156+16*512*288;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn supported(s:VideoShape)->bool{matches!(s.format,PixelId::Yuv420p8|PixelId::Yuv422p8|PixelId::Yuv444p8|PixelId::Rgb24|PixelId::Rgba8)&&(2..=512).contains(&s.width)&&(2..=288).contains(&s.height)&&s.width%2==0&&s.height%2==0}
use crate::huffyuv43::Reader;
use crate::utvideo49::{table,get,lengths};
use fm_core::frame::{ColorInfo,ColorRange,Matrix,Primaries,Transfer};
fn rgb(f:PixelId)->bool{matches!(f,PixelId::Rgb24|PixelId::Rgba8)}
fn color(f:PixelId)->ColorInfo{if rgb(f){ColorInfo{matrix:Matrix::Rgb,range:ColorRange::Full,primaries:Primaries::Unspecified,transfer:Transfer::Unspecified}}else{crate::video::color_for("utvideo")}}
fn slice_valid(s:VideoShape,ns:usize)->bool{
 let max=if s.format==PixelId::Yuv420p8{s.height as usize/2}else{s.height as usize};
 ns>=if rgb(s.format){1}else{2}&&ns<=4&&ns<=max
}
fn extra(s:VideoShape,ns:usize)->[u8;16]{
 let mut e=[0xf0,0,0,1,0,0,0,0,4,0,0,0,1,0,0,(ns-1)as u8];
 e[4..8].copy_from_slice(match s.format{PixelId::Yuv420p8=>b"YV12",PixelId::Yuv422p8=>b"YUY2",PixelId::Yuv444p8=>b"YV24",PixelId::Rgb24=>&[0,0,1,0x18],_=>&[0,0,2,0x18]});e
}
fn config(c:&OpenConfig,d:Direction)->Option<(VideoShape,usize)>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="utvideo"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
 let e=s.extradata()?.as_slice();let ns=usize::from(*e.get(15)?)+1;
 if !supported(shape)||!slice_valid(shape,ns)||e!=extra(shape,ns){return None}Some((shape,ns))
}
fn planes(s:VideoShape)->Vec<(usize,usize,usize)>{
 let (w,h)=(s.width as usize,s.height as usize);
 match s.format{PixelId::Yuv420p8=>vec![(w,h,2),(w/2,h/2,1),(w/2,h/2,1)],PixelId::Yuv422p8=>vec![(w,h,1),(w/2,h,1),(w/2,h,1)],PixelId::Rgba8=>vec![(w,h,1);4],_=>vec![(w,h,1);3]}
}
fn edge(w:usize,h:usize,align:usize,i:usize,ns:usize)->usize{(h/align*i/ns)*align*w}
fn decode(s:VideoShape,ns:usize,b:&[u8])->Result<Vec<u8>>{
 if !supported(s)||!slice_valid(s,ns)||b.len()>MAX_PACKET||b.len()<4||b.get(b.len()-4..)!=Some(&[0,1,0,0]){return Err(no("UtVideo bounded left frame"))}
 let end=b.len()-4;let mut pos=0;let mut raw=Vec::with_capacity(s.bytes()?);
 for (w,h,align) in planes(s){
  if pos+256+4*ns>end{return Err(bad("UtVideo truncated table"))}
  let t=table(&b[pos..pos+256])?;pos+=256;let offsets=b[pos..pos+4*ns].chunks_exact(4).map(|d|u32::from_le_bytes(d.try_into().unwrap())as usize).collect::<Vec<_>>();pos+=4*ns;
  let mut prev_end=0;
  for (i,&offset) in offsets.iter().enumerate(){let n=edge(w,h,align,i+1,ns)-edge(w,h,align,i,ns);
   let Some(len)=offset.checked_sub(prev_end)else{return Err(bad("UtVideo descending slice offset"))};
   if len%4!=0||offset>end-pos||len>4*n{return Err(bad("UtVideo slice extent"))}
   let mut r=Reader{b:&b[pos+prev_end..pos+offset],at:0};prev_end=offset;let mut prev=128u8;
   for _ in 0..n{prev=prev.wrapping_add(get(&mut r,&t)?);raw.push(prev)}
   let rem=r.b.len()*8-r.at;if rem>=32{return Err(bad("UtVideo extra entropy words"))}for _ in 0..rem{if r.bit()?!=0{return Err(bad("UtVideo nonzero tail padding"))}}
  }
  pos+=prev_end;
 }
 if pos!=end{return Err(bad("UtVideo trailing packet data"))}
 if !rgb(s.format){return Ok(raw)}
 let n=s.width as usize*s.height as usize;let mut packed=Vec::with_capacity(raw.len());
 for i in 0..n{let g=raw[i];packed.extend_from_slice(&[raw[2*n+i].wrapping_add(g).wrapping_sub(128),g,raw[n+i].wrapping_add(g).wrapping_sub(128)]);if s.format==PixelId::Rgba8{packed.push(raw[3*n+i])}}
 Ok(packed)
}
fn encode(s:VideoShape,ns:usize,b:&[u8])->Result<Vec<u8>>{
 if !supported(s)||!slice_valid(s,ns)||b.len()!=s.bytes()?{return Err(bad("UtVideo input extent"))}
 let planar;
 let b=if rgb(s.format){let n=s.width as usize*s.height as usize;let channels=if s.format==PixelId::Rgba8{4}else{3};let mut raw=vec![0;b.len()];
  for (i,p) in b.chunks_exact(channels).enumerate(){let g=p[1];raw[i]=g;raw[n+i]=p[2].wrapping_sub(g).wrapping_add(128);raw[2*n+i]=p[0].wrapping_sub(g).wrapping_add(128);if channels==4{raw[3*n+i]=p[3]}}
  planar=raw;&planar[..]
 }else{b};
 let mut result=Vec::new();let mut at=0;
 for(w,h,align)in planes(s){let n=w*h;let mut residuals=Vec::with_capacity(n);
  for i in 0..ns{let mut prev=128u8;for &v in &b[at+edge(w,h,align,i,ns)..at+edge(w,h,align,i+1,ns)]{residuals.push(v.wrapping_sub(prev));prev=v}}at+=n;
  let lens=lengths(&residuals);let t=table(&lens)?;let mut data=Vec::new();result.extend_from_slice(&lens);
  for i in 0..ns{let(mut word,mut used)=(0u32,0u8);
   for &x in &residuals[edge(w,h,align,i,ns)..edge(w,h,align,i+1,ns)]{let(len,code)=t.codes[x as usize];for i in (0..len).rev(){word|=((code>>i)&1)<<(31-used);used+=1;if used==32{data.extend_from_slice(&word.to_le_bytes());word=0;used=0}}}
   if used!=0{data.extend_from_slice(&word.to_le_bytes())}result.extend_from_slice(&(data.len()as u32).to_le_bytes());
  }
  result.extend_from_slice(&data);
 }
 result.extend_from_slice(&[0,1,0,0]);if result.len()>MAX_PACKET{return Err(cap("UtVideo coded cap"))}Ok(result)
}
struct Slot<O,F>{pending:Option<O>,end:bool,map:F}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F>{
 fn submit(&mut self,i:&I)->Result<SubmitStatus>{if self.end{return Err(state("UtVideo sealed"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}self.pending=Some((self.map)(i)?);Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<O>>{Ok(match self.pending.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.end=false;self.pending=None;Ok(())}
}
fn timing(pts:Option<Timestamp>,duration:Option<Timestamp>)->Result<()>{
 if pts.is_none_or(|t|t.base()!=clock())||duration!=Some(Timestamp::new(1,clock())){return Err(no("UtVideo 25fps timestamps"))}Ok(())
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{
  let(s,ns)=config(c,Direction::Decode).ok_or_else(||no("UtVideo decode configuration"))?;let budget=self.0.clone();
  Ok(Box::new(Slot{pending:None,end:false,map:move|p:&Packet|{
   if p.flags().corrupt||p.flags().discard||!p.flags().key||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("UtVideo intra packet or mutable tables unsupported"))}timing(p.pts(),p.duration())?;
   if s.bytes()?>budget.limit().saturating_sub(budget.used()){return Err(cap("UtVideo decode quota"))}
   let out=decode(s,ns,p.payload().as_slice())?;
   canonical_frame(s,"utvideo",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&budget,&out)?)
  }}))
 }
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{
  let(s,ns)=config(c,Direction::Encode).ok_or_else(||no("UtVideo encode configuration"))?;let budget=self.0.clone();
  Ok(Box::new(Slot{pending:None,end:false,map:move|f:&Frame|{
   let Frame::Video(v)=f else{return Err(no("UtVideo CPU video required"))};
   if v.presentation().is_some()||v.desc().color!=color(s.format)||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("UtVideo frame annotation"))}timing(f.pts(),f.duration())?;
   let out=encode(s,ns,&copy_tight(v,s)?)?;
   Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&budget,&out)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())
  }}))
 }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for(id,op,f)in[(ENC,Operation::Encode,Factory::Encode(Box::new(Native(budget.clone())))),(DEC,Operation::Decode,Factory::Decode(Box::new(Native(budget.clone()))))]{b.register(Capability::new(id.into(),"utvideo".into(),vec![],MediaKind::Video,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,f)?}Ok(())}
pub fn fixture(enc:bool,format:PixelId,w:u32,h:u32,input:&[u8])->Result<Vec<u8>>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams,CodingHints};use fm_core::provider::{BackendPolicy,Instance};use fm_core::stream::StreamOptions;use fm_core::codec::{Encoder,Decoder,PushOutcome};
 let s=VideoShape{width:w,height:h,format};if !supported(s)||input.len()<4{return Err(no("UtVideo fixture geometry/extradata"))}let n=u32::from_le_bytes(input[..4].try_into().unwrap())as usize;if n!=16||n>input.len()-4{return Err(bad("UtVideo fixture extradata extent"))}let budget=MemoryBudget::new(4*1024*1024);let d=if enc{Direction::Encode}else{Direction::Decode};
 let c=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"utvideo",StreamOptions{time_base:Some(clock()),extradata:Some(SharedBytes::copy_from_slice(&budget,&input[4..4+n])?),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&c)?;if chosen.capability().id()!=if enc{ENC}else{DEC}{return Err(state("wrong UtVideo provider"))}
 let t=Some(Timestamp::new(-7,clock()));let dur=Some(Timestamp::new(1,clock()));let data=&input[4+n..];
 match chosen.open()?.instance{
  Instance::Encode(mut e) if enc=>{let f=canonical_frame(s,"utvideo",StreamId(0),Epoch(0),t,dur,SharedBytes::copy_from_slice(&budget,data)?)?;if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("UtVideo encode blocked"))}
   e.finish()?;let PullOutcome::Item(p)=e.pull()? else{return Err(state("UtVideo missing packet"))};if p.pts()!=t||p.dts()!=t||p.duration()!=dur||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0)||!p.flags().key||!matches!(e.pull()?,PullOutcome::Eof){return Err(state("UtVideo packet contract"))}Ok(p.payload().as_slice().to_vec())},
  Instance::Decode(mut d) if !enc=>{let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("UtVideo decode blocked"))}
   d.finish()?;let PullOutcome::Item(f)=d.pull()?else{return Err(state("UtVideo no frame"))};if f.pts()!=t||f.duration()!=dur||f.stream()!=StreamId(0)||f.epoch()!=Epoch(0)||!matches!(d.pull()?,PullOutcome::Eof){return Err(state("UtVideo frame contract"))}let Frame::Video(v)=f else{return Err(state("UtVideo frame kind"))};copy_tight(&v,s)},
  _=>Err(state("UtVideo wrong direction"))
 }
}
#[cfg(test)]mod tests{use super::*;#[test]fn rgb_and_subsampled_slices(){for format in [PixelId::Yuv420p8,PixelId::Yuv422p8,PixelId::Yuv444p8,PixelId::Rgb24,PixelId::Rgba8]{let s=VideoShape{width:8,height:10,format};for ns in [2,3,4]{let raw=(0..s.bytes().unwrap()).map(|i|(i*73+191)as u8).collect::<Vec<_>>();let p=encode(s,ns,&raw).unwrap();assert_eq!(decode(s,ns,&p).unwrap(),raw);assert!(decode(s,ns,&p[..p.len()-4]).is_err());}}}}
