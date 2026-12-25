//! Native bounded PGS bitmap decode: one self-contained epoch-start object,
//! uncropped/unforced, limited-range palette with separate grayscale default
//! and named SD/HD color+alpha profile, literal/run pixels, exact row terminators.
//! Clear cue supported; no fragment/object cache, rendering,
//! SUP demux or inferred durations. Caller supplies positive cue duration.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder,PullOutcome, PushOutcome, SubmitStatus};
use fm_core::frame::FrameAnnotations;
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::{CodecParams, MediaParams};
use fm_core::provider::{BackendPolicy,CatalogBuilder,DecodeFactory,Direction,Factory,Instance,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::stream::StreamOptions;
use fm_core::subtitle::{CueBody,CueBitmap,CueRegions,SubtitleCue};
const CAP:usize=512<<10;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"PGS bounded bitmap")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"PGS bitmap extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"PGS decoder state")}
fn be16(b:&[u8])->usize{usize::from(u16::from_be_bytes([b[0],b[1]]))}
const COLOR_PROFILE:&str="color-limited-bt601-bt709";
/// Standard limited-range YCbCr matrices rounded to ten fractional bits,
/// with one combined nearest-integer rounding per RGB channel. PGS stores
/// palette order Y, Cr, Cb, A. Explicit SD/HD canvas classes avoid guessing
/// the color matrix for unusual intermediate or anamorphic dimensions.
fn color_matrix(cw:usize,ch:usize,e:&[u8])->Result<[u8;4]>{
 let (r,gcb,gcr,b)=if cw<=720&&ch<=576{(1634,401,832,2066)}
   else if cw>=1280&&ch>=720{(1836,218,546,2163)}
   else{return Err(bad())};
 if !(16..=235).contains(&e[1])||!(16..=240).contains(&e[2])||!(16..=240).contains(&e[3]){return Err(bad())}
 let y=(i32::from(e[1])-16)*1192;let cr=i32::from(e[2])-128;let cb=i32::from(e[3])-128;
 let round=|n:i32|((n+512)>>10).clamp(0,255)as u8;
 Ok([round(y+r*cr),round(y-gcb*cb-gcr*cr),round(y+b*cb),e[4]])
}
fn body(b:&[u8],budget:&MemoryBudget,color:bool)->Result<CueBody>{
 crate::pgs_merge48::validate_display_set(b)?;
 let mut rest=b;let mut seg=|ty:u8|->Result<&[u8]>{let h=rest.get(..3).ok_or_else(bad)?;if h[0]!=ty{return Err(bad())}let n=be16(&h[1..])+3;let v=rest.get(3..n).ok_or_else(bad)?;rest=&rest[n..];Ok(v)};
 let pcs=seg(0x16)?;if pcs[10]==0{return Ok(CueBody::Clear)}
 if pcs[7]!=0x80{return Err(bad())}let cw=be16(pcs);let ch=be16(&pcs[2..]);let x=be16(&pcs[15..]);let y=be16(&pcs[17..]);seg(0x17)?;
 let pds=seg(0x14)?;let mut colors=[None;256];
 for e in pds[2..].chunks_exact(5){
   let rgba=if color{color_matrix(cw,ch,e)?}else{
     if e[2]!=128||e[3]!=128||!(16..=235).contains(&e[1])||!matches!(e[4],0|255)||e[4]==0&&e[1]!=16{return Err(bad())}
     let g=((u32::from(e[1]-16)*255+109)/219)as u8;[g,g,g,e[4]]
   };
   colors[usize::from(e[0])]=Some(rgba);
 }
 let ods=seg(0x15)?;let w=be16(&ods[7..]);let h=be16(&ods[9..]);if w>256||h>256{return Err(cap())}
 let bytes=w.checked_mul(h).and_then(|n|n.checked_mul(4)).ok_or_else(cap)?;
 if bytes>budget.limit().saturating_sub(budget.used()){return Err(cap())}
 let mut px=vec![];px.try_reserve_exact(bytes).map_err(|_|cap())?;
 let mut rle=&ods[11..];
 for _ in 0..h{
  let mut col=0usize;
  loop{
    let code=*rle.first().ok_or_else(bad)?;rle=&rle[1..];
    let (n,index)=if code!=0{(1,code)}else{
      let c=*rle.first().ok_or_else(bad)?;rle=&rle[1..];
      if c==0{if col!=w{return Err(bad())}break}
      let mut n=usize::from(c&0x3f);if c&0x40!=0{n=(n<<8)|usize::from(*rle.first().ok_or_else(bad)?);rle=&rle[1..];}
      let index=if c&0x80!=0{let v=*rle.first().ok_or_else(bad)?;rle=&rle[1..];v}else{0};
      (n,index)
    };
    if n==0||col.checked_add(n).filter(|v|*v<=w).is_none(){return Err(bad())}
    let rgba=colors[usize::from(index)].ok_or_else(bad)?;
    for _ in 0..n{px.extend_from_slice(&rgba)}col+=n;
  }
 }
 if !rle.is_empty()||px.len()!=bytes{return Err(bad())}
 let bitmap=CueBitmap::rgba8(x,y,w,h,w*4,SharedBytes::copy_from_slice(budget,&px)?)?;
 Ok(CueBody::Regions(CueRegions::new(cw,ch,&[bitmap])?))
}
#[derive(Clone)]struct Native{budget:MemoryBudget,color:bool}
impl Native{
 fn supported(&self,c:&OpenConfig)->bool{
  let s=c.stream();
  c.direction()==Direction::Decode&&c.threads()==1&&c.options().is_none()&&s.kind()==MediaKind::Subtitle
  &&matches!(s.codec_name(),"hdmv_pgs_subtitle"|"pgssub")&&s.time_base().is_some_and(|x|x.num()==1&&x.den()==90000)
  &&s.extradata().is_none()&&s.codec_tag().is_none()&&s.metadata().is_empty()&&s.side_data().is_empty()
  &&s.params().is_some_and(|p|matches!(p.media,MediaParams::Subtitle)&&p.coding==if self.color{fm_core::params::CodingHints{profile:Some(fm_core::params::ProfileId::Named(COLOR_PROFILE.into())),..Default::default()}}else{Default::default()})
 }
 fn decode(&self,p:&Packet)->Result<Frame>{
  let pts=p.pts().ok_or_else(bad)?;let dur=p.duration().ok_or_else(bad)?;
  if pts.base()!=TimeBase::new(1,90000)?||dur.base()!=pts.base()||dur.ticks()<=0||pts.ticks().checked_add(dur.ticks()).is_none()||p.dts().is_some_and(|x|x!=pts)||p.flags().corrupt||p.flags().discard||!p.side_data().is_empty()||!p.metadata().is_empty(){return Err(bad())}
  let body=body(p.payload().as_slice(),&self.budget,self.color)?;
  Ok(Frame::Subtitle(SubtitleCue::new(p.stream(),p.epoch(),Some(pts),body,FrameAnnotations::new(Some(dur),Default::default())?)))
 }
}
struct Slot{native:Native,out:Option<Frame>,end:bool}
impl CodecBackend<Packet,Frame> for Slot{
 fn submit(&mut self,v:&Packet)->Result<SubmitStatus>{if self.end{return Err(state())}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}self.out=Some(self.native.decode(v)?);Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.end=false;self.out=None;Ok(())}
}
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if self.supported(c){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{if !self.supported(c){return Err(bad())}Ok(Box::new(Slot{native:self.clone(),out:None,end:false}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 for color in [false,true]{
  let id=if color{"native.hdmv_pgs_subtitle.color.decode"}else{"native.hdmv_pgs_subtitle.decode"};
  b.register(Capability::new(id.into(),"hdmv_pgs_subtitle".into(),vec!["pgssub".into()],MediaKind::Subtitle,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native{budget:budget.clone(),color})))?;
 }Ok(())
}
pub fn fixture(pts:i64,dur:i64,input:&[u8])->Result<Vec<u8>>{fixture_mode(pts,dur,input,false)}
pub fn fixture_color(pts:i64,dur:i64,input:&[u8])->Result<Vec<u8>>{fixture_mode(pts,dur,input,true)}
fn fixture_mode(pts:i64,dur:i64,input:&[u8],color:bool)->Result<Vec<u8>>{
 if input.len()>CAP{return Err(cap())}
 let id=StreamId(0);let ep=Epoch(0);let t=TimeBase::new(1,90000)?;let pts=Some(Timestamp::new(pts,t));let duration=Some(Timestamp::new(dur,t));
 let mut params=CodecParams::unspecified(MediaKind::Subtitle);
 if color{params.coding.profile=Some(fm_core::params::ProfileId::Named(COLOR_PROFILE.into()))}
 let stream=StreamDesc::new(id,ep,MediaKind::Subtitle,"hdmv_pgs_subtitle",StreamOptions{time_base:Some(t),params:Some(params),..Default::default()})?;
 let cfg=OpenConfig::new(stream,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let budget=MemoryBudget::new(2*CAP);let mut cat=CatalogBuilder::new();register(&mut cat,&budget)?;let cat=cat.freeze();
 let Instance::Decode(mut dec)=cat.select(&cfg)?.open()?.instance else{return Err(state())};
 let pkt=Packet::new(id,ep,SharedBytes::copy_from_slice(&budget,input)?,PacketHeader{pts,dts:pts,duration,flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 if !matches!(dec.push(pkt).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state())}dec.finish()?;
 let PullOutcome::Item(frame)=dec.pull()?else{return Err(state())};fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&frame)?;
 let Frame::Subtitle(c)=frame else{return Err(state())};if c.pts()!=pts||c.duration()!=duration||!matches!(dec.pull()?,PullOutcome::Eof){return Err(state())}
 match c.body(){
  CueBody::Clear=>Ok(vec![0]),
  CueBody::Regions(r)=>{let (cw,ch)=r.canvas();let [b]=r.regions()else{return Err(state())};let (x,y,w,h)=b.rect();let mut out=vec![1];for n in [cw,ch,x,y,w,h]{out.extend_from_slice(&(n as u16).to_le_bytes())}for i in 0..h{out.extend_from_slice(b.row(i)?)}Ok(out)},
  _=>Err(state())
 }
}
#[cfg(test)]mod tests{use super::*;#[test]fn no_partial(){assert!(fixture(0,1,&[]).is_err());assert!(fixture(0,0,&[0x80,0,0]).is_err());}
 #[test]fn named_color_matrix(){assert_eq!(color_matrix(64,48,&[1,44,98,208,64]).unwrap(),[0,26,194,64]);assert_eq!(color_matrix(1920,1080,&[1,62,24,184,64]).unwrap(),[0,97,172,64]);assert!(color_matrix(960,540,&[1,62,24,184,64]).is_err());}
}
