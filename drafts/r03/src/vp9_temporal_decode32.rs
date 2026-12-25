//! VP9 Profile 0/1/2/3 fixed-geometry temporal packets with hidden ALTREF pictures and show-existing.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,DecodeFactory,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use rusty_vp9::{Vp9Decoder,Error};

pub const MAX_FRAMES:usize=32;
const MAX_PACKET:usize=512*1024;
const ID:&str="rusty_vp9.vp9.temporal.decode";
const ID10:&str="rusty_vp9.vp9.temporal10.decode";
const PROFILE10:&str="altref-temporal-10bit";
const PROFILE:&str="altref-temporal";
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
const EXTRA:[(PixelId,&str,&str,&str);5]=[
 (PixelId::Yuv422p8,"4228","rusty_vp9.vp9.temporal4228.decode","altref-temporal-4228"),
 (PixelId::Yuv444p8,"4448","rusty_vp9.vp9.temporal4448.decode","altref-temporal-4448"),
 (PixelId::Yuv422p10Le,"42210","rusty_vp9.vp9.temporal42210.decode","altref-temporal-42210"),
 (PixelId::Yuv420p12Le,"42012","rusty_vp9.vp9.temporal42012.decode","altref-temporal-42012"),
 (PixelId::Yuv444p12Le,"44412","rusty_vp9.vp9.temporal44412.decode","altref-temporal-44412")
];
fn profile_name(fmt:PixelId)->Option<&'static str>{
 match fmt{PixelId::Yuv420p8=>Some(PROFILE),PixelId::Yuv420p10Le=>Some(PROFILE10),_=>EXTRA.iter().find(|x|x.0==fmt).map(|x|x.3)}
}
fn profile(s:VideoShape)->bool{profile_name(s.format).is_some()&&(16..=320).contains(&s.width)&&(16..=240).contains(&s.height)&&s.width%2==0&&s.height%2==0}
fn shape_for(c:&OpenConfig)->Option<VideoShape>{
    let s=c.stream();
    if c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||
       s.codec_name()!="vp9"||s.time_base()!=Some(clock())||s.extradata().is_some()||s.codec_tag().is_some()||
       !s.metadata().is_empty()||!s.side_data().is_empty(){return None}
    let p=s.params()?;if p.coding.level.is_some()||p.coding.bitrate_bps.is_some(){return None}
    let MediaParams::Video(v)=&p.media else{return None};
    if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
    let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
    (profile(shape)&&matches!(&p.coding.profile,Some(ProfileId::Named(x)) if Some(x.as_str())==profile_name(shape.format))).then_some(shape)
}
struct Bits<'a>(&'a [u8],usize);
impl Bits<'_>{
 fn take(&mut self,n:usize)->Result<u32>{
  let mut v=0; for _ in 0..n{let b=self.0.get(self.1/8).ok_or_else(||bad("VP9 truncated header"))?;
  v=v*2+u32::from((b>>(7-self.1%8))&1);self.1+=1;}Ok(v)
 }
 fn geometry(&mut self,s:VideoShape)->Result<()>{if (self.take(16)?+1,self.take(16)?+1)!=(s.width,s.height){return Err(unsupported("VP9 changed geometry"))}Ok(())}
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct Tu{pub(crate) key:bool,pub(crate) hidden:usize,pub(crate) existing:bool,pub(crate) refs:u8}
/// Strict outer superframe index; validate exact coverage and each coded extent.
fn split(data:&[u8])->Result<Vec<&[u8]>>{
 if data.is_empty()||data.len()>MAX_PACKET{return Err(limit("VP9 temporal packet cap"))}
 let m=*data.last().unwrap();
 if m&0xe0!=0xc0{return Ok(vec![data])}
 let n=usize::from((m&7)+1);let mag=usize::from(((m>>3)&3)+1);let ix=2+n*mag;
 if data.len()<ix||data[data.len()-ix]!=m{return Ok(vec![data])}
 let end=data.len()-ix;let mut pos=0usize;let mut out=vec![];
 for i in 0..n{let len=(0..mag).fold(0usize,|x,j|x|(usize::from(data[end+1+i*mag+j])<<(j*8)));let next=pos.checked_add(len).filter(|x|*x<=end).ok_or_else(||bad("VP9 superframe extent"))?;
 if len==0{return Err(bad("VP9 empty superframe component"))}out.push(&data[pos..next]);pos=next;}
 if pos!=end{return Err(bad("VP9 superframe index incomplete coverage"))}Ok(out)
}
/// Explicit negotiated Profile 0/1/2/3, BT.601 limited-range, fixed geometry. Parse allocation-driving
/// fields of every hidden and shown frame before submitting the superframe.
fn frame_header(data:&[u8],s:VideoShape,refs:u8)->Result<(bool,bool,bool,u8)>{
 let mut b=Bits(data,0);if b.take(2)?!=2{return Err(bad("VP9 frame marker"))}
 let depth=crate::vp9_decode10::bit_depth(s); let extra=crate::vp9_decode10::extra_profile_bit(s); if b.take(2)?!=crate::vp9_decode10::prefix_bits(s)||(extra&&b.take(1)?!=0){return Err(unsupported("VP9 temporal negotiated profile mismatch"))}
 if b.take(1)?!=0{
  let i=b.take(3)?;if data.len()!=if extra{2}else{1}||(extra&&b.take(7)?!=0)||refs&(1<<i)==0{return Err(bad("VP9 show-existing missing ref or trailing bytes"))}return Ok((false,true,true,refs))
 }
 let key=b.take(1)?==0;let show=b.take(1)?!=0;let resilient=b.take(1)?!=0;
 let refresh=if key{
  if !show{return Err(unsupported("VP9 hidden keyframe"))}if b.take(24)?!=0x498342{return Err(bad("VP9 sync code"))}
  if depth>8&&b.take(1)?!=u32::from(depth==12){return Err(unsupported("VP9 temporal negotiated bit depth mismatch"))}
  if b.take(3)?!=1||b.take(1)?!=0{return Err(unsupported("VP9 requires BT.601 limited range"))}if crate::vp9_decode10::explicit_chroma(s)&&((b.take(1)?,b.take(1)?)!=crate::vp9_decode10::subsampling(s)||b.take(1)?!=0){return Err(unsupported("VP9 temporal chroma mismatch"))}b.geometry(s)?;255
 }else{
  if refs==0{return Err(bad("VP9 epoch requires initial keyframe"))}
  if !show&&b.take(1)?!=0{return Err(unsupported("VP9 hidden intra-only frame"))}
  if !resilient{b.take(2)?;}
  let mask=b.take(8)? as u8;if !show&&mask==0{return Err(bad("VP9 hidden frame has no refreshed reference"))}
  for _ in 0..3{let i=b.take(3)?;if refs&(1<<i)==0{return Err(bad("VP9 missing reference slot"))}b.take(1)?;}
  let mut inherited=false;for _ in 0..3{if b.take(1)?!=0{inherited=true;break}}
  if !inherited{b.geometry(s)?}mask
 };
 // Render dimensions must not signal a different geometry.
 if b.take(1)?!=0{b.geometry(s)?}
 Ok((key,show,false,refs|refresh))
}
pub(crate) fn header(data:&[u8],s:VideoShape,mut refs:u8)->Result<Tu>{
 let frames=split(data)?;let mut got=Tu{key:false,hidden:0,existing:false,refs};
 for (i,p) in frames.iter().enumerate(){let (key,show,existing,next)=frame_header(p,s,refs)?;
  if key&&frames.len()!=1{return Err(unsupported("VP9 key must be isolated"))}
  if show!=(i+1==frames.len()){return Err(unsupported("VP9 temporal packet requires one shown final frame"))}
  if show{got.key=key;got.existing=existing;}else{got.hidden+=1;}
  refs=next;
 }
 got.refs=refs;Ok(got)
}
fn payload(d:&mut Vp9Decoder,s:VideoShape,data:&[u8],pts:i64)->Result<Vec<u8>>{
 d.push(data,Some(pts)).map_err(|_|bad("VP9 packet rejected"))?;
 let f=d.next_frame().map_err(|_|bad("VP9 coded frame rejected"))?;
 if (f.width,f.height,f.bit_depth,f.subsampling_x,f.subsampling_y,f.pts)!=(s.width,s.height,crate::vp9_decode10::bit_depth(s),crate::vp9_decode10::subsampling(s).0,crate::vp9_decode10::subsampling(s).1,Some(pts))
 ||f.planes.len()!=3||f.strides.len()!=3{return Err(bad("VP9 frame layout/timing mismatch"))}
 let mut out=Vec::new();out.try_reserve_exact(s.bytes()?).map_err(|_|limit("VP9 output allocation"))?;
 for i in 0..3{let p=s.format.plane_shape(i,s.width as usize,s.height as usize)?;
 if f.strides[i]!=p.row_bytes||f.planes[i].len()!=p.tight_bytes||(crate::vp9_decode10::bit_depth(s)>8&&f.planes[i].chunks_exact(2).any(|p|p[1]>=1<<(crate::vp9_decode10::bit_depth(s)-8))){return Err(bad("VP9 plane extent"))}out.extend_from_slice(&f.planes[i]);}
 if !matches!(d.next_frame(),Err(Error::Again)){return Err(bad("VP9 extra output"))} Ok(out)
}
struct Native(MemoryBudget, PixelId);
struct Session{shape:VideoShape,budget:MemoryBudget,dec:Vp9Decoder,pending:Option<Frame>,origin:Option<(StreamId,Epoch,i64)>,sent:usize,refs:u8,ended:bool,failed:bool}
impl Session{
 fn new(shape:VideoShape,budget:MemoryBudget)->Self{Self{shape,budget,dec:Vp9Decoder::new(),pending:None,origin:None,sent:0,refs:0,ended:false,failed:false}}
}
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c).is_some_and(|s|s.format==self.1){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(Session::new(shape_for(c).filter(|s|s.format==self.1).ok_or_else(||unsupported("VP9 sequence configuration"))?,self.0.clone())))}
}
impl CodecBackend<Packet,Frame> for Session{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
  if self.failed||self.ended{return Err(state("VP9 sequence sealed or failed"))}
  if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
  if self.sent>=MAX_FRAMES{return Err(limit("VP9 sequence frame cap"))}
  if p.flags().discard||p.flags().corrupt||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(unsupported("VP9 unexpected flags/annotations"))}
  let pts=p.pts().ok_or_else(||unsupported("VP9 requires PTS"))?;
  if p.dts()!=Some(pts)||pts.base()!=clock()||p.duration()!=Some(Timestamp::new(1,clock())){return Err(unsupported("VP9 requires contiguous 25 fps PTS/DTS"))}
  let id=self.origin.unwrap_or((p.stream(),p.epoch(),pts.ticks()));
  if (id.0,id.1)!=(p.stream(),p.epoch())||id.2.checked_add(self.sent as i64)!=Some(pts.ticks()){return Err(unsupported("VP9 discontinuity requires reset"))}
  pts.ticks().checked_add(1).ok_or_else(||limit("VP9 endpoint overflow"))?;
  let bytes=p.payload().as_slice();let tu=header(bytes,self.shape,self.refs)?;let(key,refs)=(tu.key,tu.refs);
  if key!=p.flags().key{return Err(bad("VP9 key flag disagrees with bitstream"))}
  // Actual output charged to shared budget. Backend scratch is bounded by
  // coded size, packet cap and fixed number of reference slots, not charged.
  if 2*bytes.len()+24*self.shape.bytes()?+65536>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit("VP9 output budget"))}
  self.failed=true;
  if key{self.dec=Vp9Decoder::new();}
  let out=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||payload(&mut self.dec,self.shape,bytes,pts.ticks()))).map_err(|_|bad("VP9 backend failed"))??;
  self.pending=Some(canonical_frame(self.shape,"vp9",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&out)?)?);
  self.origin=Some(id);self.sent+=1;self.refs=refs;self.failed=false;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Frame>>{if self.failed{return Err(state("VP9 failed; reset required"))}Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{if self.ended||self.failed{return Err(state("VP9 sealed or failed"))}
 self.failed=true;self.dec.flush();if !matches!(self.dec.next_frame(),Err(Error::Eof)){return Err(bad("VP9 unexpected tail"))}self.ended=true;self.failed=false;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{*self=Self::new(self.shape,self.budget.clone());Ok(())}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for (id,fmt) in [(ID,PixelId::Yuv420p8),(ID10,PixelId::Yuv420p10Le)].into_iter().chain(EXTRA.iter().map(|x|(x.2,x.0))) { b.register(Capability::new(id.into(),"vp9".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.4.0".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone(),fmt))))?; }Ok(())}
fn fixture_config(s:VideoShape,rate:Option<FrameRate>)->Result<OpenConfig>{
    use fm_core::params::{CodecParams,CodedSize,VideoParams};
    use fm_core::provider::BackendPolicy;
    use fm_core::stream::StreamOptions;
    OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"vp9",StreamOptions{
        time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{
            coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:rate}),coding:fm_core::params::CodingHints{profile:Some(ProfileId::Named(profile_name(s.format).ok_or_else(||unsupported("VP9 temporal format"))?.into())),..Default::default()}}),..Default::default()})?,
            Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
/// Complete packet boundaries: repeat BE32 length followed by exactly one VP9 frame.
pub fn fixture_decode(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Yuv420p8,ID)}
pub fn fixture_decode10(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(w,h,count,input,PixelId::Yuv420p10Le,ID10)}
pub fn fixture_profile35(pixel:&str,w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>> {
 let &(fmt,_,id,_)=EXTRA.iter().find(|x|x.1==pixel).ok_or_else(||unsupported("VP9 temporal unsupported additional profile"))?;
 fixture(w,h,count,input,fmt,id)
}
fn fixture(w:u32,h:u32,count:usize,mut input:&[u8],format:PixelId,id:&str)->Result<Vec<u8>>{
 use fm_core::codec::{Decoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format};if !profile(s)||!(1..=MAX_FRAMES).contains(&count){return Err(unsupported("VP9 fixture shape/count"))}
 let budget=MemoryBudget::new(16*1024*1024);let cat=crate::catalog(&budget)?;let c=fixture_config(s,FrameRate::new(25,1).ok())?;
 let selected=cat.select(&c)?;if selected.capability().id()!=id{return Err(state("wrong VP9 sequence provider"))}
 let Instance::Decode(mut dec)=selected.open()?.instance else{return Err(state("VP9 decoder missing"))};
 let mut out=Vec::new();out.try_reserve_exact(s.bytes()?*count).map_err(|_|limit("VP9 fixture allocation"))?;
 let mut refs=0u8;
 for i in 0..count{let sz=u32::from_be_bytes(input.get(..4).ok_or_else(||bad("VP9 missing packet length"))?.try_into().unwrap()) as usize;
 if sz>MAX_PACKET{return Err(limit("VP9 fixture packet cap"))}
 let data=input.get(4..4+sz).ok_or_else(||bad("VP9 truncated packet"))?;input=&input[4+sz..];
 let pts=Timestamp::new(i as i64,clock());let dur=Timestamp::new(1,clock());
 let tu=header(data,s,refs)?;let key=tu.key;refs=tu.refs;
 let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(dur),position:None,flags:PacketFlags{key,..Default::default()}},Default::default())?;
 if !matches!(dec.push(p).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state("VP9 unexpectedly blocked"))}
 let PullOutcome::Item(Frame::Video(v))=dec.pull()? else{return Err(bad("VP9 missing shown frame"))};
 let f=Frame::Video(v);if f.pts()!=Some(pts)||f.duration()!=Some(dur)||f.stream()!=StreamId(0)||f.epoch()!=Epoch(0){return Err(bad("VP9 output identity/timing"))}
 if let Frame::Video(v)=f{out.extend_from_slice(&copy_tight(&v,s)?);}
 if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(bad("VP9 unexpected output count"))}
 }
 if !input.is_empty(){return Err(bad("VP9 trailing packet"))}dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(bad("VP9 unexpected flush output"))}Ok(out)
}
#[cfg(test)]
mod tests{
 use super::*;
 // Generated independently from synthetic 32x32 I420, 12 frames, two-pass libvpx
 // -lag-in-frames 16 -auto-alt-ref 2 -g 12; first three displayed packets.
 fn bytes(x:&str)->Vec<u8>{x.as_bytes().chunks_exact(2).map(|p|u8::from_str_radix(std::str::from_utf8(p).unwrap(),16).unwrap()).collect()}
fn k()->Vec<u8>{bytes("824983422001f001f60638241c181a00003060000062b6ffffc196ff27038f76dc2dcf4bdeef06a1012092417055a6d0cc6cbd5e6921d1ac3e5db2efffffffbf1c95e5f0875bffffff33e729cec6ea95d397e1826feeefee4313e17ffb89f34a6bf9fffe514e3fffd6ffafa0a3a105fd9c9fe6ffedcfd131735ba06dd6b5e96bbf410f0d31e447dde63b07fdde64544ed8ff335fc9ad0c3bebc57d23d5ca3e61bffc4cbb3ffe6787e420cfd99570fff790f14a52fffe47a530bd48291a282963fe619cf12af8fffedc8b5f4824c06f5f55279bf614d8e364928d2ff86026f6f9577fa7ef9297f85242f212d5bda7732c19b08bbd9440dde1d887ce4fc2d4681c7c51ddbbf95ab1049849078ffff05e2d530c4f091ff73bffff83dbbfff828c730d8fff3582fec9f6fc87efffb6e8c9279decbc36e3e236e1ffffc7b452aa7ffe86de8763aeb639f1fda6bba95d4dbe5549fffcd1ec4374f24ed83df825f5d5e2d43ca073f84249ffeddc35a18a4bac9bd281469a5ed07e4f2f083e569badff8dbc55a990dc9040c000")}
fn h()->Vec<u8>{bytes("84010049783883c000367c6715f81d6acabc1f7c20721ff1fcf8b6f417b1e04ac983de80007c7207ffffefc2f488b3154edfa9a005d6f0742eafabefc4955b80dea7a1e290edb62b1c4f0ca0f23e385774601155c1b150c1c3b07d31d23ba0a7163decb4c05a0bfb4e75efc3d68ddd6ea4196f4e8e330c554d09fa7b6433da33a12ffe18ed7e619eb96e5dfd36096294ac26fbd805d9673fe762d5bfc8877b6dbd70102409f58b2ca70a8f56e3d137cf93c8f9ecb8e5baf533c5d8ca99c317fda752d11e8990b5655d79ac9ae509c95e96a84359cb7fdf4e833464e93d46af6e3bf09fcce2c733e4422c8bf0ca0081a58476ef1e96ed8a471f177c52140f54b02a48024d0a3c5741f806377228bfdd11c5c27ded1668614b2e26334abfddb4224d870155b7ff2219c74933c4b1b5db0c1ff62d42063eb642d773853ab7d2035568c6a522008402004f468e21e0000c003e97cc663f279e83ec1fc338adaa4596be1fbe9d03f800007e5cfffffab93a3911088c53ff4de2cfe7c19f26935431e012872604af5e6fbe80fce1c22548337e1ef8ed07745f243c8b1c4399f474445463ead812a2e9ac1e0b7fe13071c3d25ab26610f08a06ddfdabc16ffca0872bc1401cc1c7bf705a0031f58ed4cf09154d33d409fffc221e9cec31067c8a5e4221ab7a9df4216ae3cf1b120b3935c39f7ff40115d0988230ba29dfb64df15c86e9232e53869f15dd5e616755824cde1d19317c4365b26703abab3bfbbc9487834ff396bac41fbfc3f1d25f19fa91564cbef7bc9e1ef9e598468c32c457927e391c0dfc6c6162b247b01ff7075567f6f80c8f3b922d9b1154aab36e9486947996b7fffcd6de9c36fea76aa9762320c7ff00860040a6fc710f000018608decf700007e187ffffed4dc143eabb05f6301fe2c7e81fffffa98eca65750a95ddff3c7e7d8cf0c4c13e4f1d7bc583cc9c9eecfbc6fff989d197e475b0ffdf16698fc1114d6c93a5f5a7646efbc83225ffdbbc7d32b2d7b7f527fe022f86ffd4e8e52878fff0e216e8ddcbfef073376454cf7eccfff8f0588477fc9c9dff680c2022ffff917cdb57ba4b53f87c6374d1b25ed0e55547fe98eadefecf2fa66b2ce7799146f3b0a5afc4b297ffd2c44c181b933904d5d303ffe960a32a94993fff287d27f400875f8e7df9ff3373a290ca7c4effcf1f9f633c3134ed698bfffcddcf5c45069ff8da9a8dd7d4e5c6c571d55537fb57de000ca45012b010201ca")}
fn se()->Vec<u8>{bytes("8c")}

 fn s()->VideoShape{VideoShape{width:32,height:32,format:PixelId::Yuv420p8}}
 fn packet(b:&MemoryBudget,d:&[u8],i:i64,key:bool,ep:u64)->Packet{
  let t=Timestamp::new(i,clock());Packet::new(StreamId(0),Epoch(ep),SharedBytes::copy_from_slice(b,d).unwrap(),PacketHeader{pts:Some(t),dts:Some(t),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default()).unwrap()
 }
 #[test]fn independent_hidden_superframe_and_show_existing_preflight(){
  let shape=s();let c=fixture_config(shape,FrameRate::new(25,1).ok()).unwrap();assert_eq!(shape_for(&c),Some(shape));assert!(shape_for(&fixture_config(shape,None).unwrap()).is_none());
  let key=header(&k(),shape,0).unwrap();assert!(key.key);
  let p=h();let h=header(&p,shape,key.refs).unwrap();assert_eq!(h.hidden,2);assert!(!h.key&&!h.existing);
  let show=header(&se(),shape,h.refs).unwrap();assert!(show.existing);assert!(header(&se(),shape,0).is_err());assert!(header(split(&p).unwrap()[0],shape,key.refs).is_err());
  let mut corrupt=p.clone();let m=*corrupt.last().unwrap();let ix=2+usize::from((m&7)+1)*usize::from(((m>>3)&3)+1);let at=corrupt.len()-ix+1;corrupt[at]^=1;assert!(header(&corrupt,shape,key.refs).is_err());assert!(header(&k(),VideoShape{width:34,..shape},0).is_err());
 }
 #[test]fn high_depth_header_negotiation_and_existing_refs(){
 let high=VideoShape{format:PixelId::Yuv420p10Le,..s()};
 assert!(shape_for(&fixture_config(high,FrameRate::new(25,1).ok()).unwrap()).is_some());
 assert!(header(&k(),high,0).is_err());
 assert!(header(&[0x9c],s(),255).is_err());
 assert_eq!(frame_header(&[0x9c],high,255).unwrap(),(false,true,true,255));
 assert!(frame_header(&[0x9c],high,0).is_err());
 // Profile 2 keyframe byte 0x92, sync, 12-bit flag set.
 assert!(frame_header(&[0x92,0x49,0x83,0x42,0x80],high,0).is_err());
 }
 #[test]fn extra_profile_selection_and_show_existing_padding(){
 let high3=VideoShape{format:PixelId::Yuv444p12Le,..s()};
 let high2=VideoShape{format:PixelId::Yuv420p12Le,..s()};
 assert!(shape_for(&fixture_config(high3,FrameRate::new(25,1).ok()).unwrap()).is_some());
 assert!(header(&k(),high3,0).is_err());
 assert_eq!(frame_header(&[0xb6,0],high3,255).unwrap(),(false,true,true,255));
 assert_eq!(frame_header(&[0x9c],high2,255).unwrap(),(false,true,true,255));
 assert!(frame_header(&[0xb6,1],high3,255).is_err());
 assert!(frame_header(&[0xb6],high3,255).is_err());
 assert!(frame_header(&[0xbe,0],high3,255).is_err());
 assert!(frame_header(&[0xb6,0],high2,255).is_err());
 }
 #[test]fn actual_decode_backpressure_retry_and_reset(){
  let b=MemoryBudget::new(4*1024*1024);let mut d=Session::new(s(),b.clone());
  let first=packet(&b,&k(),-2,true,0);let temporal=packet(&b,&h(),-1,false,0);let show=packet(&b,&se(),0,false,0);
  assert!(d.submit(&temporal).is_err());assert!(matches!(d.submit(&first).unwrap(),SubmitStatus::Accepted));assert!(matches!(d.submit(&temporal).unwrap(),SubmitStatus::NeedOutput));
  let PullOutcome::Item(p)=d.receive().unwrap()else{panic!()};assert_eq!(p.pts(),first.pts());assert!(d.submit(&packet(&b,&h(),1,false,0)).is_err());
  assert!(matches!(d.submit(&temporal).unwrap(),SubmitStatus::Accepted));let PullOutcome::Item(p)=d.receive().unwrap()else{panic!()};assert_eq!(p.pts(),temporal.pts());
  assert!(matches!(d.submit(&show).unwrap(),SubmitStatus::Accepted));d.finish().unwrap();let PullOutcome::Item(p)=d.receive().unwrap()else{panic!()};assert_eq!(p.pts(),show.pts());assert!(matches!(d.receive().unwrap(),PullOutcome::Eof));
  d.discard(Epoch(1)).unwrap();assert!(d.submit(&packet(&b,&se(),0,false,1)).is_err());assert!(matches!(d.submit(&packet(&b,&k(),0,true,1)).unwrap(),SubmitStatus::Accepted));
 }
}
