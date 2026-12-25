//! Bounded CPU HEVC Main/Main10, native 8/10-bit 4:2:0, one complete,
//! independent IDR per Annex-B packet. No inter-picture state, fields, tiles,
//! WPP, or dynamic configuration. User-data prefix SEI is opaque; packet timing
//! remains caller-owned. Uses admitted, strict-counter-patched rusty_h265.
use crate::video::{canonical_frame, VideoShape};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder,Direction,DecodeFactory,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase};
use rusty_h265::{bits::BitReader,nal::{NalHeader,unescape},ps::{parse_vps,parse_sps,parse_pps,Vps,Sps,Pps},slice::parse_slice_header};

const MAX_PACKET:usize=512*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn profile(s:VideoShape)->bool{matches!(s.format,PixelId::Yuv420p8|PixelId::Yuv420p10Le)&&(16..=640).contains(&s.width)&&(16..=480).contains(&s.height)&&s.width%2==0&&s.height%2==0}

pub(crate) fn user_sei(rbsp:&[u8])->Result<()>{
    let mut at=0;let mut msgs=0;
    while let Some(&v)=rbsp.get(at){
        at+=1;
        if v==128&&msgs>0&&at==rbsp.len(){return Ok(());}
        if v!=5{return Err(unsupported("HEVC prefix SEI must be user-data unregistered"));}
        let mut size=0usize;
        loop {
            let b=*rbsp.get(at).ok_or_else(||bad("HEVC truncated SEI"))?;at+=1;
            size=size.checked_add(b as usize).ok_or_else(||bad("HEVC SEI size overflow"))?;
            if b!=255{break;}
        }
        if size<16||size>rbsp.len()-at{return Err(bad("HEVC SEI payload extent"));}
        at+=size;msgs+=1;
    }
    Err(bad("HEVC SEI missing trailing bits"))
}
pub(crate) fn nals(input:&[u8])->Result<Vec<&[u8]>>{
    if input.is_empty()||input.len()>MAX_PACKET{return Err(bad("HEVC packet extent"));}
    let mut at=0;let mut out=Vec::new();
    while at<input.len(){
        let start=if input[at..].starts_with(&[0,0,0,1]){4}else if input[at..].starts_with(&[0,0,1]){3}else{return Err(bad("HEVC Annex-B alignment"));};
        let off=at+start;
        if off+2>=input.len(){return Err(bad("HEVC missing NAL body"));}
        let mut end=input[off+2..].windows(3).position(|w|w==[0,0,1]).map_or(input.len(),|i|off+2+i);
        if end!=input.len(){while end>off+2&&input[end-1]==0{end-=1;}}
        let nal=&input[off..end];if nal.len()<3||out.len()>=8{return Err(bad("HEVC NAL count or extent"));}
        let mut zeros=0;
        for (i,&v) in nal[2..].iter().enumerate(){
            if zeros==2{
                if v<=2{return Err(bad("HEVC unescaped NAL delimiter"));}
                if v==3{
                    if nal.get(i+3).is_none_or(|&b|b>3){return Err(bad("HEVC invalid emulation prevention"));}
                    zeros=0;continue;
                }
            }
            zeros=if v==0 {zeros+1}else{0};
        }
        out.push(nal);at=end;
    }
    Ok(out)
}
fn coded_geometry(shape:VideoShape,s:&Sps)->bool{
    let w=shape.width.next_multiple_of(8);let h=shape.height.next_multiple_of(8);
    s.width==w&&s.height==h&&s.conf_win==[0,(w-shape.width)/2,0,(h-shape.height)/2]
}
pub(crate) fn validate(shape:VideoShape,input:&[u8])->Result<Vec<&[u8]>>{
    if !profile(shape){return Err(unsupported("HEVC geometry outside profile"));}
    let (ptl,depth)=if shape.format==PixelId::Yuv420p10Le {(2,10)} else {(1,8)};
    let units=nals(input)?;
    let (mut vps,mut sps,mut pps):(Option<Vps>,Option<Sps>,Option<Pps>)=(None,None,None);
    let (mut sei,mut idr)=(false,false);
    for &nal in &units {
        let hdr=NalHeader::parse(nal).ok_or_else(||bad("HEVC NAL header"))?;
        if hdr.layer_id!=0||hdr.temporal_id!=0||idr{return Err(unsupported("HEVC NAL layers/order"));}
        let r=unescape(&nal[2..]);
        match hdr.nal_type.id(){
            32 if vps.is_none()=>{
                let v=parse_vps(&r.data).map_err(|_|bad("HEVC VPS syntax"))?;
                if v.max_layers_minus1!=0||v.max_layer_id!=0||v.max_sub_layers_minus1!=0||v.num_layer_sets_minus1!=0||v.ptl.profile()!=ptl||v.ptl.interlaced_source_flag||v.ordering[0].max_num_reorder_pics!=0||v.ordering[0].max_dec_pic_buffering_minus1>5{return Err(unsupported("HEVC VPS profile/layers/reorder"));}
                vps=Some(v);
            }
            33 if vps.is_some()&&sps.is_none()=>{
                let s=parse_sps(&r.data).map_err(|_|bad("HEVC SPS syntax"))?;
                if Some(s.vps_id)!=vps.as_ref().map(|v|v.id)||s.ptl.profile()!=ptl||s.ptl.interlaced_source_flag||s.max_sub_layers_minus1!=0||s.chroma_format_idc!=1||s.bit_depth_luma!=depth||s.bit_depth_chroma!=depth||!coded_geometry(shape,&s)||s.ordering[0].max_num_reorder_pics!=0||s.ordering[0].max_dec_pic_buffering_minus1>5||s.range_extension||s.multilayer_extension||s.ext_3d||s.scc_extension||s.long_term_ref_pics_present{
                    return Err(unsupported("HEVC SPS geometry/depth/profile/reorder"));
                }
                if let Some(v)=&s.vui {
                    if v.unsupported_display || v.video_full_range_flag || !matches!(v.colour_primaries,0|2)||!matches!(v.transfer_characteristics,0|2)||!matches!(v.matrix_coeffs,0|2)||v.def_disp_win!=[0;4]||v.timing_info_present&&(v.num_units_in_tick==0||v.time_scale==0){return Err(unsupported("HEVC unsupported VUI display/clock")); }
                }
                sps=Some(s);
            }
            34 if sps.is_some()&&pps.is_none()=>{
                let p=parse_pps(&r.data).map_err(|_|bad("HEVC PPS syntax"))?;
                if Some(p.sps_id)!=sps.as_ref().map(|s|s.id)||p.dependent_slice_segments_enabled||p.tiles_enabled||p.entropy_coding_sync_enabled||p.range_extension||p.multilayer_extension||p.ext_3d||p.scc_extension||p.slice_segment_header_extension_present{return Err(unsupported("HEVC PPS tiles/WPP/extension/dependent slices"));}
                pps=Some(p);
            }
            39 if pps.is_some()&&!sei=>{user_sei(&r.data)?;sei=true;}
            19|20 if pps.is_some()=>{
                let s=sps.as_ref().ok_or_else(||bad("HEVC missing SPS"))?;let p=pps.as_ref().ok_or_else(||bad("HEVC missing PPS"))?;
                let lookup=|id:u8|(id==p.id).then_some((s,p));
                let sh=parse_slice_header(&mut BitReader::new(&r.data),&hdr,&lookup,None).map_err(|_|bad("HEVC slice header"))?;
                if !sh.first_slice_segment_in_pic||sh.dependent_slice_segment||sh.segment_address!=0||!sh.slice_type.is_intra()||!sh.pic_output_flag||sh.num_pic_total_curr!=0||!sh.entry_point_offsets.is_empty(){return Err(unsupported("HEVC one independent I-slice required"));}
                idr=true;
            }
            _=>return Err(unsupported("HEVC unsupported NAL or order")),
        }
    }
    if !idr{return Err(bad("HEVC no IDR slice"));}
    Ok(units)
}
fn decode_picture(shape:VideoShape,input:&[u8])->Result<Vec<u8>>{
    let units=validate(shape,input)?;
    // The dependency patch disables environment-controlled ablation/trace and
    // counts partially reconstructed pictures before any fill/concealment.
    let mut d=rusty_h265::Decoder::new();
    for nal in units {d.push_nal(nal,None).map_err(|_|bad("HEVC reconstruction failed"))?;}
    d.flush();
    if d.stats.errors!=0||d.stats.generated_refs!=0||d.stats.incomplete_pictures!=0||d.stats.pictures!=1||d.stats.slices!=1{return Err(bad("HEVC incomplete/reconstructed count mismatch"));}
    let f=d.next_frame().map_err(|_|bad("HEVC no reconstructed picture"))?;
    if d.next_frame().is_ok(){return Err(bad("HEVC unexpected second picture"));}
    copy_picture(shape,&f)
}
pub(crate) fn copy_picture(shape:VideoShape,f:&rusty_h265::Frame)->Result<Vec<u8>>{
    let p=&f.picture;let w=shape.width as usize;let h=shape.height as usize;
    let depth=if shape.format==PixelId::Yuv420p10Le {10} else {8};
    if f.width!=w||f.height!=h||p.crop!=(0,0,w,h)||p.bit_depth_luma!=depth||p.bit_depth_chroma!=depth||p.chroma_format_idc!=1{return Err(bad("HEVC reconstructed extent/depth"));}
    let (cw,ch)=(w.next_multiple_of(8),h.next_multiple_of(8));
    let mut out=Vec::with_capacity(shape.bytes()?);
    for (plane,(pw,ph,cw,ch)) in p.planes.iter().zip([(w,h,cw,ch),(w/2,h/2,cw/2,ch/2),(w/2,h/2,cw/2,ch/2)]){
        if plane.width!=cw||plane.height!=ch||plane.stride<cw{return Err(bad("HEVC plane geometry"));}
        for y in 0..ph{
            let row=plane.data.get(y*plane.stride..y*plane.stride+pw).ok_or_else(||bad("HEVC plane extent"))?;
            for &v in row{
                if depth==10{
                    if v>1023{return Err(bad("HEVC Main10 sample out of range"));}
                    out.extend_from_slice(&v.to_le_bytes());
                }else{out.push(u8::try_from(v).map_err(|_|bad("HEVC 8-bit sample out of range"))?);}
            }
        }
    }
    Ok(out)
}
fn shape_for(cfg:&OpenConfig)->Option<VideoShape>{
    let s=cfg.stream();
    if cfg.direction()!=Direction::Decode||cfg.threads()!=1||cfg.options().is_some()||s.kind()!=MediaKind::Video||s.codec_name()!="hevc"||s.extradata().is_some()||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None;}
    let p=s.params()?;if p.coding!=Default::default(){return None;}
    let MediaParams::Video(v)=&p.media else{return None};let sz=v.coded?;
    let sh=VideoShape{width:sz.width,height:sz.height,format:v.pixel_id?};profile(sh).then_some(sh)
}
struct FactoryImpl(MemoryBudget);
struct Session{shape:VideoShape,budget:MemoryBudget,clock:Option<TimeBase>,pending:Option<Frame>,end:bool}
impl DecodeFactory for FactoryImpl{
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{Ok(if shape_for(cfg).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,cfg:&OpenConfig)->Result<Box<DecodeBackend>>{
        Ok(Box::new(Session{shape:shape_for(cfg).ok_or_else(||unsupported("unsupported HEVC shape"))?,budget:self.0.clone(),clock:cfg.stream().time_base(),pending:None,end:false}))
    }
}
impl CodecBackend<Packet,Frame> for Session{
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
        if self.end{return Err(MediaError::new(ErrorKind::InvalidState,"closed HEVC decoder"));}
        if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput);}
        if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.dts().is_some_and(|x|Some(x)!=p.pts())||[p.pts(),p.duration()].into_iter().flatten().any(|t|Some(t.base())!=self.clock){return Err(unsupported("HEVC packet metadata/timing"));}
        if self.shape.bytes()?>self.budget.limit().saturating_sub(self.budget.used()){return Err(MediaError::new(ErrorKind::ResourceLimit,"HEVC output quota"));}
        let raw=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||decode_picture(self.shape,p.payload().as_slice())))
            .map_err(|_|bad("HEVC provider failed during reconstruction or syntax validation"))??;
        self.pending=Some(canonical_frame(self.shape,"hevc",p.stream(),p.epoch(),p.pts(),p.duration(),SharedBytes::copy_from_slice(&self.budget,&raw)?)?);Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(f)=>PullOutcome::Item(f),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.end=false;self.pending=None;Ok(())}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new("rust.rusty_h265.hevc.decode".into(),"hevc".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.7.3".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(FactoryImpl(budget.clone()))))?;
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::{StreamId,Timestamp,packet::PacketHeader};
    fn shape()->VideoShape{VideoShape{width:32,height:32,format:PixelId::Yuv420p8}}
    // Ordinary 32x32 black x265 Main IDR; encoder's optional user-data SEI stripped.
    fn au()->Vec<u8>{
        let s="0000000140010c01ffff01600000030090000003000003001e9280900000000142010101600000030090000003000003001ea042085964ab932bc05a020000030002000003003210000000014401c173d0890000012801af1d80ee238fffd899e0";
        s.as_bytes().chunks_exact(2).map(|p|u8::from_str_radix(std::str::from_utf8(p).unwrap(),16).unwrap()).collect()
    }
    #[test]fn conformance_window_exact_right_bottom() {
        let sh=VideoShape{width:30,height:26,..shape()};
        let raw=au();let n=nals(&raw).unwrap();
        let mut s=parse_sps(&unescape(&n[1][2..]).data).unwrap();
        assert!(!coded_geometry(sh,&s));s.conf_win=[0,1,0,3];assert!(coded_geometry(sh,&s));
        s.conf_win=[1,0,0,3];assert!(!coded_geometry(sh,&s));
        s.conf_win=[0,1,3,0];assert!(!coded_geometry(sh,&s));
        s.conf_win=[0,1,0,3];s.width=40;assert!(!coded_geometry(sh,&s));
    }
    #[test]fn main10_rejects_main8_without_converting() {
        let sh=VideoShape{format:PixelId::Yuv420p10Le,..shape()};
        assert!(profile(sh));assert_eq!(sh.bytes().unwrap(),3072);
        assert!(decode_picture(sh,&au()).is_err());
    }
    #[test]fn ordinary_idr_reconstruction_and_strict_extent(){
        let raw=decode_picture(shape(),&au()).unwrap();assert_eq!(raw.len(),1536);
        assert!(raw[..1024].iter().all(|&x|x==16));assert!(raw[1024..].iter().all(|&x|x==128));
        assert!(decode_picture(VideoShape{width:64,..shape()},&au()).is_err());
        assert!(decode_picture(shape(),&[]).is_err());
        assert!(decode_picture(shape(),&au()[..20]).is_err());
        assert!(decode_picture(shape(),&[au(),au()].concat()).is_err());
    }
    #[test]fn submit_backpressure_drain_reset_timing_and_budget(){
        let clock=TimeBase::new(1,25).unwrap();let pts=Some(Timestamp::new(-4,clock));let duration=Some(Timestamp::new(1,clock));
        let p=Packet::new(StreamId(3),Epoch(1),SharedBytes::copy_from_slice(&MemoryBudget::new(512),&au()).unwrap(),PacketHeader{pts,dts:pts,duration,..Default::default()},Default::default()).unwrap();
        let mut s=Session{shape:shape(),budget:MemoryBudget::new(1536),clock:Some(clock),pending:None,end:false};
        assert_eq!(s.submit(&p).unwrap(),SubmitStatus::Accepted);assert_eq!(s.submit(&p).unwrap(),SubmitStatus::NeedOutput);
        s.finish().unwrap();
        let PullOutcome::Item(frame)=s.receive().unwrap()else{panic!("missing frame")};
        assert_eq!(frame.pts(),pts);assert_eq!(frame.duration(),duration);assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
        assert!(s.submit(&p).is_err());s.discard(Epoch(2)).unwrap();
        assert_eq!(s.submit(&p).unwrap_err().kind,ErrorKind::ResourceLimit);
        drop(frame);assert_eq!(s.submit(&p).unwrap(),SubmitStatus::Accepted);
    }
}
