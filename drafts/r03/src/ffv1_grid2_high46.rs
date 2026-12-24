//! FFV1 v3 independent configured 2x2-slice high-bit-depth YUV; range-default and CRC.
//! Configuration is caller-provided codec extradata, not guessed from a packet.
//! No container, inter history, RGB, custom range tables or other slice grids.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{ProfileId,CodingHints,CodecParams,MediaParams,VideoParams,CodedSize,FrameRate};
use fm_core::provider::{CatalogBuilder,Direction,DecodeFactory,EncodeFactory,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
use fm_core::stream::StreamOptions;
use codec_ffv1::{Decoder,Encoder,Parameters,Format,Plane};
#[derive(Clone,Copy)]
struct Spec{fmt:PixelId,profile:&'static str,dec:&'static str,enc:&'static str,depth:u32,hsub:u32,vsub:u32,max_pixels:u64}
const SPECS:[Spec;3]=[
 Spec{fmt:PixelId::Yuv420p10Le,profile:"v3-grid2-crc-42010",dec:"codec-ffv1.ffv1.v3-grid2-crc-42010.decode",enc:"codec-ffv1.ffv1.v3-grid2-crc-42010.encode",depth:10,hsub:1,vsub:1,max_pixels:1_048_576},
 Spec{fmt:PixelId::Yuv422p10Le,profile:"v3-grid2-crc-42210",dec:"codec-ffv1.ffv1.v3-grid2-crc-42210.decode",enc:"codec-ffv1.ffv1.v3-grid2-crc-42210.encode",depth:10,hsub:1,vsub:0,max_pixels:1_048_576},
 Spec{fmt:PixelId::Yuv444p16Le,profile:"v3-grid2-crc-44416",dec:"codec-ffv1.ffv1.v3-grid2-crc-44416.decode",enc:"codec-ffv1.ffv1.v3-grid2-crc-44416.encode",depth:16,hsub:0,vsub:0,max_pixels:524_288},
];
fn spec(fmt:PixelId)->Option<Spec>{SPECS.into_iter().find(|x|x.fmt==fmt)}
pub fn fixture_format(name:&str)->Result<PixelId>{match name{"42010"=>Ok(PixelId::Yuv420p10Le),"42210"=>Ok(PixelId::Yuv422p10Le),"44416"=>Ok(PixelId::Yuv444p16Le),_=>Err(unsupported("FFV1 grid2 fixture format"))}}
fn err(k:ErrorKind,m:&'static str)->MediaError{MediaError::new(k,m)}
fn bad(m:&'static str)->MediaError{err(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError{err(ErrorKind::Unsupported,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn guard<T>(f:impl FnOnce()->codec_ffv1::Result<T>)->Result<T>{
 std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_|bad("FFV1 configured backend unwind"))?.map_err(|_|bad("FFV1 configured syntax or profile rejected"))
}
fn shape_ok(s:VideoShape)->bool{spec(s.format).is_some_and(|p|u64::from(s.width)*u64::from(s.height)<=p.max_pixels)&&s.width>=4&&s.height>=4&&s.width%4==0&&s.height%4==0&&s.bytes().is_ok()}
fn configuration(fmt:PixelId,s:&[u8])->Result<Decoder>{
 if !(4..=1024).contains(&s.len()){return Err(unsupported("FFV1 configured extradata extent"))}
 guard(||match fmt{PixelId::Yuv420p10Le=>Decoder::from_configuration_record_v3_420p10_grid2(s),PixelId::Yuv422p10Le=>Decoder::from_configuration_record_v3_422p10_grid2(s),PixelId::Yuv444p16Le=>Decoder::from_configuration_record_v3_444p16_grid2(s),_=>Err(codec_ffv1::Error::Unsupported("FFV1 grid2 pixel format"))})
}
fn shape_for(c:&OpenConfig,d:Direction,fmt:PixelId)->Option<VideoShape>{
 let st=c.stream();if c.direction()!=d||c.threads()!=1||c.options().is_some()||st.kind()!=MediaKind::Video||st.codec_name()!="ffv1"||st.time_base()!=Some(clock())||st.codec_tag().is_some()||!st.metadata().is_empty()||!st.side_data().is_empty(){return None}
 let p=st.params()?;if p.coding!=(CodingHints{profile:Some(ProfileId::Named(spec(fmt)?.profile.into())),..Default::default()}){return None}
 let MediaParams::Video(v)=&p.media else{return None};let z=v.coded?;let s=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
 if v.nominal_fps!=FrameRate::new(25,1).ok()||s.format!=fmt||!shape_ok(s){return None}Some(s)
}
fn decode(s:VideoShape,d:&Decoder,p:&Packet,budget:&MemoryBudget)->Result<Frame>{
 if p.flags().corrupt||p.flags().discard||!p.flags().key||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(unsupported("FFV1 configured key packets only"))}
 let pts=p.pts().ok_or_else(||bad("FFV1 PTS required"))?;
 if pts.base()!=clock()||p.dts()!=Some(pts)||p.duration()!=Some(Timestamp::new(1,clock())){return Err(bad("FFV1 packet clock"))}
 let n=s.bytes()?;if n>budget.limit().saturating_sub(budget.used()){return Err(err(ErrorKind::ResourceLimit,"FFV1 output quota"))}
 let mut dec=d.clone();let input=p.payload().as_slice();let f=guard(||match s.format{PixelId::Yuv420p10Le=>dec.decode_configured_v3_420p10_grid2_keyframe(input,s.width,s.height),PixelId::Yuv422p10Le=>dec.decode_configured_v3_422p10_grid2_keyframe(input,s.width,s.height),PixelId::Yuv444p16Le=>dec.decode_configured_v3_444p16_grid2_keyframe(input,s.width,s.height),_=>Err(codec_ffv1::Error::Unsupported("FFV1 grid2 pixel format"))})?;
 if !f.keyframe||f.width!=s.width||f.height!=s.height||!matches!(f.sample_aspect_ratio,(0,0)|(1,1))||f.planes.len()!=3{return Err(bad("FFV1 configured decoded descriptor"))}
 let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|err(ErrorKind::ResourceLimit,"FFV1 output allocation"))?;
 for (i,p) in f.planes.iter().enumerate(){let z=s.format.plane_shape(i,s.width as usize,s.height as usize)?;if p.width as usize!=z.groups_wide||p.height as usize!=z.rows||p.data.len().checked_mul(2)!=Some(z.tight_bytes){return Err(bad("FFV1 decoded plane extent"))}for &v in &p.data{if u32::from(v)>=1u32<<spec(s.format).ok_or_else(||bad("FFV1 format"))?.depth{return Err(bad("FFV1 output sample"))}out.extend_from_slice(&v.to_le_bytes())}}
 canonical_frame(s,"ffv1",p.stream(),p.epoch(),Some(pts),p.duration(),SharedBytes::copy_from_slice(budget,&out)?)
}
struct Slot{shape:VideoShape,dec:Decoder,budget:MemoryBudget,pending:Option<Frame>,end:bool}
impl CodecBackend<Packet,Frame> for Slot{
 fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{if self.end{return Err(err(ErrorKind::InvalidState,"FFV1 finished"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}self.pending=Some(decode(self.shape,&self.dec,p,&self.budget)?);Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.pending=None;self.end=false;Ok(())}
}
struct Native(MemoryBudget,PixelId);
impl DecodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c,Direction::Decode,self.1).is_some()&&c.stream().extradata().is_some_and(|x|configuration(self.1,x.as_slice()).is_ok()){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let s=shape_for(c,Direction::Decode,self.1).ok_or_else(||unsupported("FFV1 configured shape"))?;let d=configuration(self.1,c.stream().extradata().ok_or_else(||unsupported("FFV1 configuration required"))?.as_slice())?;Ok(Box::new(Slot{shape:s,dec:d,budget:self.0.clone(),pending:None,end:false}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for p in SPECS{b.register(Capability::new(p.enc.into(),"ffv1".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.1.0".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone(),p.fmt))))?;b.register(Capability::new(p.dec.into(),"ffv1".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.1.0".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone(),p.fmt))))?;}Ok(())}

pub fn fixture(fmt:PixelId,w:u32,h:u32,mut input:&[u8])->Result<Vec<u8>>{
 let s=VideoShape{format:fmt,width:w,height:h};if !shape_ok(s){return Err(unsupported("FFV1 configured shape"))}
 let (prefix,rest)=input.split_at_checked(4).ok_or_else(||bad("FFV1 fixture extradata length"))?;let n=u32::from_be_bytes(prefix.try_into().unwrap()) as usize;
 let (config,payload)=rest.split_at_checked(n).ok_or_else(||bad("FFV1 fixture extradata extent"))?;input=payload;
 let budget=MemoryBudget::new(32*1024*1024);
 let opts=StreamOptions{time_base:Some(clock()),extradata:Some(SharedBytes::copy_from_slice(&budget,config)?),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(spec(fmt).ok_or_else(||unsupported("FFV1 format"))?.profile.into())),..Default::default()}}),..Default::default()};
 let cfg=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"ffv1",opts)?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let selected=cat.select(&cfg)?;if selected.capability().id()!=spec(fmt).ok_or_else(||unsupported("FFV1 format"))?.dec{return Err(bad("FFV1 incorrect provider"))}let Instance::Decode(mut dec)=selected.open()?.instance else{return Err(bad("FFV1 wrong instance"))};
 let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,input)?,PacketHeader{pts:Some(Timestamp::new(0,clock())),dts:Some(Timestamp::new(0,clock())),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 use fm_core::codec::{Decoder as _,PushOutcome};
 if !matches!(dec.push(p).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(bad("FFV1 fixture submit"))}dec.finish()?;
 let PullOutcome::Item(Frame::Video(v))=dec.pull()? else{return Err(bad("FFV1 fixture output"))};let b=copy_tight(&v,s)?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(bad("FFV1 fixture drain"))}Ok(b)
}

// Fixed encoder configuration is generated explicitly, before opening the
// codec. Require byte-exact extradata from the caller; never invent or update
// stream extradata via packet side effects.

fn encoder(fmt:PixelId)->Result<Encoder>{let p=spec(fmt).ok_or_else(||unsupported("FFV1 format"))?;
 guard(||Encoder::new(Parameters::from_format(&Format{version:3,coder_type:1,ec:1,num_h_slices:2,num_v_slices:2,bits_per_raw_sample:p.depth,log2_h_chroma_subsample:p.hsub,log2_v_chroma_subsample:p.vsub,..Default::default()})?))
}
pub fn encoding_configuration(fmt:PixelId)->Result<Vec<u8>>{
 let e=encoder(fmt)?;let b=e.configuration_record().ok_or_else(||bad("FFV1 configured encoder missing extradata"))?;
 configuration(fmt,&b)?;Ok(b)
}
fn encode(s:VideoShape,e:&Encoder,f:&Frame,budget:&MemoryBudget)->Result<Packet>{
 let Frame::Video(v)=f else{return Err(unsupported("FFV1 CPU video required"))};
 if v.presentation().is_some()||v.desc().color!=crate::video::color_for("ffv1")||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(unsupported("FFV1 configured frame attributes"))}
 let pts=f.pts().ok_or_else(||bad("FFV1 PTS required"))?;
 if pts.base()!=clock()||f.duration()!=Some(Timestamp::new(1,clock())){return Err(bad("FFV1 encoder clock"))}
 if 4*1024*1024>budget.limit().saturating_sub(budget.used()){return Err(err(ErrorKind::ResourceLimit,"FFV1 packet budget"))}
 let raw=copy_tight(v,s)?;let mut pos=0;let mut planes=Vec::with_capacity(3);
 for i in 0..3{let z=s.format.plane_shape(i,s.width as usize,s.height as usize)?;let mut data=Vec::with_capacity(z.tight_bytes/2);for lane in raw[pos..pos+z.tight_bytes].chunks_exact(2){let v=u16::from_le_bytes([lane[0],lane[1]]);if u32::from(v)>=1u32<<spec(s.format).ok_or_else(||bad("FFV1 format"))?.depth{return Err(bad("FFV1 input sample exceeds negotiated depth"))}data.push(v);}pos+=z.tight_bytes;planes.push(Plane{width:z.groups_wide as u32,height:z.rows as u32,data});}
 let packet=guard(||e.encode_frame(&codec_ffv1::Frame{keyframe:true,width:s.width,height:s.height,sample_aspect_ratio:(0,0),planes},true,s.width,s.height))?;
 if !(9..=4*1024*1024).contains(&packet.len())||packet[packet.len()-5]!=0{return Err(bad("FFV1 encoder packet extent or status"))}
 Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(budget,&packet)?,PacketHeader{pts:Some(pts),dts:Some(pts),duration:f.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())
}
struct EncodeSlot{shape:VideoShape,enc:Encoder,budget:MemoryBudget,pending:Option<Packet>,end:bool}
impl CodecBackend<Frame,Packet> for EncodeSlot{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{if self.end{return Err(err(ErrorKind::InvalidState,"FFV1 finished"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}self.pending=Some(encode(self.shape,&self.enc,f,&self.budget)?);Ok(SubmitStatus::Accepted)}
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.pending.take(){Some(p)=>PullOutcome::Item(p),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.pending=None;self.end=false;Ok(())}
}
fn encoder_shape(c:&OpenConfig,fmt:PixelId)->Result<Option<VideoShape>>{
 let Some(s)=shape_for(c,Direction::Encode,fmt) else{return Ok(None)};
 let expected=encoding_configuration(fmt)?;
 Ok(c.stream().extradata().filter(|x|x.as_slice()==expected).map(|_|s))
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if encoder_shape(c,self.1)?.is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let s=encoder_shape(c,self.1)?.ok_or_else(||unsupported("FFV1 configured encode requires canonical extradata"))?;Ok(Box::new(EncodeSlot{shape:s,enc:encoder(self.1)?,budget:self.0.clone(),pending:None,end:false}))}
}
pub fn fixture_encode(fmt:PixelId,w:u32,h:u32,input:&[u8])->Result<Vec<u8>>{
 let s=VideoShape{format:fmt,width:w,height:h};if !shape_ok(s){return Err(unsupported("FFV1 configured shape"))}
 let (prefix,rest)=input.split_at_checked(4).ok_or_else(||bad("FFV1 fixture extradata length"))?;let n=u32::from_be_bytes(prefix.try_into().unwrap()) as usize;
 let (config,raw)=rest.split_at_checked(n).ok_or_else(||bad("FFV1 fixture configured input"))?;if raw.len()!=s.bytes()?{return Err(bad("FFV1 raw extent"))}
 let budget=MemoryBudget::new(32*1024*1024);
 let opts=StreamOptions{time_base:Some(clock()),extradata:Some(SharedBytes::copy_from_slice(&budget,config)?),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(spec(fmt).ok_or_else(||unsupported("FFV1 format"))?.profile.into())),..Default::default()}}),..Default::default()};
 let cfg=OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"ffv1",opts)?,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)?;
 let cat=crate::catalog(&budget)?;let selected=cat.select(&cfg)?;if selected.capability().id()!=spec(fmt).ok_or_else(||unsupported("FFV1 format"))?.enc{return Err(bad("FFV1 incorrect provider"))}let Instance::Encode(mut enc)=selected.open()?.instance else{return Err(bad("FFV1 wrong instance"))};
 let pts=Timestamp::new(0,clock());let f=canonical_frame(s,"ffv1",StreamId(0),Epoch(0),Some(pts),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&budget,raw)?)?;
 use fm_core::codec::{Encoder as _,PushOutcome};
 if !matches!(enc.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(bad("FFV1 fixture submit"))}enc.finish()?;
 let PullOutcome::Item(p)=enc.pull()? else{return Err(bad("FFV1 fixture output"))};if !p.flags().key||p.pts()!=Some(pts)||p.dts()!=Some(pts)||p.duration()!=Some(Timestamp::new(1,clock()))||!matches!(enc.pull()?,PullOutcome::Eof){return Err(bad("FFV1 fixture output metadata/drain"))}Ok(p.payload().as_slice().to_vec())
}
