//! Native MS RLE8, independent complete bottom-up rows. RGB24 with explicit
//! immutable caller-supplied 256-entry BGR0 palette; no palette updates, delta,
//! RLE4, AVI/BMP container claim, synthesized palette or cross-frame carry.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
const PROFILE:&str="rle8-bgr0-palette-intra";
const DEC:&str="native.msrle.rle8-intra.decode";
const ENC:&str="native.msrle.rle8-intra.encode";
const MAX_PACKET:usize=2*512*512+2*512+2;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn supported(s:VideoShape)->bool{s.format==PixelId::Rgb24&&(1..=512).contains(&s.width)&&(1..=512).contains(&s.height)}
fn palette(b:&[u8])->Option<[[u8;3];256]>{
 if b.len()!=1024||b.chunks_exact(4).any(|p|p[3]!=0){return None}
 let mut pal=[[0;3];256];for(i,p)in b.chunks_exact(4).enumerate(){pal[i]=[p[2],p[1],p[0]]}Some(pal)
}
fn config(c:&OpenConfig,d:Direction)->Option<(VideoShape,[[u8;3];256])>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="msrle"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
 if !supported(shape){return None}Some((shape,palette(s.extradata()?.as_slice())?))
}
fn decode(s:VideoShape,b:&[u8],pal:&[[u8;3];256])->Result<Vec<u8>>{
 if !supported(s)||b.len()>MAX_PACKET{return Err(no("MS RLE8 bounded shape/packet"))}
 let (w,h)=(s.width as usize,s.height as usize);let mut out=vec![0;s.bytes()?];let(mut x,mut y,mut pos)=(0usize,0usize,0usize);
 loop{
  let pair=b.get(pos..pos+2).ok_or_else(||bad("MS RLE8 missing opcode/EOB"))?;pos+=2;
  let(n,v)=(usize::from(pair[0]),usize::from(pair[1]));
  if n==0{
   match v{0=>{if x!=w||y>=h{return Err(bad("MS RLE8 incomplete row"))}x=0;y+=1;continue},
    1=>{if y!=h||x!=0||pos!=b.len(){return Err(bad("MS RLE8 exact complete frame EOB"))}return Ok(out)},
    2=>return Err(no("MS RLE8 delta requires unsupported reference state")),
    _=>{if y>=h||x+v>w{return Err(bad("MS RLE8 literal crosses row"))}
     let bytes=b.get(pos..pos+v).ok_or_else(||bad("MS RLE8 literal extent"))?;pos+=v;
     if v%2!=0{if b.get(pos)!=Some(&0){return Err(bad("MS RLE8 zero literal pad required"))}pos+=1}
     for &i in bytes{let at=((h-1-y)*w+x)*3;out[at..at+3].copy_from_slice(&pal[i as usize]);x+=1;}continue}
   }
  }
  if y>=h||x+n>w{return Err(bad("MS RLE8 run crosses row"))}
  for _ in 0..n{let at=((h-1-y)*w+x)*3;out[at..at+3].copy_from_slice(&pal[v]);x+=1}
 }
}
fn encode(s:VideoShape,b:&[u8],pal:&[[u8;3];256])->Result<Vec<u8>>{
 if !supported(s)||b.len()!=s.bytes()?{return Err(bad("MS RLE8 RGB extent"))}
 let mut index=std::collections::BTreeMap::new();for(i,c)in pal.iter().enumerate(){index.entry(*c).or_insert(i as u8);}
 let w=s.width as usize;let mut out=Vec::new();
 for row in b.chunks_exact(w*3).rev(){
  let idx:Vec<u8>=row.chunks_exact(3).map(|p|index.get(&[p[0],p[1],p[2]]).copied().ok_or_else(||no("MS RLE8 RGB absent from supplied palette"))).collect::<Result<_>>()?;
  let mut at=0;while at<w{
   let n=idx[at..].iter().take(255).take_while(|&&p|p==idx[at]).count();
   out.extend_from_slice(&[n as u8,idx[at]]);at+=n;
  }
  out.extend_from_slice(&[0,0]);
 }
 out.extend_from_slice(&[0,1]);if out.len()>MAX_PACKET{return Err(cap("MS RLE8 coded cap"))}Ok(out)
}
struct Slot<O,F>{pending:Option<O>,end:bool,map:F}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F>{
 fn submit(&mut self,i:&I)->Result<SubmitStatus>{if self.end{return Err(state("MS RLE8 sealed"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}self.pending=Some((self.map)(i)?);Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<O>>{Ok(match self.pending.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.end=false;self.pending=None;Ok(())}
}
fn timing(pts:Option<Timestamp>,duration:Option<Timestamp>)->Result<()>{
 if pts.is_none_or(|t|t.base()!=clock())||duration!=Some(Timestamp::new(1,clock())){return Err(no("MS RLE8 25fps timestamps"))}Ok(())
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{
  let(s,pal)=config(c,Direction::Decode).ok_or_else(||no("MS RLE8 decode configuration"))?;let budget=self.0.clone();
  Ok(Box::new(Slot{pending:None,end:false,map:move|p:&Packet|{
   if p.flags().corrupt||p.flags().discard||!p.flags().key||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("MS RLE8 intra packet or mutable palette unsupported"))}timing(p.pts(),p.duration())?;
   if s.bytes()?>budget.limit().saturating_sub(budget.used()){return Err(cap("MS RLE8 decode quota"))}
   let out=decode(s,p.payload().as_slice(),&pal)?;
   canonical_frame(s,"msrle",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&budget,&out)?)
  }}))
 }
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{
  let(s,pal)=config(c,Direction::Encode).ok_or_else(||no("MS RLE8 encode configuration"))?;let budget=self.0.clone();
  Ok(Box::new(Slot{pending:None,end:false,map:move|f:&Frame|{
   let Frame::Video(v)=f else{return Err(no("MS RLE8 CPU video required"))};
   if v.presentation().is_some()||v.desc().color!=crate::video::color_for("msrle")||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("MS RLE8 frame annotation"))}timing(f.pts(),f.duration())?;
   let out=encode(s,&copy_tight(v,s)?,&pal)?;
   Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&budget,&out)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())
  }}))
 }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for(id,op,f)in[(ENC,Operation::Encode,Factory::Encode(Box::new(Native(budget.clone())))),(DEC,Operation::Decode,Factory::Decode(Box::new(Native(budget.clone()))))]{b.register(Capability::new(id.into(),"msrle".into(),vec![],MediaKind::Video,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,f)?}Ok(())}
pub fn fixture(enc:bool,w:u32,h:u32,input:&[u8])->Result<Vec<u8>>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams,CodingHints};use fm_core::provider::{BackendPolicy,Instance};use fm_core::stream::StreamOptions;use fm_core::codec::{Encoder,Decoder,PushOutcome};
 let s=VideoShape{width:w,height:h,format:PixelId::Rgb24};if !supported(s)||input.len()<1024{return Err(no("MS RLE8 fixture geometry/palette"))}let budget=MemoryBudget::new(4*1024*1024);let d=if enc{Direction::Encode}else{Direction::Decode};
 let c=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"msrle",StreamOptions{time_base:Some(clock()),extradata:Some(SharedBytes::copy_from_slice(&budget,&input[..1024])?),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&c)?;if chosen.capability().id()!=if enc{ENC}else{DEC}{return Err(state("wrong MSRLE provider"))}
 let t=Some(Timestamp::new(-7,clock()));let dur=Some(Timestamp::new(1,clock()));let data=&input[1024..];
 match chosen.open()?.instance{
  Instance::Encode(mut e) if enc=>{let f=canonical_frame(s,"msrle",StreamId(0),Epoch(0),t,dur,SharedBytes::copy_from_slice(&budget,data)?)?;if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("MS RLE8 encode blocked"))}
   e.finish()?;let PullOutcome::Item(p)=e.pull()? else{return Err(state("MS RLE8 missing packet"))};if p.pts()!=t||p.dts()!=t||p.duration()!=dur||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0)||!p.flags().key||!matches!(e.pull()?,PullOutcome::Eof){return Err(state("MS RLE8 packet contract"))}Ok(p.payload().as_slice().to_vec())},
  Instance::Decode(mut d) if !enc=>{let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("MS RLE8 decode blocked"))}
   d.finish()?;let PullOutcome::Item(f)=d.pull()?else{return Err(state("MS RLE8 no frame"))};if f.pts()!=t||f.duration()!=dur||f.stream()!=StreamId(0)||f.epoch()!=Epoch(0)||!matches!(d.pull()?,PullOutcome::Eof){return Err(state("MS RLE8 frame contract"))}let Frame::Video(v)=f else{return Err(state("MS RLE8 frame kind"))};copy_tight(&v,s)},
  _=>Err(state("MS RLE8 wrong direction"))
 }
}
#[cfg(test)]mod tests{use super::*;#[test]fn literal_run_and_palette(){let s=VideoShape{width:3,height:2,format:PixelId::Rgb24};let mut pal=[[0;3];256];pal[1]=[255,0,0];pal[2]=[0,255,0];pal[3]=[0,0,255];let data=[0,3,1,2,3,0,0,0,3,2,0,0,0,1];let d=decode(s,&data,&pal).unwrap();assert_eq!(d,[0,255,0,0,255,0,0,255,0,255,0,0,0,255,0,0,0,255]);assert_eq!(decode(s,&encode(s,&d,&pal).unwrap(),&pal).unwrap(),d);assert!(decode(s,&data[..13],&pal).is_err());assert!(decode(s,&[0,2,0,1,0,1],&pal).is_err());}}
