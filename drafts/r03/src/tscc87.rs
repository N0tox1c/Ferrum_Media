//! Native TechSmith Screen Capture Codec (TSCC1), authored independently
//! from public RLE wire semantics and RFC1950/1951. 24-bit BGR and 32-bit
//! BGRX member profiles; canonical BGR24 output. One complete zlib member
//! per picture, scanline runs/literals, EOL/EOP and relative delta skips.
//! Bounded decoder requires initialized complete key picture; encoder emits
//! deterministic key refreshes and temporal skip/literal/repeat RLE.
//! Wave88 adds RGB555LE and fixed BGR0 palette8 profiles, including exact
//! encoding restricted to representable BGR24 colors. No live palette changes,
//! damaged-packet-as-empty concealment or container I/O.
//! https://ffmpeg.org/doxygen/trunk/tscc_8c_source.html
//! https://ffmpeg.org/doxygen/trunk/msrledec_8c_source.html
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,DecodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend,DecodeBackend};
const MAX_PACKET:usize=16*1024*1024;
const MAX_FRAMES:usize=32;
const GOP:usize=8;
#[derive(Clone,Copy)]
enum Mode{Bgr24,Bgrx32,Rgb555,Palette8}
impl Mode{
 fn bpp(self)->usize{match self{Self::Bgr24=>3,Self::Bgrx32=>4,Self::Rgb555=>2,Self::Palette8=>1}}
 fn name(self)->&'static str{match self{Self::Bgr24=>"bgr24-temporal",Self::Bgrx32=>"bgrx32-temporal",Self::Rgb555=>"rgb555-temporal",Self::Palette8=>"palette8-temporal"}}
 fn parse(s:&str)->Option<Self>{match s{"bgr24-temporal"=>Some(Self::Bgr24),"bgrx32-temporal"=>Some(Self::Bgrx32),"rgb555-temporal"=>Some(Self::Rgb555),"palette8-temporal"=>Some(Self::Palette8),_=>None}}
 fn id(self,d:Direction)->String{format!("native.tscc.{}.{}",self.name(),if d==Direction::Decode{"decode"}else{"encode"})}
}
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn supported(s:VideoShape)->bool{s.format==PixelId::Bgr24&&(1..=1920).contains(&s.width)&&(1..=1080).contains(&s.height)&&s.bytes().is_ok()}
fn config(c:&OpenConfig,d:Direction,mode:Mode)->Option<(VideoShape,TimeBase,Vec<u8>)>{
 let s=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="tscc"||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let clock=s.time_base()?;let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||!matches!(&p.coding.profile,Some(ProfileId::Named(x)) if x==mode.name()){return None}
 let MediaParams::Video(v)=&p.media else{return None};let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
 if !supported(shape)||!(1..=60).any(|fps|TimeBase::new(1,fps).ok()==Some(clock)&&FrameRate::new(fps,1).ok()==v.nominal_fps){return None}let palette=match mode{
  Mode::Palette8=>{let ex=s.extradata()?.as_slice();if ex.len()!=1024||ex.chunks_exact(4).any(|p|p[3]!=0){return None}ex.to_vec()},
  _=>{if s.extradata().is_some(){return None}Vec::new()}
 };Some((shape,clock,palette))
}
fn take<'a>(b:&mut &'a[u8],n:usize)->Result<&'a[u8]>{let v=b.get(..n).ok_or_else(||bad("TSCC truncated RLE command"))?;*b=&b[n..];Ok(v)}
fn plain_cap(s:VideoShape,m:Mode)->usize{(m.bpp()+3)*s.width as usize*s.height as usize+2*s.height as usize+2}
fn expand5(x:u8)->u8{(x<<3)|(x>>2)}
fn unpack_pixel(m:Mode,palette:&[u8],p:&[u8],d:&mut [u8]){
 match m{
  Mode::Bgr24|Mode::Bgrx32=>d.copy_from_slice(&p[..3]),
  Mode::Rgb555=>{let v=u16::from_le_bytes([p[0],p[1]]);for i in 0..3{d[i]=expand5(((v>>(5*i))&31)as u8)}},
  Mode::Palette8=>{let at=4*p[0]as usize;d.copy_from_slice(&palette[at..at+3])}
 }
}
fn decode(s:VideoShape,m:Mode,palette:&[u8],prior:&[u8],packet:&[u8],key:bool)->Result<Vec<u8>>{
 if !supported(s)||packet.len()>MAX_PACKET{return Err(bad("TSCC packet/shape extent"))}
 let (w,h)=(s.width as usize,s.height as usize);let bytes=s.bytes()?;let bpp=m.bpp();
 let intra=key||prior.is_empty();if !intra&&prior.len()!=bytes{return Err(state("TSCC missing reference"))}
 let plain=crate::zlib::inflate_bounded(packet,plain_cap(s,m))?;let mut b=plain.as_slice();
 let mut out=if intra{vec![0;bytes]}else{prior.to_vec()};let(mut x,mut y)=(0usize,0usize);
 loop{
  let n=usize::from(take(&mut b,1)?[0]);
  if n==0{
   let v=usize::from(take(&mut b,1)?[0]);
   match v{
    0=>{if y>=h||intra&&x!=w{return Err(bad("TSCC incomplete key row or EOL past frame"))}x=0;y+=1;}
    1=>{if !b.is_empty()||intra&&!(y==h&&x==0||y==h-1&&x==w){return Err(bad("TSCC invalid EOP/key coverage"))}return Ok(out);}
    2=>{let q=take(&mut b,2)?;let(dx,dy)=(q[0]as usize,q[1]as usize);
     if intra||dx==0&&dy==0||x+dx>=w||y+dy>=h{return Err(bad("TSCC invalid delta skip"))}x+=dx;y+=dy;
    }
    _=>{if y>=h||x+v>w{return Err(bad("TSCC literal crosses row"))}let src=take(&mut b,v*bpp)?;let at=3*((h-1-y)*w+x);for(d,p)in out[at..at+3*v].chunks_exact_mut(3).zip(src.chunks_exact(bpp)){unpack_pixel(m,palette,p,d)}if matches!(m,Mode::Palette8)&&v%2!=0{take(&mut b,1)?;}x+=v;}
   }
  }else{
   if y>=h||x+n>w{return Err(bad("TSCC repeat crosses row"))}
   let p=take(&mut b,bpp)?;let at=3*((h-1-y)*w+x);for d in out[at..at+3*n].chunks_exact_mut(3){unpack_pixel(m,palette,p,d)}x+=n;
  }
 }
}
fn emit_pixel(out:&mut Vec<u8>,p:&[u8],m:Mode,index:&std::collections::HashMap<[u8;3],u8>)->Result<()>{
 match m{
  Mode::Bgr24|Mode::Bgrx32=>{out.extend_from_slice(p);if m.bpp()==4{out.push(0)}},
  Mode::Rgb555=>{let mut v=0u16;for i in 0..3{let n=p[i]>>3;if expand5(n)!=p[i]{return Err(no("TSCC RGB555 requires representable colors"))}v|=u16::from(n)<<(5*i)}out.extend_from_slice(&v.to_le_bytes())},
  Mode::Palette8=>{let key:[u8;3]=p.try_into().unwrap();out.push(*index.get(&key).ok_or_else(||no("TSCC color absent from fixed palette"))?)}
 }Ok(())
}
fn encode(s:VideoShape,m:Mode,palette:&[u8],raw:&[u8],prior:&[u8],key:bool)->Result<Vec<u8>>{
 if !supported(s)||raw.len()!=s.bytes()?||!key&&prior.len()!=raw.len(){return Err(bad("TSCC encode raw/reference extent"))}
 let mut index=std::collections::HashMap::new();
 if matches!(m,Mode::Palette8){for(i,p)in palette.chunks_exact(4).enumerate(){index.entry([p[0],p[1],p[2]]).or_insert(i as u8);}}
 // An unchanged temporal picture is the complete EOP-only member.
 if !key&&raw==prior{return crate::zlib::encode(&[0,1])}
 let(w,h)=(s.width as usize,s.height as usize);let mut out=Vec::new();out.try_reserve_exact(plain_cap(s,m)).map_err(|_|cap("TSCC RLE allocation"))?;
 for y in (0..h).rev(){
  let row=&raw[3*y*w..3*(y+1)*w];let old=if key{&[][..]}else{&prior[3*y*w..3*(y+1)*w]};
  let px=|x:usize|&row[3*x..3*x+3];let unchanged=|x:usize|!key&&px(x)==&old[3*x..3*x+3];
  let mut x=0;
  while x<w{
   if unchanged(x){
    let n=(x..w).take_while(|&i|unchanged(i)).count();
    if x+n==w{break}let mut left=n;while left>0{let k=left.min(255);out.extend([0,2,k as u8,0]);left-=k}x+=n;continue
   }
   let run=(x..w).take(255).take_while(|&i|!unchanged(i)&&px(i)==px(x)).count();
   if run>=2{out.push(run as u8);emit_pixel(&mut out,px(x),m,&index)?;x+=run;continue}
   let mut n=1;
   while x+n<w&&n<255&&!unchanged(x+n){if x+n+1<w&&!unchanged(x+n+1)&&px(x+n)==px(x+n+1){break}n+=1;}
   if n>=3{out.extend([0,n as u8]);for i in x..x+n{emit_pixel(&mut out,px(i),m,&index)?}if matches!(m,Mode::Palette8)&&n%2!=0{out.push(0)}x+=n;}
   else{for i in x..x+n{out.push(1);emit_pixel(&mut out,px(i),m,&index)?}x+=n}
  }
  out.extend([0,0]);
 }
 out.extend([0,1]);if out.len()>plain_cap(s,m){return Err(cap("TSCC RLE output limit"))}
 let packet=crate::zlib::encode(&out)?;if packet.len()>MAX_PACKET{return Err(cap("TSCC encoded packet limit"))}Ok(packet)
}
struct Life<O>{pending:Option<O>,end:bool,count:usize,next:Option<(StreamId,Epoch,i64)>}
impl<O> Life<O>{fn new()->Self{Self{pending:None,end:false,count:0,next:None}}
 fn ready(&self)->Result<bool>{if self.end{return Err(state("TSCC ended"))}Ok(self.pending.is_none())}
 fn time(&self,clock:TimeBase,s:StreamId,e:Epoch,t:Option<Timestamp>,d:Option<Timestamp>)->Result<(StreamId,Epoch,i64)>{
  if self.count>=MAX_FRAMES{return Err(cap("TSCC sequence frame cap"))}let t=t.ok_or_else(||bad("TSCC PTS required"))?;
  if t.base()!=clock||d!=Some(Timestamp::new(1,clock))||self.next.is_some_and(|x|x!=(s,e,t.ticks())){return Err(bad("TSCC discontinuous timestamps"))}
  Ok((s,e,t.ticks().checked_add(1).ok_or_else(||bad("TSCC timestamp overflow"))?))
 }
 fn commit(&mut self,v:O,next:(StreamId,Epoch,i64)){self.pending=Some(v);self.next=Some(next);self.count+=1}
 fn pull(&mut self)->Result<PullOutcome<O>>{Ok(match self.pending.take(){Some(v)=>PullOutcome::Item(v),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
}
struct D{shape:VideoShape,mode:Mode,clock:TimeBase,budget:MemoryBudget,prior:Vec<u8>,palette:Vec<u8>,life:Life<Frame>}
impl CodecBackend<Packet,Frame> for D{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if !self.life.ready()?{return Ok(SubmitStatus::NeedOutput)}
  if p.flags().corrupt||p.flags().discard||p.dts()!=p.pts()||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("TSCC flags/metadata unsupported"))}
  let id=self.life.time(self.clock,p.stream(),p.epoch(),p.pts(),p.duration())?;
  if self.shape.bytes()?>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("TSCC frame quota"))}
  let raw=decode(self.shape,self.mode,&self.palette,&self.prior,p.payload().as_slice(),p.flags().key)?;
  let f=canonical_frame(self.shape,"tscc",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&raw)?)?;
  self.prior=raw;self.life.commit(f,id);Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{self.life.pull()}fn finish(&mut self)->Result<()>{self.life.finish()}fn discard(&mut self,_:Epoch)->Result<()>{self.life=Life::new();self.prior.clear();Ok(())}
}
struct E{shape:VideoShape,mode:Mode,clock:TimeBase,budget:MemoryBudget,prior:Vec<u8>,palette:Vec<u8>,life:Life<Packet>}
impl CodecBackend<Frame,Packet> for E{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if !self.life.ready()?{return Ok(SubmitStatus::NeedOutput)}let Frame::Video(v)=f else{return Err(no("TSCC CPU video frame"))};
  if v.presentation().is_some()||v.desc().color!=crate::video::color_for("tscc")||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("TSCC frame annotations"))}
  let id=self.life.time(self.clock,f.stream(),f.epoch(),f.pts(),f.duration())?;let key=self.life.count%GOP==0;
  let raw=copy_tight(v,self.shape)?;let b=encode(self.shape,self.mode,&self.palette,&raw,&self.prior,key)?;
  let p=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&b)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
  self.prior=raw;self.life.commit(p,id);Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{self.life.pull()}fn finish(&mut self)->Result<()>{self.life.finish()}fn discard(&mut self,_:Epoch)->Result<()>{self.life=Life::new();self.prior.clear();Ok(())}
}
struct Native(MemoryBudget,Mode);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Decode,self.1).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let(s,clock,palette)=config(c,Direction::Decode,self.1).ok_or_else(||no("TSCC decode config"))?;Ok(Box::new(D{shape:s,mode:self.1,clock,budget:self.0.clone(),prior:Vec::new(),palette,life:Life::new()}))}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config(c,Direction::Encode,self.1).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let(s,clock,palette)=config(c,Direction::Encode,self.1).ok_or_else(||no("TSCC encode config"))?;Ok(Box::new(E{shape:s,mode:self.1,clock,budget:self.0.clone(),prior:Vec::new(),palette,life:Life::new()}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for mode in [Mode::Bgr24,Mode::Bgrx32,Mode::Rgb555,Mode::Palette8]{for(d,op,f)in[(Direction::Encode,Operation::Encode,Factory::Encode(Box::new(Native(budget.clone(),mode)))),(Direction::Decode,Operation::Decode,Factory::Decode(Box::new(Native(budget.clone(),mode))))]{b.register(Capability::new(mode.id(d),"tscc".into(),vec![],MediaKind::Video,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,f)?}}Ok(())}
/// Decoder input / encoder output record: flags byte (0 delta, 1 key),
/// little-endian u32 member length then exact wire member. For palette8,
/// both encoder and decoder fixture inputs begin with 1024 BGR0 palette bytes;
/// encoder output records do not repeat this stream extradata.
pub fn fixture(enc:bool,profile:&str,w:u32,h:u32,fps:u32,n:usize,mut b:&[u8])->Result<Vec<u8>>{
 use fm_core::params::{CodecParams,CodedSize,VideoParams,CodingHints};use fm_core::provider::{BackendPolicy,Instance};use fm_core::stream::StreamOptions;use fm_core::codec::{Encoder,Decoder,PushOutcome};
 let s=VideoShape{width:w,height:h,format:PixelId::Bgr24};
 let mode=Mode::parse(profile).ok_or_else(||no("TSCC fixture profile"))?;
 if !supported(s)||!(1..=60).contains(&fps)||!(1..=MAX_FRAMES).contains(&n)||s.bytes()?.checked_mul(n).is_none_or(|x|x>64*1024*1024){return Err(no("TSCC fixture geometry/count/rate"))}
 let budget=MemoryBudget::new(32*1024*1024);let d=if enc{Direction::Encode}else{Direction::Decode};let clock=TimeBase::new(1,fps)?;
 let extra=if matches!(mode,Mode::Palette8){Some(SharedBytes::copy_from_slice(&budget,take(&mut b,1024)?)?)}else{None};
 let c=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"tscc",StreamOptions{time_base:Some(clock),extradata:extra,params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(fps,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(mode.name().into())),..Default::default()}}),..Default::default()})?,d,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let sel=cat.select(&c)?;if sel.capability().id()!=mode.id(d){return Err(state("wrong TSCC provider"))}
 let dur=Some(Timestamp::new(1,clock));let mut out=Vec::new();
 match sel.open()?.instance{
  Instance::Encode(mut e) if enc=>{let size=s.bytes()?;if b.len()!=size*n{return Err(bad("TSCC fixture raw count"))}
   for(i,b)in b.chunks_exact(size).enumerate(){let t=Some(Timestamp::new(i as i64-3,clock));let f=canonical_frame(s,"tscc",StreamId(0),Epoch(0),t,dur,SharedBytes::copy_from_slice(&budget,b)?)?;
    if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("TSCC fixture E blocked"))}let PullOutcome::Item(p)=e.pull()? else{return Err(state("TSCC missing encoded packet"))};if p.pts()!=t||p.duration()!=dur||p.dts()!=t||p.flags().key!=(i%GOP==0){return Err(state("TSCC packet contract"))}let b=p.payload().as_slice();out.push(u8::from(p.flags().key));out.extend_from_slice(&(b.len()as u32).to_le_bytes());out.extend_from_slice(b);
   }e.finish()?;if !matches!(e.pull()?,PullOutcome::Eof){return Err(state("TSCC encode drain"))}},
  Instance::Decode(mut d) if !enc=>{for i in 0..n{let key=match take(&mut b,1)?[0]{0=>false,1=>true,_=>return Err(bad("TSCC fixture key flag"))};let len=u32::from_le_bytes(take(&mut b,4)?.try_into().unwrap())as usize;if len==0||len>MAX_PACKET{return Err(bad("TSCC fixture packet extent"))}let data=take(&mut b,len)?;let t=Some(Timestamp::new(i as i64-3,clock));let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:t,dts:t,duration:dur,flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
   if !matches!(d.push(p).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("TSCC fixture D blocked"))}let PullOutcome::Item(f)=d.pull()?else{return Err(state("TSCC fixture no frame"))};if f.pts()!=t||f.duration()!=dur{return Err(state("TSCC frame contract"))}let Frame::Video(v)=f else{return Err(state("TSCC frame type"))};out.extend(copy_tight(&v,s)?);
  }if !b.is_empty(){return Err(bad("TSCC fixture trailing input"))}d.finish()?;if !matches!(d.pull()?,PullOutcome::Eof){return Err(state("TSCC decode drain"))}},_=>return Err(state("TSCC fixture direction"))
 }Ok(out)
}
#[test]
fn key_delta_and_rollback(){
 let s=VideoShape{width:7,height:5,format:PixelId::Bgr24};
 let palette:Vec<u8>=(0..=255u8).flat_map(|x|[x,x,x,0]).collect();
 for m in [Mode::Bgr24,Mode::Bgrx32,Mode::Rgb555,Mode::Palette8]{
 let mut raw=[8,8,8].repeat(35);let key=encode(s,m,&palette,&raw,&[],true).unwrap();let prior=decode(s,m,&palette,&[],&key,true).unwrap();assert_eq!(prior,raw);
 raw[15..18].copy_from_slice(&[66,66,66]);let delta=encode(s,m,&palette,&raw,&prior,false).unwrap();assert_eq!(decode(s,m,&palette,&prior,&delta,false).unwrap(),raw);
 assert!(decode(s,m,&palette,&prior,&delta[..delta.len()-1],false).is_err());assert!(decode(s,m,&palette,&[],&delta,true).is_err());
 if matches!(m,Mode::Rgb555){raw[0]=1;assert!(encode(s,m,&palette,&raw,&[],true).is_err())}
 }
}
