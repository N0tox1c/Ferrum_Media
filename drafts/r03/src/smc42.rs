//! Native QuickTime Graphics (SMC) indexed intra blocks, RGB24 with explicit
//! immutable caller-supplied 256-entry BGR0 palette. No palette updates,
//! skip/reference, codebook wrap, MOV/AVI, or synthesized palette.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
const PROFILE:&str="smc-bgr0-palette-intra";
const DEC:&str="native.smc.palette-intra.decode";
const ENC:&str="native.smc.palette-intra.encode";
const MAX_PACKET:usize=4+17*256*256/16;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn supported(s:VideoShape)->bool{s.format==PixelId::Rgb24&&(4..=256).contains(&s.width)&&(4..=256).contains(&s.height)&&s.width%4==0&&s.height%4==0}
fn palette(b:&[u8])->Option<[[u8;3];256]>{
 if b.len()!=1024||b.chunks_exact(4).any(|p|p[3]!=0){return None}
 let mut pal=[[0;3];256];for(i,p)in b.chunks_exact(4).enumerate(){pal[i]=[p[2],p[1],p[0]]}Some(pal)
}
fn config(c:&OpenConfig,d:Direction)->Option<(VideoShape,[[u8;3];256])>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="smc"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
 if !supported(shape){return None}Some((shape,palette(s.extradata()?.as_slice())?))
}
fn decode(s:VideoShape,b:&[u8],pal:&[[u8;3];256])->Result<Vec<u8>>{
 if !supported(s)||b.len()<6||b.len()>MAX_PACKET||b[0]!=0{return Err(no("SMC intra frame header/size"))}
 let len=(usize::from(b[1])<<16)|(usize::from(b[2])<<8)|usize::from(b[3]);if len!=b.len(){return Err(bad("SMC exact chunk length"))}
 let(w,h)=(s.width as usize,s.height as usize);let total=w*h/16;let mut blocks:Vec<[u8;16]>=Vec::with_capacity(total);let mut p=4;
 let take=|p:&mut usize,n:usize|->Result<&[u8]>{let q=b.get(*p..*p+n).ok_or_else(||bad("SMC opcode payload extent"))?;*p+=n;Ok(q)};
 let mut table=[[[0u8;8];256];3];let mut used=[0usize;3];
 while p<len{
  let op=take(&mut p,1)?[0];let t=op>>4;let mut n=usize::from(op&15)+1;
  if t<8&&t%2==1{n=usize::from(take(&mut p,1)?[0])+1}
  if t==4||t==5{n*=2}
  if n>total-blocks.len(){return Err(bad("SMC block count overrun"))}
  match t{
   0|1=>return Err(no("SMC skip requires prior frame")),
   2|3=>{let v=*blocks.last().ok_or_else(||bad("SMC repeat missing predecessor"))?;for _ in 0..n{blocks.push(v)}},
   4|5=>{if blocks.len()<2{return Err(bad("SMC repeat pair missing predecessors"))}let st=blocks.len()-2;let a=blocks[st];let z=blocks[st+1];for _ in 0..n/2{blocks.push(a);blocks.push(z)}},
   6|7=>{let c=take(&mut p,1)?[0];for _ in 0..n{blocks.push([c;16])}},
   8..=13=>{
    let k=usize::from((t-8)/2);let nc=2usize<<k;
    let a=if t%2==0{let mut a=[0u8;8];a[..nc].copy_from_slice(take(&mut p,nc)?);if used[k]==256{return Err(no("SMC codebook wrap unsupported"))}table[k][used[k]]=a;used[k]+=1;a}else{let j=usize::from(take(&mut p,1)?[0]);if j>=used[k]{return Err(bad("SMC uninitialized codebook index"))}table[k][j]};
    for _ in 0..n{let v=match k{
     0=>{let bits=u16::from_be_bytes(take(&mut p,2)?.try_into().unwrap());std::array::from_fn(|j|a[((bits>>(15-j))&1)as usize])},
     1=>{let bits=u32::from_be_bytes(take(&mut p,4)?.try_into().unwrap());std::array::from_fn(|j|a[((bits>>(30-2*j))&3)as usize])},
     _=>{let z=take(&mut p,6)?;let x=u16::from_be_bytes([z[0],z[1]]);let y=u16::from_be_bytes([z[2],z[3]]);let z=u16::from_be_bytes([z[4],z[5]]);let rows=[x>>4,y>>4,z>>4,((x&15)<<8)|((y&15)<<4)|(z&15)];std::array::from_fn(|j|a[((rows[j/4]>>(9-3*(j%4)))&7)as usize])}
    };blocks.push(v)}
   },
   14=>for _ in 0..n{blocks.push(take(&mut p,16)?.try_into().unwrap())},
   _=>return Err(no("SMC unsupported opcode")),
  }
 }
 if blocks.len()!=total{return Err(bad("SMC incomplete raster"))}
 let mut out=vec![0;s.bytes()?];for(k,block)in blocks.iter().enumerate(){let x0=k%(w/4)*4;let y0=k/(w/4)*4;for(j,&c)in block.iter().enumerate(){let at=((y0+j/4)*w+x0+j%4)*3;out[at..at+3].copy_from_slice(&pal[c as usize]);}}Ok(out)
}
fn encode(s:VideoShape,b:&[u8],pal:&[[u8;3];256])->Result<Vec<u8>>{
 if !supported(s)||b.len()!=s.bytes()?{return Err(bad("SMC RGB extent"))}
 let mut index=std::collections::BTreeMap::new();for(i,c)in pal.iter().enumerate(){index.entry(*c).or_insert(i as u8);}
 let(w,h)=(s.width as usize,s.height as usize);let total=w*h/16;let mut blocks=Vec::<[u8;16]>::with_capacity(total);
 for k in 0..total{let x0=k%(w/4)*4;let y0=k/(w/4)*4;let mut q=[0u8;16];for(j,x)in q.iter_mut().enumerate(){let at=((y0+j/4)*w+x0+j%4)*3;let c=[b[at],b[at+1],b[at+2]];*x=*index.get(&c).ok_or_else(||no("SMC RGB absent from supplied palette"))?;}blocks.push(q)}
 let mut out=vec![0,0,0,0];let mut k=0;
 while k<total{let a=blocks[k];if a.iter().all(|&x|x==a[0]){let mut n=1;while n<256&&k+n<total&&blocks[k+n]==a{n+=1}if n<=16{out.push(0x60|(n-1)as u8)}else{out.extend_from_slice(&[0x70,(n-1)as u8])}out.push(a[0]);k+=n;}else{out.push(0xe0);out.extend_from_slice(&a);k+=1;}}
 if out.len()>MAX_PACKET{return Err(cap("SMC coded cap"))}let n=(out.len()as u32).to_be_bytes();out[1..4].copy_from_slice(&n[1..]);Ok(out)
}
struct Slot<O,F>{pending:Option<O>,end:bool,map:F}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F>{
 fn submit(&mut self,i:&I)->Result<SubmitStatus>{if self.end{return Err(state("SMC sealed"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}self.pending=Some((self.map)(i)?);Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<O>>{Ok(match self.pending.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.end=false;self.pending=None;Ok(())}
}
fn timing(pts:Option<Timestamp>,duration:Option<Timestamp>)->Result<()>{
 if pts.is_none_or(|t|t.base()!=clock())||duration!=Some(Timestamp::new(1,clock())){return Err(no("SMC 25fps timestamps"))}Ok(())
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{
  let(s,pal)=config(c,Direction::Decode).ok_or_else(||no("SMC decode configuration"))?;let budget=self.0.clone();
  Ok(Box::new(Slot{pending:None,end:false,map:move|p:&Packet|{
   if p.flags().corrupt||p.flags().discard||!p.flags().key||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("SMC intra packet or mutable palette unsupported"))}timing(p.pts(),p.duration())?;
   if s.bytes()?>budget.limit().saturating_sub(budget.used()){return Err(cap("SMC decode quota"))}
   let out=decode(s,p.payload().as_slice(),&pal)?;
   canonical_frame(s,"smc",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&budget,&out)?)
  }}))
 }
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{
  let(s,pal)=config(c,Direction::Encode).ok_or_else(||no("SMC encode configuration"))?;let budget=self.0.clone();
  Ok(Box::new(Slot{pending:None,end:false,map:move|f:&Frame|{
   let Frame::Video(v)=f else{return Err(no("SMC CPU video required"))};
   if v.presentation().is_some()||v.desc().color!=crate::video::color_for("smc")||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("SMC frame annotation"))}timing(f.pts(),f.duration())?;
   let out=encode(s,&copy_tight(v,s)?,&pal)?;
   Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&budget,&out)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())
  }}))
 }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for(id,op,f)in[(ENC,Operation::Encode,Factory::Encode(Box::new(Native(budget.clone())))),(DEC,Operation::Decode,Factory::Decode(Box::new(Native(budget.clone()))))]{b.register(Capability::new(id.into(),"smc".into(),vec![],MediaKind::Video,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,f)?}Ok(())}
pub fn fixture(enc:bool,w:u32,h:u32,input:&[u8])->Result<Vec<u8>>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams,CodingHints};use fm_core::provider::{BackendPolicy,Instance};use fm_core::stream::StreamOptions;use fm_core::codec::{Encoder,Decoder,PushOutcome};
 let s=VideoShape{width:w,height:h,format:PixelId::Rgb24};if !supported(s)||input.len()<1024{return Err(no("SMC fixture geometry/palette"))}let budget=MemoryBudget::new(4*1024*1024);let d=if enc{Direction::Encode}else{Direction::Decode};
 let c=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"smc",StreamOptions{time_base:Some(clock()),extradata:Some(SharedBytes::copy_from_slice(&budget,&input[..1024])?),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&c)?;if chosen.capability().id()!=if enc{ENC}else{DEC}{return Err(state("wrong SMC provider"))}
 let t=Some(Timestamp::new(-7,clock()));let dur=Some(Timestamp::new(1,clock()));let data=&input[1024..];
 match chosen.open()?.instance{
  Instance::Encode(mut e) if enc=>{let f=canonical_frame(s,"smc",StreamId(0),Epoch(0),t,dur,SharedBytes::copy_from_slice(&budget,data)?)?;if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("SMC encode blocked"))}
   e.finish()?;let PullOutcome::Item(p)=e.pull()? else{return Err(state("SMC missing packet"))};if p.pts()!=t||p.dts()!=t||p.duration()!=dur||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0)||!p.flags().key||!matches!(e.pull()?,PullOutcome::Eof){return Err(state("SMC packet contract"))}Ok(p.payload().as_slice().to_vec())},
  Instance::Decode(mut d) if !enc=>{let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("SMC decode blocked"))}
   d.finish()?;let PullOutcome::Item(f)=d.pull()?else{return Err(state("SMC no frame"))};if f.pts()!=t||f.duration()!=dur||f.stream()!=StreamId(0)||f.epoch()!=Epoch(0)||!matches!(d.pull()?,PullOutcome::Eof){return Err(state("SMC frame contract"))}let Frame::Video(v)=f else{return Err(state("SMC frame kind"))};copy_tight(&v,s)},
  _=>Err(state("SMC wrong direction"))
 }
}
#[cfg(test)]mod tests{use super::*;#[test]fn palette_repeat_and_literals(){let s=VideoShape{width:16,height:4,format:PixelId::Rgb24};let mut pal=[[0;3];256];pal[1]=[255,0,0];pal[2]=[0,255,0];let b=[0,0,0,9,0x60,1,0x60,2,0x40];let raw=decode(s,&b,&pal).unwrap();assert_eq!(&raw[..6],&[255,0,0,255,0,0]);assert_eq!(&raw[12..15],&[0,255,0]);assert_eq!(decode(s,&encode(s,&raw,&pal).unwrap(),&pal).unwrap(),raw);assert!(decode(s,&b[..8],&pal).is_err());assert!(decode(s,&[0,0,0,6,0x90,0],&pal).is_err())}}
