//! Separate explicit extended canonical VVC 10-bit intra profile.
//! No generic VVC stream interoperability or Main10 normative guarantee.
use crate::video::VideoShape;
use fm_core::{layout::PixelId,ErrorKind,MediaError,Result};
use oxideav_h266::{reconstruct::PictureBuffer,encoder_pipeline::encode_idr_with_residuals};
fn err(kind:ErrorKind,msg:&'static str)->MediaError{MediaError::new(kind,msg)}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Yuv420p10Le&&matches!((s.width,s.height),(64,128)|(128,64)|(128,128))}
pub fn encode(s:VideoShape,input:&[u8])->Result<Vec<u8>>{
    if !supported(s){return Err(err(ErrorKind::Unsupported,"VVC intra canonical geometry"))}
    if input.len()!=s.bytes()?{return Err(err(ErrorKind::InvalidData,"VVC intra input extent"))}
    let mut samples=Vec::with_capacity(input.len()/2);
    for p in input.chunks_exact(2){
        let v=u16::from_le_bytes([p[0],p[1]]);
        if v>1023{return Err(err(ErrorKind::InvalidData,"VVC intra noncanonical sample"))}
        samples.push(v);
    }
    let(w,h)=(s.width as usize,s.height as usize);let n=w*h;
    let bytes=std::panic::catch_unwind(||->Result<Vec<u8>>{
        let mut f=PictureBuffer::yuv420_filled_bd(w,h,512,10);
        for y in 0..h{for x in 0..w{f.luma.set(x,y,samples[y*w+x]).map_err(|_|err(ErrorKind::Internal,"VVC luma geometry"))?;}}
        for y in 0..h/2{for x in 0..w/2{let i=y*w/2+x;
           f.cb.set(x,y,samples[n+i]).map_err(|_|err(ErrorKind::Internal,"VVC Cb geometry"))?;
           f.cr.set(x,y,samples[n+n/4+i]).map_err(|_|err(ErrorKind::Internal,"VVC Cr geometry"))?;
        }}
        let (au,_)=encode_idr_with_residuals(&f,12).map_err(|_|err(ErrorKind::Internal,"VVC intra encode"))?;
        Ok(au)
    }).map_err(|_|err(ErrorKind::Internal,"VVC backend panic"))??;
    if bytes.is_empty()||bytes.len()>packet_cap(s){return Err(err(ErrorKind::ResourceLimit,"VVC intra output cap"))}
    if !bytes.starts_with(prefix(s)?){return Err(err(ErrorKind::Internal,"VVC extended output parameter syntax"));}
    Ok(bytes)
}

use oxideav_h266::{nal::find_start_code,reconstruct::PicturePlane,stream::StreamDecoder};
fn packet_cap(s:VideoShape)->usize{(s.width as usize)*(s.height as usize)*4}
fn prefix(s:VideoShape)->Result<&'static [u8]>{Ok(match (s.width,s.height){
    (64,128)=>&[0x00,0x00,0x00,0x01,0x00,0x71,0x10,0x00,0x00,0x03,0x02,0x5a,0x80,0x00,0x40,0x00,0x00,0x00,0x01,0x00,0x79,0x00,0x0c,0x00,0x82,0x02,0x04,0x62,0x02,0xdc,0x3d,0x30,0x30,0x10,0x40,0x00,0x20,0x00,0x00,0x00,0x01,0x00,0x81,0x00,0x00,0x41,0x01,0x02,0x26,0x18,0x20,0x00,0x00,0x00,0x01,0x00,0x99,0x88,0x00,0xb8,0x00,0x00,0x00,0x01,0x00,0x41],
    (128,64)=>&[0x00,0x00,0x00,0x01,0x00,0x71,0x10,0x00,0x00,0x03,0x02,0x5a,0x80,0x00,0x40,0x00,0x00,0x00,0x01,0x00,0x79,0x00,0x0c,0x00,0x40,0x81,0x04,0x62,0x02,0xdc,0x3d,0x30,0x30,0x10,0x40,0x00,0x20,0x00,0x00,0x00,0x01,0x00,0x81,0x00,0x00,0x20,0x40,0x82,0x26,0x18,0x20,0x00,0x00,0x00,0x01,0x00,0x99,0x88,0x00,0xb8,0x00,0x00,0x00,0x01,0x00,0x41],
    (128,128)=>&[0x00,0x00,0x00,0x01,0x00,0x71,0x10,0x00,0x00,0x03,0x02,0x5a,0x80,0x00,0x40,0x00,0x00,0x00,0x01,0x00,0x79,0x00,0x0c,0x00,0x40,0x80,0x81,0x18,0x80,0xb7,0x0f,0x4c,0x0c,0x04,0x10,0x00,0x08,0x00,0x00,0x00,0x01,0x00,0x81,0x00,0x00,0x20,0x40,0x40,0x89,0x86,0x08,0x00,0x00,0x00,0x01,0x00,0x99,0x88,0x00,0xb8,0x00,0x00,0x00,0x01,0x00,0x41],
    _=>return Err(err(ErrorKind::Unsupported,"VVC extended geometry")),
})}
pub fn decode(input:&[u8],s:VideoShape)->Result<Vec<u8>>{
    if !supported(s){return Err(err(ErrorKind::Unsupported,"VVC canonical decoder geometry"))}
    let prefix=prefix(s)?;
    if input.len()>packet_cap(s){return Err(err(ErrorKind::ResourceLimit,"VVC canonical packet cap"))}
    if input.len()<prefix.len()+4||!input.starts_with(prefix)||
        find_start_code(input,prefix.len()).is_some(){
        return Err(err(ErrorKind::InvalidData,"VVC canonical one-IDR syntax"))
    }
    let out=std::panic::catch_unwind(||->Result<Vec<u8>>{
        let mut d=StreamDecoder::new();
        let mut picture=None;
        let mut multiple=false;
        d.decode_annex_b(input,&mut|p|{
            if picture.is_some(){multiple=true;}else{picture=Some(p);}
        }).map_err(|_|err(ErrorKind::InvalidData,"VVC IDR entropy decode failed"))?;
        let p=picture.ok_or_else(||err(ErrorKind::InvalidData,"VVC IDR missing reconstruction"))?;
        if multiple||!p.output_flag||p.crop!=(0,0,s.width as usize,s.height as usize)||p.chroma_format_idc!=1||p.bit_depth!=10||p.poc!=0{
            return Err(err(ErrorKind::InvalidData,"VVC IDR unexpected reconstruction"))
        }
        let mut bytes=Vec::with_capacity(s.bytes()?);
        let (w,h)=(s.width as usize,s.height as usize);
        for (plane,w,h) in [(p.frame.luma,w,h),(p.frame.cb,w/2,h/2),(p.frame.cr,w/2,h/2)]{
            append_plane(&mut bytes,&plane,w,h)?;
        }
        if bytes.len()!=s.bytes()?{return Err(err(ErrorKind::InvalidData,"VVC decoded extent"))}
        Ok(bytes)
    }).map_err(|_|err(ErrorKind::InvalidData,"VVC decode backend panic"))??;
    Ok(out)
}
fn append_plane(out:&mut Vec<u8>,p:&PicturePlane,w:usize,h:usize)->Result<()>{
    if (p.width,p.height,p.bit_depth)!=(w,h,10)||p.stride<w||p.stride.checked_mul(h)!=Some(p.samples.len()){
        return Err(err(ErrorKind::InvalidData,"VVC decoded plane geometry"))
    }
    for y in 0..h{
        for &v in &p.samples[y*p.stride..y*p.stride+w]{
            if v>1023{return Err(err(ErrorKind::InvalidData,"VVC decoded sample precision"))}
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    Ok(())
}

use crate::video::{canonical_frame,copy_tight};
use fm_core::{Epoch,Frame,MemoryBudget,Packet,SharedBytes,StreamId,TimeBase,Timestamp,StreamDesc};
use fm_core::codec::{PullOutcome,SubmitStatus,Encoder,Decoder,PushOutcome};
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{ProfileId,MediaParams,CodecParams,CodedSize,VideoParams,CodingHints};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,EncodeFactory,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
use fm_core::stream::StreamOptions;
const ENC:&str="oxideav-h266.vvc.extended-intra.encode";
const DEC:&str="oxideav-h266.vvc.extended-intra.decode";
fn shape_for(cfg:&OpenConfig,direction:Direction)->Option<VideoShape>{
    let s=cfg.stream();
    if s.kind()!=MediaKind::Video||s.codec_name()!="vvc"||cfg.direction()!=direction||cfg.threads()!=1
        ||cfg.options().is_some()||s.extradata().is_some()||s.codec_tag().is_some()
        ||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
    let p=s.params()?;
    if p.coding.level.is_some()||p.coding.bitrate_bps.is_some()||
        !matches!(&p.coding.profile,Some(ProfileId::Named(name)) if name=="extended-intra"){return None}
    let MediaParams::Video(v)=&p.media else{return None};
    if v.nominal_fps.is_some(){return None}
    let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
    (supported(shape)&&shape.bytes().is_ok()).then_some(shape)
}
#[derive(Clone)]struct Native(MemoryBudget);
struct Slot<O,F>{pending:Option<O>,ended:bool,map:F}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F>{
    fn submit(&mut self, input:&I)->Result<SubmitStatus>{
        if self.ended{return Err(err(ErrorKind::InvalidState,"closed VVC extended session"));}
        if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput);}
        self.pending=Some((self.map)(input)?);Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<O>>{Ok(match self.pending.take(){Some(o)=>PullOutcome::Item(o),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.ended=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.ended=false;self.pending=None;Ok(())}
}
fn timing(pts:Option<Timestamp>,duration:Option<Timestamp>,clock:Option<TimeBase>)->Result<()>{
    if [pts,duration].into_iter().flatten().any(|t|Some(t.base())!=clock){return Err(err(ErrorKind::Unsupported,"VVC extended time base"));}
    Ok(())
}
impl DecodeFactory for Native{
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{Ok(if shape_for(cfg,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,cfg:&OpenConfig)->Result<Box<DecodeBackend>>{
        let shape=shape_for(cfg,Direction::Decode).ok_or_else(||err(ErrorKind::Unsupported,"VVC extended decode shape"))?;
        let budget=self.0.clone();let clock=cfg.stream().time_base();
        Ok(Box::new(Slot{pending:None,ended:false,map:move|packet:&Packet|{
            if packet.flags().corrupt||packet.flags().discard||!packet.metadata().is_empty()||!packet.side_data().is_empty(){return Err(err(ErrorKind::Unsupported,"VVC extended packet attributes"));}
            if packet.dts().is_some_and(|x|Some(x)!=packet.pts()){return Err(err(ErrorKind::Unsupported,"VVC extended DTS differs from PTS"));}
            timing(packet.pts(),packet.duration(),clock)?;
            if shape.bytes()?>budget.limit().saturating_sub(budget.used()){return Err(err(ErrorKind::ResourceLimit,"VVC decoded payload quota"));}
            let out=decode(packet.payload().as_slice(),shape)?;
            canonical_frame(shape,"vvc",packet.stream(),packet.epoch(),packet.pts(),packet.duration(),SharedBytes::copy_from_slice(&budget,&out)?)
        }}))
    }
}
impl EncodeFactory for Native{
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{Ok(if shape_for(cfg,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,cfg:&OpenConfig)->Result<Box<EncodeBackend>>{
        let shape=shape_for(cfg,Direction::Encode).ok_or_else(||err(ErrorKind::Unsupported,"VVC extended encode shape"))?;
        let budget=self.0.clone();let clock=cfg.stream().time_base();
        Ok(Box::new(Slot{pending:None,ended:false,map:move|frame:&Frame|{
            let Frame::Video(video)=frame else{return Err(err(ErrorKind::Unsupported,"VVC extended requires CPU video"));};
            if video.presentation().is_some()||video.desc().color!=crate::video::color_for("vvc")||!frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(err(ErrorKind::Unsupported,"VVC extended frame attributes"));}
            timing(frame.pts(),frame.duration(),clock)?;
            if packet_cap(shape)>budget.limit().saturating_sub(budget.used()){return Err(err(ErrorKind::ResourceLimit,"VVC extended packet quota"));}
            let out=encode(shape,&copy_tight(video,shape)?)?;
            Packet::new(frame.stream(),frame.epoch(),SharedBytes::copy_from_slice(&budget,&out)?,
                PacketHeader{pts:frame.pts(),duration:frame.duration(),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())
        }}))
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new(ENC.into(),"vvc".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,"0.0.10".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;
    b.register(Capability::new(DEC.into(),"vvc".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.0.10".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;
    Ok(())
}
fn fixture_config(s:VideoShape,direction:Direction)->Result<OpenConfig>{
    let clock=TimeBase::new(1,25)?;
    OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"vvc",StreamOptions{
        time_base:Some(clock),params:Some(CodecParams{media:MediaParams::Video(VideoParams{
            coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:None}),
            coding:CodingHints{profile:Some(ProfileId::Named("extended-intra".into())),..Default::default()}}),..Default::default()})?,
            direction,BackendPolicy::Exact(Provider::NativeRust),1)
}
pub fn fixture(action:&str,w:u32,h:u32,input:&[u8])->Result<Vec<u8>>{
    let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p10Le};
    if !supported(s){return Err(err(ErrorKind::Unsupported,"VVC extended fixture shape"))}
    let direction=match action{"vvc-extended-encode"=>Direction::Encode,"vvc-extended-decode"=>Direction::Decode,_=>return Err(err(ErrorKind::Unsupported,"VVC extended action"))};
    let budget=MemoryBudget::new(16*1024*1024);let cfg=fixture_config(s,direction)?;
    let c=crate::catalog(&budget)?;let selected=c.select(&cfg)?;
    let clock=TimeBase::new(1,25)?;let pts=Some(Timestamp::new(-3,clock));let duration=Some(Timestamp::new(1,clock));
    if selected.capability().id()!=if direction==Direction::Encode{ENC}else{DEC}{return Err(err(ErrorKind::Internal,"wrong VVC extended provider"))}
    match selected.open()?.instance{
        Instance::Encode(mut enc)=>{
            let f=canonical_frame(s,"vvc",StreamId(0),Epoch(0),pts,duration,SharedBytes::copy_from_slice(&budget,input)?)?;
            if !matches!(enc.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(err(ErrorKind::Internal,"VVC extended encode push"))}
            enc.finish()?;let PullOutcome::Item(p)=enc.pull()? else{return Err(err(ErrorKind::Internal,"VVC extended missing packet"))};
            if p.pts()!=pts||p.duration()!=duration||!p.flags().key{return Err(err(ErrorKind::Internal,"VVC extended packet timing"))}
            if !matches!(enc.pull()?,PullOutcome::Eof){return Err(err(ErrorKind::Internal,"VVC extended encode drain"))}
            Ok(p.payload().as_slice().to_vec())
        }
        Instance::Decode(mut dec)=>{
            let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,input)?,PacketHeader{pts,duration,..Default::default()},Default::default())?;
            if !matches!(dec.push(p).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(err(ErrorKind::Internal,"VVC extended decode push"))}
            dec.finish()?;let PullOutcome::Item(f)=dec.pull()? else{return Err(err(ErrorKind::Internal,"VVC extended missing frame"))};
            fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&f)?;
            if f.pts()!=pts||f.duration()!=duration{return Err(err(ErrorKind::Internal,"VVC extended frame timing"))}
            let Frame::Video(v)=f else{return Err(err(ErrorKind::Internal,"VVC extended output media"))};
            if !matches!(dec.pull()?,PullOutcome::Eof){return Err(err(ErrorKind::Internal,"VVC extended decode drain"))}
            copy_tight(&v,s)
        }
    }
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn registry_and_profile(){
        let s=VideoShape{width:128,height:64,format:PixelId::Yuv420p10Le};
        let raw=[0,2].repeat(s.bytes().unwrap()/2);
        let pkt=fixture("vvc-extended-encode",s.width,s.height,&raw).unwrap();
        assert_eq!(fixture("vvc-extended-decode",s.width,s.height,&pkt).unwrap(),raw);
        assert!(fixture("vvc-extended-decode",64,128,&pkt).is_err());
        assert!(!supported(VideoShape{width:64,height:64,..s}));
    }
}
