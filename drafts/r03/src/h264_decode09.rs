//! Narrow bounded self-contained Baseline/Main/High 4:2:0 8-bit IDR decoder, one complete
//! Annex-B access unit per packet. No inter prediction/reorder/partial slices.
//! The admitted crate supplies actual inverse transform/reconstruction.
use crate::video::{canonical_frame, VideoShape};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder,Direction,DecodeFactory,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase};
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
const MAX_PACKET:usize=512*1024;
fn profile(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&(16..=640).contains(&s.width)&&(16..=480).contains(&s.height)&&s.width%2==0&&s.height%2==0}

struct Bits{raw:Vec<u8>,n:usize}
impl Bits {
    fn new(nal:&[u8])->Result<Self>{
        let mut raw=Vec::new();let mut zeros=0;
        for (i,&v) in nal.iter().enumerate(){
            if zeros==2 {
                if v<=2{return Err(bad("unescaped AVC delimiter"));}
                if v==3{
                    if nal.get(i+1).is_none_or(|&b|b>3){return Err(bad("invalid AVC emulation prevention"));}
                    zeros=0;continue;
                }
            }
            zeros=if v==0 {zeros+1}else{0};raw.push(v);
        }
        Ok(Self{raw,n:0})
    }
    fn read(&mut self,n:usize)->Result<u32>{
        if n>32||self.n+n>self.raw.len()*8{return Err(bad("truncated AVC syntax"));}
        let v=(self.n..self.n+n).fold(0,|v,i|v<<1|u32::from((self.raw[i/8]>>(7-i%8))&1)); self.n+=n; Ok(v)
    }
    fn ue(&mut self)->Result<u32>{let mut z=0;while self.read(1)?==0{z+=1;if z>20{return Err(unsupported("AVC syntax prefix exceeds limit"));}} Ok((1<<z)-1+self.read(z)?)}
    fn se(&mut self)->Result<i32>{let v=self.ue()? as i32;Ok(if v%2==0{-(v/2)}else{(v+1)/2})}
}
fn validate(shape:VideoShape,input:&[u8])->Result<()> {
    if !profile(shape){return Err(unsupported("H264 unsupported geometry"));}
    if input.is_empty()||input.len()>MAX_PACKET{return Err(bad("AVC packet extent"));}
    let mut high=false; let mut cabac=false; let mut at=0; let (mut sps,mut pps,mut idr,mut sei)=(None,None,false,false);
    while at<input.len(){
        let start=if input[at..].starts_with(&[0,0,0,1]){4}else if input[at..].starts_with(&[0,0,1]){3}else{return Err(bad("Annex B alignment"));};
        let off=at+start;let header=*input.get(off).ok_or_else(||bad("missing NAL"))?;
        let mut end=input[off+1..].windows(3).position(|w|w==[0,0,1]).map_or(input.len(),|i|off+1+i);
        if end!=input.len(){while end>off+1&&input[end-1]==0{end-=1;}}
        let body=&input[off+1..end];if body.is_empty()||header&128!=0||idr{return Err(bad("unexpected NAL after IDR or invalid header"));}
        let mut b=Bits::new(body)?;
        match header&31{
            7 if sps.is_none()&&pps.is_none()&&header&96!=0 =>{
                let profile_id=b.read(8)?;let flags=b.read(8)?;let level=b.read(8)?;
                if level>31||flags&3!=0||!matches!(profile_id,66|77|100)||(profile_id==66&&flags&0x40==0){return Err(unsupported("AVC profile/level"));}
                let id=b.ue()?;
                cabac=profile_id!=66;high=profile_id==100;
                if profile_id==100&&(b.ue()?!=1||b.ue()?!=0||b.ue()?!=0||b.read(1)?!=0||b.read(1)?!=0){return Err(unsupported("AVC High requires non-scaling 8-bit 4:2:0"));}
                let log_frame=b.ue()?;let poc=b.ue()?;
                if id>31||log_frame>12{return Err(bad("AVC SPS id/frame bits"));}
                if poc==0{if b.ue()?>12{return Err(bad("AVC POC bits"));}}else if poc!=2{return Err(unsupported("AVC POC type"));}
                if b.ue()?>1||b.read(1)?!=0{return Err(unsupported("AVC reference profile"));}
                let w=b.ue()?+1;let h=b.ue()?+1;
                if w>40||h>30||b.read(1)?!=1{return Err(unsupported("AVC coded geometry or field picture"));}
                b.read(1)?;
                let (mut width,mut height)=(w*16,h*16);
                if b.read(1)?!=0{
                    if !cabac{return Err(unsupported("AVC baseline crop"));}
                    let (left,right,top,bottom)=(b.ue()?,b.ue()?,b.ue()?,b.ue()?);
                    if left!=0||top!=0||right>=8||bottom>=8{return Err(unsupported("AVC crop window"));}
                    width-=2*right;height-=2*bottom;
                }
                if (width,height)!=(shape.width,shape.height){return Err(unsupported("AVC display geometry mismatch"));}
                // Reject display/colour changes; timing remains caller-owned.
                if b.read(1)?!=0 {
                    if b.read(1)?!=0&&b.read(8)?!=1{return Err(unsupported("AVC non-square SAR"));}
                    if b.read(1)?!=0{return Err(unsupported("AVC overscan"));}
                    if b.read(1)?!=0{return Err(unsupported("AVC explicit signal/color metadata"));}
                    if b.read(1)?!=0{return Err(unsupported("AVC explicit chroma locations"));}
                    // VUI clock is not used to invent packet timestamps.
                    if b.read(1)?!=0{
                        if b.read(32)?==0||b.read(32)?==0{return Err(bad("AVC zero VUI clock"));}
                        b.read(1)?;
                    }
                    if b.read(1)?!=0||b.read(1)?!=0{return Err(unsupported("AVC HRD timing"));}
                    if b.read(1)?!=0{return Err(unsupported("AVC picture structure timing"));}
                    if b.read(1)?!=0{
                        b.read(1)?;
                        for _ in 0..4{if b.ue()?>16{return Err(unsupported("AVC bitstream restriction"));}}
                        if b.ue()?!=0||b.ue()?>1{return Err(unsupported("AVC reorder or DPB restriction"));}
                    }
                }
                // Validate SPS trailing bits, to avoid silently admitting another syntax.
                if b.read(1)?!=1||b.read((8-b.n%8)%8)?!=0||b.n!=b.raw.len()*8{
                    return Err(bad("AVC SPS trailing bits"));
                }
                sps=Some(id);
            }
            8 if sps.is_some()&&pps.is_none()&&header&96!=0=>{
                let id=b.ue()?;if id>255||Some(b.ue()?)!=sps||b.read(1)?!=u32::from(cabac)||b.read(1)?!=0||b.ue()?!=0{
                    return Err(unsupported("AVC entropy mode, field POC or slice groups"));
                }
                if cabac{
                    // No slice groups, redundant pictures or custom scaling lists.
                    if b.ue()?>31||b.ue()?>31{return Err(unsupported("AVC PPS reference defaults"));}
                    b.read(1)?;if b.read(2)?>2{return Err(bad("AVC weighted bipred mode"));}
                    if !(-26..=25).contains(&b.se()?)||!(-26..=25).contains(&b.se()?)||!(-12..=12).contains(&b.se()?){return Err(unsupported("AVC PPS QP range"));}
                    b.read(1)?;b.read(1)?;if b.read(1)?!=0{return Err(unsupported("AVC redundant picture"));}
                    let trail=b.raw.len()*8-b.n;
                    let trailer_only=trail<=8&&(b.n..b.raw.len()*8).all(|i|((b.raw[i/8]>>(7-i%8))&1)==u8::from(i==b.n));
                    if !trailer_only {
                        if !high{return Err(unsupported("AVC Main PPS extension"));}
                        b.read(1)?;if b.read(1)?!=0||!(-12..=12).contains(&b.se()?){return Err(unsupported("AVC PPS scaling list or QP offset"));}
                    }
                    if b.read(1)?!=1||b.read((8-b.n%8)%8)?!=0||b.n!=b.raw.len()*8{return Err(bad("AVC PPS trailing bits"));}
                }
                pps=Some(id);
            }
            6 if pps.is_some()&&header&96==0&&!sei=>{
                // One x264-style opaque unregistered user-data SEI; no timing SEI.
                if b.raw.first()!=Some(&5){return Err(unsupported("AVC unsupported SEI"));}
                let mut pos=1;let mut size=0usize;
                loop{let v=*b.raw.get(pos).ok_or_else(||bad("truncated SEI"))?;pos+=1;size+=usize::from(v);if v!=255{break;}}
                if size<16||b.raw.get(pos+size..)!=Some(&[128][..]){return Err(bad("AVC SEI extent"));}
                sei=true;
            },
            5 if pps.is_some()&&header&96!=0=>{
                if b.ue()?!=0||!matches!(b.ue()?,2|7)||Some(b.ue()?)!=pps{
                    return Err(unsupported("AVC requires one complete IDR I-slice"));
                }
                idr=true;
            }
            _=>return Err(unsupported("AVC unexpected NAL type/order")),
        }
        at=end;
    }
    if !idr{return Err(bad("AVC no IDR"));}
    Ok(())
}
fn decode_picture(shape:VideoShape,input:&[u8])->Result<Vec<u8>>{
    validate(shape,input)?;
    let f=rusty_h264::Decoder::new().decode(input).map_err(|_|bad("AVC reconstruction failed"))?.ok_or_else(||bad("AVC incomplete picture"))?;
    if f.width as u32!=shape.width||f.height as u32!=shape.height{return Err(bad("AVC reconstructed geometry mismatch"));}
    let y_size=shape.width as usize*shape.height as usize;
    if f.y.len()!=y_size||f.u.len()!=y_size/4||f.v.len()!=y_size/4{return Err(bad("AVC noncanonical plane geometry"));}
    let mut out=Vec::with_capacity(shape.bytes()?);
    out.extend_from_slice(&f.y);out.extend_from_slice(&f.u);out.extend_from_slice(&f.v);
    if out.len()!=shape.bytes()?{return Err(bad("AVC reconstructed plane extent mismatch"));}
    Ok(out)
}
fn shape_for(cfg:&OpenConfig)->Option<VideoShape>{
    let s=cfg.stream();
    if cfg.direction()!=Direction::Decode||cfg.threads()!=1||cfg.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="h264"||s.extradata().is_some()||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None;}
    let p=s.params()?;if p.coding!=Default::default(){return None;}
    let MediaParams::Video(v)=&p.media else{return None};let sz=v.coded?;
    let sh=VideoShape{width:sz.width,height:sz.height,format:v.pixel_id?};profile(sh).then_some(sh)
}
struct FactoryImpl(MemoryBudget);
struct Session{shape:VideoShape,budget:MemoryBudget,clock:Option<TimeBase>,pending:Option<Frame>,end:bool}
impl DecodeFactory for FactoryImpl{
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{Ok(if shape_for(cfg).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,cfg:&OpenConfig)->Result<Box<DecodeBackend>>{
        Ok(Box::new(Session{shape:shape_for(cfg).ok_or_else(||unsupported("unsupported AVC shape"))?,budget:self.0.clone(),clock:cfg.stream().time_base(),pending:None,end:false}))
    }
}
impl CodecBackend<Packet,Frame> for Session{
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
        if self.end{return Err(MediaError::new(ErrorKind::InvalidState,"closed AVC decoder"));}
        if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput);}
        if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.dts().is_some_and(|x|Some(x)!=p.pts())||[p.pts(),p.duration()].into_iter().flatten().any(|t|Some(t.base())!=self.clock){return Err(unsupported("AVC packet metadata/timing"));}
        if self.shape.bytes()?>self.budget.limit().saturating_sub(self.budget.used()){return Err(MediaError::new(ErrorKind::ResourceLimit,"AVC output quota"));}
        let raw=decode_picture(self.shape,p.payload().as_slice())?;
        self.pending=Some(canonical_frame(self.shape,"h264",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&raw)?)?);Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.end=false;self.pending=None;Ok(())}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new("rust.rusty_h264.h264.decode".into(),"h264".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.17.4".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(FactoryImpl(budget.clone()))))?;
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::{StreamId,Timestamp,packet::PacketHeader};
    fn shape()->VideoShape{VideoShape{width:16,height:16,format:PixelId::Yuv420p8}}
    // x264-generated black 16x16 IDR with its opaque encoder SEI removed.
    fn au()->Vec<u8>{
        let s="000000016742c00addec0440000003004000000c83c489e00000000168ce0fc800000165888404bfffff0f4500012fbf80";
        s.as_bytes().chunks_exact(2).map(|p|u8::from_str_radix(std::str::from_utf8(p).unwrap(),16).unwrap()).collect()
    }
    #[test]fn cropped_main_high_cabac_idr_geometry_and_rejections(){
        // Independently encoded black 30x30, cropped from 32x32; unregistered SEI removed.
        for hex in ["00000001674d400ada25eab011000003000100000300320f1226a00000000168ef0f2c80000000016588840afffef6737c0a6b6db0952c5598ff","000000016764000aacb44bd56022000003000200000300641e244d400000000168ef0f2c8b000000016588840afffef6737c0a6b6db0952c5598ff"]{
            let au:Vec<_>=hex.as_bytes().chunks_exact(2).map(|p|u8::from_str_radix(std::str::from_utf8(p).unwrap(),16).unwrap()).collect();
            let shape=VideoShape{width:30,height:30,format:PixelId::Yuv420p8};
            let raw=decode_picture(shape,&au).unwrap();
            assert!(raw[..900].iter().all(|&x|x==16));assert!(raw[900..].iter().all(|&x|x==128));
            assert!(decode_picture(VideoShape{width:32,..shape},&au).is_err());
            let mut nonidr=au.clone();let idx=nonidr.windows(5).position(|w|w==[0,0,0,1,0x65]).unwrap()+4;
            nonidr[idx]=0x61;assert!(validate(shape,&nonidr).is_err());
        }
    }
    #[test]fn ordinary_idr_reconstruction_and_extent(){
        let raw=decode_picture(shape(),&au()).unwrap();assert_eq!(raw.len(),384);
        assert!(raw[..256].iter().all(|&x|x==16));assert!(raw[256..].iter().all(|&x|x==128));
        assert!(decode_picture(VideoShape{width:32,..shape()},&au()).is_err());
        assert!(decode_picture(shape(),&[]).is_err());
        assert!(decode_picture(shape(),&au()[..20]).is_err());
        assert!(decode_picture(shape(),&[au(),au()].concat()).is_err());
    }
    #[test]fn independent_picture_submit_backpressure_drain_reset(){
        let clock=TimeBase::new(1,25).unwrap();let pts=Some(Timestamp::new(-4,clock));let duration=Some(Timestamp::new(1,clock));
        let p=Packet::new(StreamId(3),Epoch(1),SharedBytes::copy_from_slice(&MemoryBudget::new(512),&au()).unwrap(),PacketHeader{pts,dts:pts,duration,..Default::default()},Default::default()).unwrap();
        let mut s=Session{shape:shape(),budget:MemoryBudget::new(384),clock:Some(clock),pending:None,end:false};
        assert_eq!(s.submit(&p).unwrap(),SubmitStatus::Accepted);assert_eq!(s.submit(&p).unwrap(),SubmitStatus::NeedOutput);
        s.finish().unwrap();
        let PullOutcome::Item(frame)=s.receive().unwrap()else{panic!("missing frame")};
        assert_eq!(frame.pts(),pts);assert_eq!(frame.duration(),duration);assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
        assert!(s.submit(&p).is_err());s.discard(Epoch(2)).unwrap();
        assert_eq!(s.submit(&p).unwrap_err().kind,ErrorKind::ResourceLimit);
        drop(frame);assert_eq!(s.submit(&p).unwrap(),SubmitStatus::Accepted);
    }
}
