//! HEVC Range Extensions high-bit-depth single-IDR transform intra encoding.
//! 4:2:0 12-bit, 4:4:4 12/8-bit and monochrome 10/12-bit profiles.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use oxideav_core::{CodecParameters,Frame as OxFrame,PixelFormat,VideoFrame,VideoPlane};
use rusty_h265::{bits::BitReader,nal::{NalHeader,unescape},ps::{parse_vps,parse_sps,parse_pps,Vps,Sps,Pps},slice::parse_slice_header};
const MAX_PACKET:usize=512*1024;
const FORMATS:[(PixelId,PixelFormat,u8,u8,&str,&str);5]=[
 (PixelId::Yuv420p12Le,PixelFormat::Yuv420P12Le,1,12,"rext-42012-intra","oxideav-h265.hevc.rext42012.intra.encode"),
 (PixelId::Yuv444p12Le,PixelFormat::Yuv444P12Le,3,12,"rext-44412-intra","oxideav-h265.hevc.rext44412.intra.encode"),
 (PixelId::Gray10Le,PixelFormat::Gray10Le,0,10,"rext-gray10-intra","oxideav-h265.hevc.rextgray10.intra.encode"),
 (PixelId::Gray12Le,PixelFormat::Gray12Le,0,12,"rext-gray12-intra","oxideav-h265.hevc.rextgray12.intra.encode"),
 (PixelId::Yuv444p8,PixelFormat::Yuv444P,3,8,"rext-4448-intra","oxideav-h265.hevc.rext4448.intra.encode"),
];
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn profile(s:VideoShape)->bool{info(s.format).is_some()&&(16..=128).contains(&s.width)&&(16..=128).contains(&s.height)&&s.width%16==0&&s.height%16==0}
fn info(f:PixelId)->Option<&'static (PixelId,PixelFormat,u8,u8,&'static str,&'static str)>{FORMATS.iter().find(|t|t.0==f)}
fn shape_for(c:&OpenConfig,fmt:PixelId)->Option<VideoShape>{
 let s=c.stream();if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="hevc"||s.codec_tag().is_some()||s.extradata().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
 let p=s.params()?;if p.coding!=(CodingHints{profile:Some(ProfileId::Named(info(fmt)?.4.into())),..Default::default()}){return None}
 let MediaParams::Video(v)=&p.media else{return None};if v.nominal_fps.is_some(){return None}
 let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};(shape.format==fmt&&profile(shape)).then_some(shape)
}
fn validate(s:VideoShape,au:&[u8])->Result<()>{
 if !profile(s){return Err(no("HEVC RExt shape"))}
 let (_,_,chroma,depth,_,_)=info(s.format).unwrap();
 let units=crate::hevc_decode10::nals(au)?;
 let(mut v,mut p,mut q):(Option<Vps>,Option<Sps>,Option<Pps>)=(None,None,None);
 let mut idr=false;
 for nal in units{
  let h=NalHeader::parse(nal).ok_or_else(||bad("HEVC RExt NAL"))?;
  if h.layer_id!=0||h.temporal_id!=0||idr{return Err(no("HEVC RExt layers/order"))}
  let r=unescape(&nal[2..]);
  match h.nal_type.id(){
   32 if v.is_none()=>{let x=parse_vps(&r.data).map_err(|_|bad("HEVC RExt VPS"))?;if x.ptl.profile()!=4||x.ptl.interlaced_source_flag||x.max_layers_minus1!=0||x.max_sub_layers_minus1!=0||x.max_layer_id!=0||x.num_layer_sets_minus1!=0||x.ordering[0].max_num_reorder_pics!=0{return Err(no("HEVC RExt VPS profile/layers"))}v=Some(x);},
   33 if v.is_some()&&p.is_none()=>{let x=parse_sps(&r.data).map_err(|_|bad("HEVC RExt SPS"))?;
    if Some(x.vps_id)!=v.as_ref().map(|x|x.id)||x.ptl.profile()!=4||x.ptl.interlaced_source_flag||x.chroma_format_idc!=*chroma||x.bit_depth_luma!=*depth||x.bit_depth_chroma!=*depth||x.width!=s.width||x.height!=s.height||x.conf_win!=[0;4]||x.separate_colour_plane_flag||x.max_sub_layers_minus1!=0||x.ordering[0].max_num_reorder_pics!=0||x.multilayer_extension||x.ext_3d||x.scc_extension||x.long_term_ref_pics_present||x.pcm_enabled{return Err(no("HEVC RExt SPS scope"))}p=Some(x);
   },
   34 if p.is_some()&&q.is_none()=>{let x=parse_pps(&r.data).map_err(|_|bad("HEVC RExt PPS"))?;if Some(x.sps_id)!=p.as_ref().map(|p|p.id)||x.tiles_enabled||x.entropy_coding_sync_enabled||x.dependent_slice_segments_enabled||x.multilayer_extension||x.ext_3d||x.scc_extension||x.slice_segment_header_extension_present{return Err(no("HEVC RExt PPS scope"))}q=Some(x);},
   19|20 if q.is_some()=>{let p=p.as_ref().unwrap();let q=q.as_ref().unwrap();let lookup=|id:u8|(id==q.id).then_some((p,q));let sh=parse_slice_header(&mut BitReader::new(&r.data),&h,&lookup,None).map_err(|_|bad("HEVC RExt slice header"))?;
    if !sh.first_slice_segment_in_pic||sh.dependent_slice_segment||sh.segment_address!=0||!sh.slice_type.is_intra()||!sh.pic_output_flag||sh.num_pic_total_curr!=0||!sh.entry_point_offsets.is_empty(){return Err(no("HEVC RExt one independent IDR slice"))}idr=true;
   },
   _=>return Err(no("HEVC RExt NAL order"))
  }
 }
 if !idr{return Err(bad("HEVC RExt missing IDR"))}Ok(())
}
fn encode(s:VideoShape,input:&[u8])->Result<Vec<u8>>{
 if !profile(s)||input.len()!=s.bytes()?{return Err(no("HEVC RExt input extent"))}
 let (_,format,_,depth,_,_)=info(s.format).unwrap();
 if *depth>8&&input.chunks_exact(2).any(|p|u16::from_le_bytes([p[0],p[1]])>=(1u16<<depth)){return Err(bad("HEVC RExt noncanonical sample"))}
 let mut cp=CodecParameters::video("h265".into());cp.width=Some(s.width);cp.height=Some(s.height);cp.pixel_format=Some(*format);
 cp.options.insert("mode","intra");cp.options.insert("qp","12");cp.options.insert("ctb","16");
 let mut planes=vec![];let mut pos=0;
 for i in 0..s.format.planes().len(){let d=s.format.plane_shape(i,s.width as usize,s.height as usize)?;planes.push(VideoPlane{stride:d.row_bytes,data:input[pos..pos+d.tight_bytes].to_vec()});pos+=d.tight_bytes;}
 let out=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||->Result<Vec<u8>>{
  let mut e=oxideav_h265::make_encoder(&cp).map_err(|_|bad("HEVC RExt initialize"))?;
  e.send_frame(&OxFrame::Video(VideoFrame{pts:Some(0),planes})).map_err(|_|bad("HEVC RExt encode"))?;
  let p=e.receive_packet().map_err(|_|bad("HEVC RExt packet"))?;Ok(p.data)
 })).map_err(|_|bad("HEVC RExt panic"))??;
 if out.len()>MAX_PACKET{return Err(cap("HEVC RExt output cap"))}validate(s,&out)?;Ok(out)
}
struct Session{shape:VideoShape,budget:MemoryBudget,clock:Option<TimeBase>,pending:Option<Packet>,end:bool}
impl CodecBackend<Frame,Packet> for Session{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.end{return Err(state("HEVC RExt closed"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let Frame::Video(v)=f else{return Err(no("HEVC RExt CPU video"))};
  if v.presentation().is_some()||v.desc().color!=crate::video::color_for("hevc")||!f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty()||[f.pts(),f.duration()].into_iter().flatten().any(|t|Some(t.base())!=self.clock){return Err(no("HEVC RExt timing/metadata"))}
  if 32*self.shape.bytes()?+MAX_PACKET>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("HEVC RExt scratch/output budget"))}
  let raw=copy_tight(v,self.shape)?;let out=encode(self.shape,&raw)?;
  self.pending=Some(Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&out)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.pending.take(){Some(p)=>PullOutcome::Item(p),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.end=false;self.pending=None;Ok(())}
}
struct Native(PixelId,MemoryBudget);
impl EncodeFactory for Native{fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c,self.0).is_some(){Support::Supported}else{Support::Unsupported})}fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(Session{shape:shape_for(c,self.0).ok_or_else(||no("HEVC RExt config"))?,budget:self.1.clone(),clock:c.stream().time_base(),pending:None,end:false}))}}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for f in &FORMATS{b.register(Capability::new(f.5.into(),"hevc".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.0.15".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(f.0,budget.clone()))))?;}Ok(())}
fn cfg(s:VideoShape)->Result<OpenConfig>{use fm_core::params::{CodecParams,CodedSize,VideoParams};use fm_core::provider::BackendPolicy;use fm_core::stream::StreamOptions;OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"hevc",StreamOptions{time_base:Some(TimeBase::new(1,25)?),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:None}),coding:CodingHints{profile:Some(ProfileId::Named(info(s.format).ok_or_else(||no("HEVC RExt profile"))?.4.into())),..Default::default()}}),..Default::default()})?,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)}
fn fmt(name:&str)->Result<PixelId>{match name{"42012"=>Ok(PixelId::Yuv420p12Le),"44412"=>Ok(PixelId::Yuv444p12Le),"gray10"=>Ok(PixelId::Gray10Le),"gray12"=>Ok(PixelId::Gray12Le),"4448"=>Ok(PixelId::Yuv444p8),_=>Err(no("HEVC RExt pixel profile"))}}
pub fn fixture(name:&str,w:u32,h:u32,raw:&[u8])->Result<Vec<u8>>{
 use fm_core::codec::{Encoder,PushOutcome};use fm_core::provider::Instance;
 let s=VideoShape{width:w,height:h,format:fmt(name)?};if !profile(s)||raw.len()!=s.bytes()?{return Err(no("HEVC RExt fixture extent"))}
 let b=MemoryBudget::new(16<<20);let cat=crate::catalog(&b)?;let c=cfg(s)?;let sel=cat.select(&c)?;if sel.capability().id()!=info(s.format).unwrap().5{return Err(state("wrong HEVC RExt provider"))}let Instance::Encode(mut e)=sel.open()?.instance else{return Err(state("HEVC RExt provider missing"))};
 let tb=TimeBase::new(1,25)?;let pts=Some(Timestamp::new(-7,tb));let dur=Some(Timestamp::new(1,tb));let f=canonical_frame(s,"hevc",StreamId(0),Epoch(0),pts,dur,SharedBytes::copy_from_slice(&b,raw)?)?;
 if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state("HEVC RExt blocked"))}let PullOutcome::Item(p)=e.pull()? else{return Err(bad("HEVC RExt missing AU"))};if p.pts()!=pts||p.dts()!=pts||p.duration()!=dur||!p.flags().key||p.stream()!=StreamId(0)||p.epoch()!=Epoch(0){return Err(bad("HEVC RExt output timing"))}
 e.finish()?;if !matches!(e.pull()?,PullOutcome::Eof){return Err(bad("HEVC RExt drain"))}Ok(p.payload().as_slice().to_vec())
}
/// Qualification reconstruction on the existing oxideav HEVC whole-sequence
/// decoder, not a separately advertised general RExt decoder.
pub fn fixture_reconstruct(name:&str,w:u32,h:u32,au:&[u8])->Result<Vec<u8>>{
 use oxideav_h265::picture::Plane;
 let s=VideoShape{width:w,height:h,format:fmt(name)?};validate(s,au)?;let (_,_,chroma,depth,_,_)=info(s.format).unwrap();
 let frames=std::panic::catch_unwind(||oxideav_h265::sequence::decode_annexb_sequence(au)).map_err(|_|bad("HEVC RExt reconstruct panic"))?.map_err(|_|bad("HEVC RExt reconstruct error"))?;
 let [frame]=frames.as_slice()else{return Err(bad("HEVC RExt output count"))};let p=frame.output_picture();if !frame.output||frame.layer_id!=0||p.width_luma()!=w as usize||p.height_luma()!=h as usize||p.chroma_array_type()!=*chroma||p.bit_depth_luma()!=*depth||p.bit_depth_chroma()!=*depth{return Err(bad("HEVC RExt reconstruction geometry"))}
 let mut out=Vec::new();for plane in [Plane::Luma,Plane::Cb,Plane::Cr].into_iter().take(if *chroma==0{1}else{3}){for v in p.plane(plane){if *depth==8{out.push(u8::try_from(*v).map_err(|_|bad("HEVC RExt 8-bit sample"))?)}else{out.extend_from_slice(&v.to_le_bytes());}}}if out.len()!=s.bytes()?{return Err(bad("HEVC RExt output extent"))}Ok(out)
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn config_and_input_bounds(){for f in &FORMATS{let s=VideoShape{width:16,height:16,format:f.0};assert!(shape_for(&cfg(s).unwrap(),f.0).is_some());assert!(encode(s,&[0;2]).is_err());if f.3>8{assert!(encode(s,&vec![255;s.bytes().unwrap()]).is_err())}let raw=if f.3==8{vec![128;s.bytes().unwrap()]}else{(1u16<<(f.3-1)).to_le_bytes().repeat(s.bytes().unwrap()/2)};assert!(!encode(s,&raw).unwrap().is_empty());}}
}
