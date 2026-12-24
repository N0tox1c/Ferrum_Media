//! Native HuffYUV v2 progressive YUV422P8 left prediction with explicit
//! caller-supplied per-stream length tables. No proprietary fallback tables,
//! gradient/median/interlace, FFVHuff, adaptive tables or container claim.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
const PROFILE:&str="v2-left-yuv422p-progressive";
const DEC:&str="native.huffyuv.v2-left-yuv422p.decode";
const ENC:&str="native.huffyuv.v2-left-yuv422p.encode";
const MAX_PACKET:usize=4+4*512*288;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn supported(s:VideoShape)->bool{s.format==PixelId::Yuv422p8&&(2..=512).contains(&s.width)&&(1..=288).contains(&s.height)&&s.width%2==0}
// V2 length-table stream metadata: all 256 symbols, reverse canonical ordering
// (longest lengths first, ascending symbol order for equal lengths).
#[derive(Clone,Copy)]
pub(crate) struct Table{first:[u32;17],count:[u16;17],offset:[usize;17],symbols:[u8;256],codes:[(u8,u16);256]}
#[derive(Clone,Copy)]
pub(crate) struct Tables(pub(crate) [Table;3]);
fn table(extra:&[u8],p:&mut usize)->Option<Table>{
 let mut lens=[0u8;256];let mut k=0;
 while k<256{
  let b=*extra.get(*p)?;*p+=1;let ln=b&31;let mut n=usize::from(b>>5);
  if n==0{n=usize::from(*extra.get(*p)?);*p+=1}
  if !(1..=16).contains(&ln)||n==0||n>256-k{return None}lens[k..k+n].fill(ln);k+=n;
 }
 let mut t=Table{first:[0;17],count:[0;17],offset:[0;17],symbols:[0;256],codes:[(0,0);256]};
 let(mut code,mut at)=(0u32,0usize);
 for ln in (1..=16).rev(){
  t.first[ln]=code;t.offset[ln]=at;
  for i in 0..256{if lens[i]as usize==ln{
   if code>=(1u32<<ln){return None}t.symbols[at]=i as u8;at+=1;t.count[ln]+=1;
   t.codes[i]=(ln as u8,code as u16);code+=1;
  }}
  if code%2!=0{return None}code/=2;
 }
 if at!=256||code!=1{return None}Some(t)
}
fn parse(extra:&[u8])->Option<Tables>{if extra.get(..4)!=Some(&[0,16,0x20,0][..]){return None}parse_tables(extra)}
pub(crate) fn parse_tables(extra:&[u8])->Option<Tables>{
 if !(10..=1540).contains(&extra.len()){return None}
 let mut p=4;let x=Tables([table(extra,&mut p)?,table(extra,&mut p)?,table(extra,&mut p)?]);(p==extra.len()).then_some(x)
}
fn config(c:&OpenConfig,d:Direction)->Option<(VideoShape,Tables)>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="huffyuv"||s.time_base()!=Some(clock())||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==PROFILE){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
 if !supported(shape){return None}Some((shape,parse(s.extradata()?.as_slice())?))
}
pub(crate) struct Reader<'a>{pub(crate) b:&'a[u8],pub(crate) at:usize}
impl Reader<'_>{
 pub(crate) fn bit(&mut self)->Result<u32>{
  let p=self.at;if p>=self.b.len()*8{return Err(bad("HuffYUV truncated entropy"))}self.at+=1;
  let byte=p/8;let j=(byte&!3)+3-(byte&3);Ok(u32::from((self.b[j]>>(7-(p&7)))&1))
 }
 pub(crate) fn get(&mut self,t:&Table)->Result<u8>{
  let mut code=0;for len in 1..=16{code=code*2+self.bit()?;if let Some(i)=code.checked_sub(t.first[len]){if i<u32::from(t.count[len]){return Ok(t.symbols[t.offset[len]+i as usize])}}}Err(bad("HuffYUV invalid code"))
 }
}
fn decode(s:VideoShape,b:&[u8],ts:&Tables)->Result<Vec<u8>>{
 if !supported(s)||b.len()<4||b.len()%4!=0||b.len()>MAX_PACKET{return Err(no("HuffYUV bounded progressive packet"))}
 let n=s.width as usize*s.height as usize;let mut raw=vec![0;s.bytes()?];raw[0]=b[0];raw[1]=b[2];raw[n]=b[1];raw[n+n/2]=b[3];
 let mut r=Reader{b:&b[4..],at:0};
 for i in 1..n/2{let y=2*i;let u=n+i;let v=n+n/2+i;raw[y]=raw[y-1].wrapping_add(r.get(&ts.0[0])?);raw[u]=raw[u-1].wrapping_add(r.get(&ts.0[1])?);raw[y+1]=raw[y].wrapping_add(r.get(&ts.0[0])?);raw[v]=raw[v-1].wrapping_add(r.get(&ts.0[2])?);}
 let rem=r.b.len()*8-r.at;if rem>=32{return Err(bad("HuffYUV extra entropy words"))}for _ in 0..rem{if r.bit()?!=0{return Err(bad("HuffYUV nonzero tail padding"))}}Ok(raw)
}
pub(crate) struct Writer{pub(crate) out:Vec<u8>,pub(crate) word:u32,pub(crate) at:u8}
impl Writer{
 pub(crate) fn put(&mut self,t:&Table,v:u8){let(len,code)=t.codes[v as usize];for i in (0..len).rev(){self.word|=u32::from((code>>i)&1)<<(31-self.at);self.at+=1;if self.at==32{self.out.extend_from_slice(&self.word.to_le_bytes());self.word=0;self.at=0}}}
 pub(crate) fn finish(mut self)->Vec<u8>{if self.at!=0{self.out.extend_from_slice(&self.word.to_le_bytes())}self.out}
}
fn encode(s:VideoShape,b:&[u8],ts:&Tables)->Result<Vec<u8>>{
 if !supported(s)||b.len()!=s.bytes()?{return Err(bad("HuffYUV YUV422P input extent"))}
 let n=s.width as usize*s.height as usize;let mut w=Writer{out:vec![b[0],b[n],b[1],b[n+n/2]],at:0,word:0};
 for i in 1..n/2{let y=2*i;let u=n+i;let v=n+n/2+i;w.put(&ts.0[0],b[y].wrapping_sub(b[y-1]));w.put(&ts.0[1],b[u].wrapping_sub(b[u-1]));w.put(&ts.0[0],b[y+1].wrapping_sub(b[y]));w.put(&ts.0[2],b[v].wrapping_sub(b[v-1]));}
 let out=w.finish();if out.len()>MAX_PACKET{return Err(cap("HuffYUV coded cap"))}Ok(out)
}
struct Slot<O,F>{pending:Option<O>,end:bool,map:F}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F>{
 fn submit(&mut self,i:&I)->Result<SubmitStatus>{if self.end{return Err(state("HuffYUV sealed"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}self.pending=Some((self.map)(i)?);Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<O>>{Ok(match self.pending.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.end=false;self.pending=None;Ok(())}
}
fn timing(pts:Option<Timestamp>,duration:Option<Timestamp>)->Result<()>{
 if pts.is_none_or(|t|t.base()!=clock())||duration!=Some(Timestamp::new(1,clock())){return Err(no("HuffYUV 25fps timestamps"))}Ok(())
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{
  let(s,ts)=config(c,Direction::Decode).ok_or_else(||no("HuffYUV decode configuration"))?;let budget=self.0.clone();
  Ok(Box::new(Slot{pending:None,end:false,map:move|p:&Packet|{
   if p.flags().corrupt||p.flags().discard||!p.flags().key||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("HuffYUV intra packet or mutable tables unsupported"))}timing(p.pts(),p.duration())?;
   if s.bytes()?>budget.limit().saturating_sub(budget.used()){return Err(cap("HuffYUV decode quota"))}
   let out=decode(s,p.payload().as_slice(),&ts)?;
   canonical_frame(s,"huffyuv",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&budget,&out)?)
  }}))
 }
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{
  let(s,ts)=config(c,Direction::Encode).ok_or_else(||no("HuffYUV encode configuration"))?;let budget=self.0.clone();
  Ok(Box::new(Slot{pending:None,end:false,map:move|f:&Frame|{
   let Frame::Video(v)=f else{return Err(no("HuffYUV CPU video required"))};
   if v.presentation().is_some()||v.desc().color!=crate::video::color_for("huffyuv")||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("HuffYUV frame annotation"))}timing(f.pts(),f.duration())?;
   let out=encode(s,&copy_tight(v,s)?,&ts)?;
   Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&budget,&out)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())
  }}))
 }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for(id,op,f)in[(ENC,Operation::Encode,Factory::Encode(Box::new(Native(budget.clone())))),(DEC,Operation::Decode,Factory::Decode(Box::new(Native(budget.clone()))))]{b.register(Capability::new(id.into(),"huffyuv".into(),vec![],MediaKind::Video,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,f)?}Ok(())}
pub fn fixture(enc:bool,w:u32,h:u32,input:&[u8])->Result<Vec<u8>>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams,CodingHints};use fm_core::provider::{BackendPolicy,Instance};use fm_core::stream::StreamOptions;use fm_core::codec::{Encoder,Decoder,PushOutcome};
 let s=VideoShape{width:w,height:h,format:PixelId::Yuv422p8};if !supported(s)||input.len()<4{return Err(no("HuffYUV fixture geometry/extradata"))}let n=u32::from_le_bytes(input[..4].try_into().unwrap())as usize;if n>1540||n>input.len()-4{return Err(bad("HuffYUV fixture extradata extent"))}let budget=MemoryBudget::new(4*1024*1024);let d=if enc{Direction::Encode}else{Direction::Decode};
 let c=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"huffyuv",StreamOptions{time_base:Some(clock()),extradata:Some(SharedBytes::copy_from_slice(&budget,&input[4..4+n])?),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(PROFILE.into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let chosen=cat.select(&c)?;if chosen.capability().id()!=if enc{ENC}else{DEC}{return Err(state("wrong HuffYUV provider"))}
 let t=Some(Timestamp::new(-7,clock()));let dur=Some(Timestamp::new(1,clock()));let data=&input[4+n..];
 match chosen.open()?.instance{
  Instance::Encode(mut e) if enc=>{let f=canonical_frame(s,"huffyuv",StreamId(0),Epoch(0),t,dur,SharedBytes::copy_from_slice(&budget,data)?)?;if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("HuffYUV encode blocked"))}
   e.finish()?;let PullOutcome::Item(p)=e.pull()? else{return Err(state("HuffYUV missing packet"))};if p.pts()!=t||p.dts()!=t||p.duration()!=dur||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0)||!p.flags().key||!matches!(e.pull()?,PullOutcome::Eof){return Err(state("HuffYUV packet contract"))}Ok(p.payload().as_slice().to_vec())},
  Instance::Decode(mut d) if !enc=>{let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("HuffYUV decode blocked"))}
   d.finish()?;let PullOutcome::Item(f)=d.pull()?else{return Err(state("HuffYUV no frame"))};if f.pts()!=t||f.duration()!=dur||f.stream()!=StreamId(0)||f.epoch()!=Epoch(0)||!matches!(d.pull()?,PullOutcome::Eof){return Err(state("HuffYUV frame contract"))}let Frame::Video(v)=f else{return Err(state("HuffYUV frame kind"))};copy_tight(&v,s)},
  _=>Err(state("HuffYUV wrong direction"))
 }
}
#[cfg(test)]mod tests{use super::*;#[test]fn canonical_tables_and_tail(){let s=VideoShape{width:4,height:3,format:PixelId::Yuv422p8};let mut extra=vec![0,16,0x20,0];for _ in 0..3{extra.extend_from_slice(&[8,255,0x28]);}let ts=parse(&extra).unwrap();let raw:Vec<_>=(0..s.bytes().unwrap()).map(|i|(i*73)as u8).collect();let p=encode(s,&raw,&ts).unwrap();assert_eq!(decode(s,&p,&ts).unwrap(),raw);let mut trailing=p.clone();trailing.extend_from_slice(&[0;4]);assert!(decode(s,&trailing,&ts).is_err());extra[4]=0;assert!(parse(&extra).is_none())}}
