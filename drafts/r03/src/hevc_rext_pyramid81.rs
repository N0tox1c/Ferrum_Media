//! HEVC Main/Main10/Range Extensions weighted P-only low delay, plus RExt closed GOP4/GOP8 B reference.
//! Uses oxideav strict reconstruction at full native depth; P-only emits each AU immediately, B GOPs drain at finish.
//! Caller-provided decode/presentation timestamps are validated against POC.
use crate::video::{copy_tight,VideoShape};
use crate::hevc_decode10::nals;
use oxideav_h265::sequence::SequenceDecoder;
use fm_core::{Epoch,ErrorKind,Frame,MediaError,MemoryBudget,Packet,Result,SharedBytes,StreamId,TimeBase,Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use rusty_h265::{bits::BitReader,nal::{unescape,NalHeader},ps::{parse_vps,parse_sps,parse_pps,Sps,Pps},slice::{parse_slice_header,SliceType}};
const MAX_PACKET:usize=512*1024;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]enum Gop{Four,Eight,LowDelay}
impl Gop{
 fn step(self)->usize{match self{Self::Four=>4,Self::Eight=>8,Self::LowDelay=>1}}
 fn max(self)->usize{if self==Self::LowDelay{33}else{self.step()*4+1}}
 fn memory_frames(self)->usize{match self{Self::Four=>64,Self::Eight=>96,Self::LowDelay=>24}}
 fn min_poc_bits(self)->u8{match self{Self::Four=>5,Self::Eight=>6,Self::LowDelay=>6}}
 fn reorder(self)->u32{if self==Self::LowDelay{0}else{2}}
 fn rank(self,i:usize)->usize{if i==0{0}else{let j=(i-1)%self.step();((i-1)/self.step())*self.step()+match self{Self::Four=>[4,2,1,3][j],Self::Eight=>[8,4,1,2,3,5,6,7][j],Self::LowDelay=>1}}}
 fn reference(self,i:usize)->bool{i==0||(i-1)%self.step()<2}
}

const FORMATS:[(PixelId,u8,u8,&str,&str);5]=[
 (PixelId::Yuv420p8,1,8,"",""),
 (PixelId::Yuv420p10Le,1,10,"",""),
 (PixelId::Yuv420p12Le,1,12,"rext42012-weighted-pyramid4","oxideav_h265.hevc.rext42012-weighted-pyramid4.decode"),
 (PixelId::Yuv422p10Le,2,10,"rext42210-weighted-pyramid4","oxideav_h265.hevc.rext42210-weighted-pyramid4.decode"),
 (PixelId::Yuv444p12Le,3,12,"rext44412-weighted-pyramid4","oxideav_h265.hevc.rext44412-weighted-pyramid4.decode"),
];
fn info(pixel:PixelId)->Option<&'static(PixelId,u8,u8,&'static str,&'static str)>{FORMATS.iter().find(|f|f.0==pixel)}
fn hint(pixel:PixelId,gop:Gop)->&'static str{if gop==Gop::LowDelay{match pixel{PixelId::Yuv420p8=>"main-weighted-lowdelay",PixelId::Yuv420p10Le=>"main10-weighted-lowdelay",PixelId::Yuv420p12Le=>"rext42012-weighted-lowdelay",PixelId::Yuv422p10Le=>"rext42210-weighted-lowdelay",PixelId::Yuv444p12Le=>"rext44412-weighted-lowdelay",_=>unreachable!()}}else if gop==Gop::Four{info(pixel).unwrap().3}else{match pixel{PixelId::Yuv420p12Le=>"rext42012-weighted-pyramid8",PixelId::Yuv422p10Le=>"rext42210-weighted-pyramid8",PixelId::Yuv444p12Le=>"rext44412-weighted-pyramid8",_=>unreachable!()}}}
fn id(pixel:PixelId,gop:Gop)->&'static str{if gop==Gop::LowDelay{match pixel{PixelId::Yuv420p8=>"oxideav_h265.hevc.main-weighted-lowdelay.decode",PixelId::Yuv420p10Le=>"oxideav_h265.hevc.main10-weighted-lowdelay.decode",PixelId::Yuv420p12Le=>"oxideav_h265.hevc.rext42012-weighted-lowdelay.decode",PixelId::Yuv422p10Le=>"oxideav_h265.hevc.rext42210-weighted-lowdelay.decode",PixelId::Yuv444p12Le=>"oxideav_h265.hevc.rext44412-weighted-lowdelay.decode",_=>unreachable!()}}else if gop==Gop::Four{info(pixel).unwrap().4}else{match pixel{PixelId::Yuv420p12Le=>"oxideav_h265.hevc.rext42012-weighted-pyramid8.decode",PixelId::Yuv422p10Le=>"oxideav_h265.hevc.rext42210-weighted-pyramid8.decode",PixelId::Yuv444p12Le=>"oxideav_h265.hevc.rext44412-weighted-pyramid8.decode",_=>unreachable!()}}}
fn ptl_for(pixel:PixelId)->u8{match pixel{PixelId::Yuv420p8=>1,PixelId::Yuv420p10Le=>2,_=>4}}
fn supports(pixel:PixelId,gop:Gop)->bool{info(pixel).is_some()&&(gop==Gop::LowDelay||ptl_for(pixel)==4)}
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn internal(m:&'static str)->MediaError{MediaError::new(ErrorKind::Internal,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{info(s.format).is_some()&&(32..=128).contains(&s.width)&&(32..=128).contains(&s.height)&&s.width%16==0&&s.height%16==0}
fn shape_for(c:&OpenConfig,format:PixelId,gop:Gop)->Option<VideoShape>{
    let s=c.stream();
    if !supports(format,gop)||c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||
       s.codec_name()!="hevc"||s.time_base()!=Some(clock())||s.extradata().is_some()||s.codec_tag().is_some()||
       !s.metadata().is_empty()||!s.side_data().is_empty(){return None}
    let p=s.params()?;
    if p.coding!= (CodingHints{profile:Some(ProfileId::Named(hint(format,gop).into())),..Default::default()}){return None}
    let MediaParams::Video(v)=&p.media else{return None};let z=v.coded?;
    if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
    let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};(shape.format==format&&profile(shape)).then_some(shape)
}
struct Header{s:Sps,p:Pps}
fn inspect<'a>(shape:VideoShape,input:&'a[u8],i:usize,old:Option<&Header>,gop:Gop)->Result<(Vec<&'a[u8]>,Option<Header>)>{
    let units=nals(input)?;
    let(_,chroma,depth,_,_)=*info(shape.format).ok_or_else(||unsupported("RExt format"))?;let ptl=ptl_for(shape.format);if !supports(shape.format,gop){return Err(unsupported("HEVC format/GOP"))}
    if units.iter().any(|nal|NalHeader::parse(nal).is_none_or(|x|x.layer_id!=0||x.temporal_id!=0)){return Err(unsupported("HEVC B layer or temporal-id"))}
    if i==0{
        if units.len()!=4||units.iter().map(|n|(n[0]>>1)&63).collect::<Vec<_>>()!=[32,33,34,20]{return Err(unsupported("HEVC B initial VPS/SPS/PPS/IDR_N_LP only"))}
        if units[..3].iter().any(|n|n.len()>1024){return Err(limit("HEVC B parameter set cap"))}
        let v=parse_vps(&unescape(&units[0][2..]).data).map_err(|_|bad("HEVC B VPS"))?;
        if v.max_layers_minus1!=0||v.max_layer_id!=0||v.max_sub_layers_minus1!=0||v.num_layer_sets_minus1!=0||v.ptl.profile()!=ptl||v.ptl.interlaced_source_flag||v.ordering[0].max_num_reorder_pics!=gop.reorder()||v.ordering[0].max_dec_pic_buffering_minus1>5{return Err(unsupported("HEVC B VPS scope"))}
        let s=parse_sps(&unescape(&units[1][2..]).data).map_err(|_|bad("HEVC B SPS"))?;
        if s.vps_id!=v.id||s.ptl.profile()!=ptl||s.ptl.interlaced_source_flag||s.max_sub_layers_minus1!=0||s.chroma_format_idc!=chroma||s.bit_depth_luma!=depth||s.bit_depth_chroma!=depth||
            (s.width,s.height)!=(shape.width,shape.height)||s.conf_win!=[0;4]||s.ordering[0].max_num_reorder_pics!=gop.reorder()||s.ordering[0].max_dec_pic_buffering_minus1>5||
            (ptl!=4&&s.range_extension)||s.separate_colour_plane_flag||s.pcm_enabled||s.multilayer_extension||s.ext_3d||s.scc_extension||s.long_term_ref_pics_present||s.log2_max_poc_lsb<gop.min_poc_bits(){
            return Err(unsupported("HEVC B SPS scope"))
        }
        if let Some(v)=&s.vui{if v.unsupported_display||v.video_full_range_flag||!matches!(v.colour_primaries,0|2)||!matches!(v.transfer_characteristics,0|2)||!matches!(v.matrix_coeffs,0|2)||v.def_disp_win!=[0;4]||
            v.timing_info_present&&(v.num_units_in_tick==0||u64::from(v.time_scale)!=25*u64::from(v.num_units_in_tick)){return Err(unsupported("HEVC B VUI"))}}
        let p=parse_pps(&unescape(&units[2][2..]).data).map_err(|_|bad("HEVC B PPS"))?;
        if p.sps_id!=s.id||p.dependent_slice_segments_enabled||p.tiles_enabled||p.entropy_coding_sync_enabled||(ptl!=4&&p.range_extension)||p.cross_component_prediction_enabled||p.chroma_qp_offset_list_enabled||p.multilayer_extension||p.ext_3d||p.scc_extension||p.slice_segment_header_extension_present||!p.weighted_pred||p.weighted_bipred!=(gop!=Gop::LowDelay)||p.lists_modification_present{return Err(unsupported("HEVC B PPS scope"))}
        let h=NalHeader::parse(units[3]).ok_or_else(||bad("HEVC B IDR header"))?;
        let r=unescape(&units[3][2..]);
        let sh=parse_slice_header(&mut BitReader::new(&r.data),&h,&|id|(id==p.id).then_some((&s,&p)),None).map_err(|_|bad("HEVC B IDR syntax"))?;
        if !sh.first_slice_segment_in_pic||sh.dependent_slice_segment||sh.segment_address!=0||sh.slice_type!=SliceType::I||!sh.pic_output_flag||sh.num_pic_total_curr!=0||!sh.entry_point_offsets.is_empty(){return Err(unsupported("HEVC B single IDR slice"))}
        return Ok((units,Some(Header{s,p})))
    }
    let h=old.ok_or_else(||bad("HEVC B missing initial parameters"))?;
    if units.len()!=1{return Err(unsupported("HEVC B single slice only"))}
    let nh=NalHeader::parse(units[0]).ok_or_else(||bad("HEVC B NAL header"))?;
    let is_p=(i-1)%gop.step()==0;
    let is_reference=gop.reference(i);
    if nh.nal_type.id()!=if is_reference{1}else{0}{return Err(unsupported("HEVC pyramid requires TRAIL_R anchors/midpoint and TRAIL_N leaf B"))}
    let r=unescape(&units[0][2..]);
    let sh=parse_slice_header(&mut BitReader::new(&r.data),&nh,&|id|(id==h.p.id).then_some((&h.s,&h.p)),None).map_err(|_|bad("HEVC pyramid slice header"))?;
    let poc=gop.rank(i) as i32;
    if sh.slice_type!=if is_p{SliceType::P}else{SliceType::B}||!sh.first_slice_segment_in_pic||sh.dependent_slice_segment||sh.segment_address!=0||
        !sh.pic_output_flag||sh.poc_lsb!=poc as u32||!sh.long_term.is_empty()||!sh.entry_point_offsets.is_empty()||sh.num_ref_idx_l0_active==0||sh.num_ref_idx_l0_active>3||
        sh.ref_pic_list_modification_l0.is_some()||sh.ref_pic_list_modification_l1.is_some()||sh.num_pic_total_curr>5||
        sh.st_rps.neg.len()+sh.st_rps.pos.len()>5||
        sh.st_rps.neg.iter().chain(sh.st_rps.pos.iter()).any(|(delta,_)| {
            let ref_poc=i64::from(poc)+i64::from(*delta);
            ref_poc<0||! (0..i).any(|j|gop.rank(j) as i64==ref_poc&&gop.reference(j))
        }) {
        return Err(unsupported("HEVC pyramid restricted slice/RPS"))
    }
    if is_p {
        if !sh.st_rps.pos.is_empty()||sh.num_ref_idx_l1_active!=0{return Err(unsupported("HEVC pyramid P active refs"))}
    }else if sh.num_ref_idx_l1_active==0||sh.num_ref_idx_l1_active>3||!sh.st_rps.pos.iter().any(|&(d,used)|d>0&&used){return Err(unsupported("HEVC pyramid B needs forward reference"))}
    {
        let t=sh.pred_weight.as_ref().ok_or_else(||bad("HEVC pyramid weight table absent"))?;
        if t.l0.len()!=sh.num_ref_idx_l0_active as usize||t.l1.len()!=sh.num_ref_idx_l1_active as usize||t.luma_log2_weight_denom>7||t.chroma_log2_weight_denom>7{return Err(bad("HEVC pyramid weight table scope"));}
    }
    Ok((units,None))
}
struct FactoryImpl(MemoryBudget,PixelId,Gop);
struct Session{shape:VideoShape,gop:Gop,budget:MemoryBudget,decoder:SequenceDecoder,header:Option<Header>,origin:Option<(StreamId,Epoch,i64)>,sent:usize,emitted:usize,pending:std::collections::VecDeque<Frame>,end:bool,failed:bool}
impl Session{
    fn new(shape:VideoShape,budget:MemoryBudget,gop:Gop)->Self{Self{shape,gop,budget,decoder:SequenceDecoder::new(),header:None,origin:None,sent:0,emitted:0,pending:Default::default(),end:false,failed:false}}
    fn harvest(&mut self)->Result<()> {
        let mut frames=self.decoder.take_decoded();
        frames.sort_by_key(|f|f.poc);
        if frames.len()!=self.sent-self.emitted{return Err(bad("RExt picture count"))}
        let (stream,epoch,t0)=self.origin.ok_or_else(||internal("RExt timeline"))?;
        let (_,chroma,depth,_,_)=*info(self.shape.format).unwrap();
        for f in frames {
            if f.poc!=self.emitted as i32||!f.output||f.layer_id!=0||f.au_index>=self.sent as u64||self.gop.rank(f.au_index as usize)!=self.emitted{return Err(bad("RExt POC/AU mismatch"))}
            let p=f.output_picture();
            if p.width_luma()!=self.shape.width as usize||p.height_luma()!=self.shape.height as usize||p.chroma_array_type()!=chroma||p.bit_depth_luma()!=depth||p.bit_depth_chroma()!=depth{return Err(bad("RExt pixel layout mismatch"))}
            use oxideav_h265::picture::Plane;
            let mut raw=Vec::new();for plane in [Plane::Luma,Plane::Cb,Plane::Cr]{for v in p.plane(plane){if *v>=1u16<<depth{return Err(bad("RExt sample range"))}if depth==8{raw.push(*v as u8)}else{raw.extend_from_slice(&v.to_le_bytes());}}}
            if raw.len()!=self.shape.bytes()?{return Err(bad("RExt frame extent"))}
            let t=t0.checked_add(self.emitted as i64).ok_or_else(||bad("RExt PTS overflow"))?;
            self.pending.push_back(crate::video::canonical_frame(self.shape,"hevc",stream,epoch,Some(Timestamp::new(t,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&self.budget,&raw)?)?);
            self.emitted+=1;
        }
        Ok(())
    }
}
fn guarded<T>(f:impl FnOnce()->Result<T>)->Result<T>{std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_|bad("HEVC B backend panic"))?}
impl DecodeFactory for FactoryImpl{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c,self.1,self.2).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(Session::new(shape_for(c,self.1,self.2).ok_or_else(||unsupported("HEVC B config"))?,self.0.clone(),self.2)))}
}
impl CodecBackend<Packet,Frame> for Session{
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
        if self.end||self.failed{return Err(state("closed or failed HEVC B decoder"))}
        if !self.pending.is_empty(){return Ok(SubmitStatus::NeedOutput)}
        if self.sent>=self.gop.max(){return Err(limit("HEVC B frame cap"))}
        let pts=p.pts().ok_or_else(||unsupported("HEVC B requires PTS"))?;let dts=p.dts().ok_or_else(||unsupported("HEVC B requires DTS"))?;
        if pts.base()!=clock()||dts.base()!=clock()||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.flags().key!=(self.sent==0){return Err(unsupported("HEVC B packet attributes"))}
        let origin=self.origin.unwrap_or((p.stream(),p.epoch(),pts.ticks()));
        let t=origin.2;
        if (p.stream(),p.epoch())!=(origin.0,origin.1)||t.checked_add(self.gop.rank(self.sent) as i64)!=Some(pts.ticks())||
            t.checked_sub(i64::from(self.gop.reorder())).and_then(|x|x.checked_add(self.sent as i64))!=Some(dts.ticks())||pts.ticks().checked_add(1).is_none(){return Err(bad("HEVC B PTS/DTS cadence contradicts POC"))}
        let input=p.payload().as_slice();if input.len()>MAX_PACKET{return Err(limit("HEVC B packet cap"))}
        if 2*input.len()+self.gop.memory_frames()*self.shape.bytes()?+65536>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit("HEVC B quota"))}
        let (_units,update)=guarded(||inspect(self.shape,input,self.sent,self.header.as_ref(),self.gop))?;
        self.failed=true;
        guarded(||self.decoder.push_annexb(input).map_err(|_|bad("RExt B decode failed")))?;
        if let Some(h)=update{self.header=Some(h)}
        self.sent+=1;self.origin=Some(origin);
        if self.gop==Gop::LowDelay{
            guarded(||self.decoder.flush().map_err(|_|bad("RExt lowdelay AU flush")))?;
            guarded(||self.harvest())?;
        }
        self.failed=false;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{
        if self.failed{return Err(state("HEVC B failed"))}
        Ok(match self.pending.pop_front(){Some(f)=>PullOutcome::Item(f),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})
    }
    fn finish(&mut self)->Result<()>{
        if self.end||self.failed{return Err(state("closed HEVC B decoder"))}
        if self.sent<self.gop.step()+1||(self.sent-1)%self.gop.step()!=0{return Err(bad("HEVC B incomplete anchor pair"))}
        if self.gop.memory_frames()*self.shape.bytes()?+65536>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit("RExt drain memory quota"))}
        self.failed=true;guarded(||self.decoder.flush().map_err(|_|bad("RExt flush")))?;
        self.decoder.release_references();
        guarded(||self.harvest())?;
        if self.emitted!=self.sent{return Err(bad("HEVC B missing output on drain"))}
        self.end=true;self.failed=false;Ok(())
    }
    fn discard(&mut self,_:Epoch)->Result<()>{*self=Session::new(self.shape,self.budget.clone(),self.gop);Ok(())}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    for (format,_,_,_,_) in FORMATS{for gop in [Gop::Four,Gop::Eight,Gop::LowDelay]{if !supports(format,gop){continue}b.register(Capability::new(id(format,gop).into(),"hevc".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.0.15".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(FactoryImpl(budget.clone(),format,gop))))?;}}
    Ok(())
}
fn fixture_config(shape:VideoShape,gop:Gop)->Result<OpenConfig>{
    use fm_core::params::{CodecParams,CodedSize,VideoParams};
    use fm_core::provider::BackendPolicy;
    use fm_core::stream::StreamOptions;
    OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"hevc",StreamOptions{
        time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:shape.width,height:shape.height}),pixel_id:Some(shape.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(hint(shape.format,gop).into())),..Default::default()}}),..Default::default()
    })?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
/// Per decode-order packet record: PTS i64, DTS i64, key byte, u32 AU length,
/// all big-endian. Output records: presentation PTS i64 + tight planar LE10/12 YUV.
pub fn fixture_decode(name:&str,w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture_decode_mode(name,w,h,count,input,false)}
pub fn fixture_decode_main_lowdelay(name:&str,w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{let f=match name{"4208"=>PixelId::Yuv420p8,"42010"=>PixelId::Yuv420p10Le,_=>return Err(unsupported("HEVC Main profile"))};fixture(f,w,h,count,input,Gop::LowDelay)}
pub fn fixture_decode_lowdelay(name:&str,w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{let f=match name{"42012"=>PixelId::Yuv420p12Le,"42210"=>PixelId::Yuv422p10Le,"44412"=>PixelId::Yuv444p12Le,_=>return Err(unsupported("RExt profile"))};fixture(f,w,h,count,input,Gop::LowDelay)}
pub fn fixture_decode_mode(name:&str,w:u32,h:u32,count:usize,input:&[u8],gop8:bool)->Result<Vec<u8>>{let f=match name{"42012"=>PixelId::Yuv420p12Le,"42210"=>PixelId::Yuv422p10Le,"44412"=>PixelId::Yuv444p12Le,_=>return Err(unsupported("RExt profile"))};fixture(f,w,h,count,input,if gop8{Gop::Eight}else{Gop::Four})}
fn fixture(format:PixelId,w:u32,h:u32,count:usize,mut input:&[u8],gop:Gop)->Result<Vec<u8>>{
    use fm_core::codec::{Decoder as _,PushOutcome};
    use fm_core::provider::Instance;
    let shape=VideoShape{width:w,height:h,format};
    if !self::profile(shape)||!supports(format,gop)||!(gop.step()+1..=gop.max()).contains(&count)||(count-1)%gop.step()!=0{return Err(unsupported("HEVC B fixture profile/shape/count"));}
    let budget=MemoryBudget::new(16*1024*1024);
    let cat=crate::catalog(&budget)?;
    let c=fixture_config(shape,gop)?;
    let selected=cat.select(&c)?;
    if selected.capability().id()!=id(format,gop){return Err(internal("wrong HEVC B provider"));}
    let Instance::Decode(mut dec)=selected.open()?.instance else{return Err(internal("missing HEVC B decoder"));};
    let mut out=Vec::new();
    let mut frames=0usize;
    let mut append=|f:Frame|->Result<()>{
        let pts=f.pts().ok_or_else(||internal("HEVC B lost PTS"))?;
        if f.duration()!=Some(Timestamp::new(1,clock()))||pts.base()!=clock(){return Err(internal("HEVC B output clock"));}
        let Frame::Video(v)=f else{return Err(internal("HEVC B non-video frame"));};
        out.extend_from_slice(&pts.ticks().to_be_bytes());out.extend_from_slice(&copy_tight(&v,shape)?);
        frames+=1;Ok(())
    };
    for _ in 0..count {
        let header=input.get(..21).ok_or_else(||bad("HEVC B fixture packet header"))?;
        let pts=i64::from_be_bytes(header[..8].try_into().unwrap());
        let dts=i64::from_be_bytes(header[8..16].try_into().unwrap());
        let key=match header[16]{0=>false,1=>true,_=>return Err(bad("HEVC B fixture key flag"))};
        let n=u32::from_be_bytes(header[17..21].try_into().unwrap())as usize;
        if n>MAX_PACKET{return Err(limit("HEVC B fixture AU size"));}
        let au=input.get(21..21+n).ok_or_else(||bad("HEVC B fixture AU extent"))?;
        input=&input[21+n..];
        let packet=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,au)?,PacketHeader{
            pts:Some(Timestamp::new(pts,clock())),dts:Some(Timestamp::new(dts,clock())),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()
        },Default::default())?;
        let replay=(gop==Gop::LowDelay).then(||packet.clone());
        if !matches!(dec.push(packet).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(internal("HEVC B unexpected backpressure"));}
        if let Some(replay)=replay{
            let PushOutcome::NeedOutput(returned)=dec.push(replay.clone()).map_err(|e|e.error)?else{return Err(bad("RExt lowdelay failed backpressure"))};
            if returned.pts()!=replay.pts()||returned.dts()!=replay.dts()||returned.payload().as_slice()!=replay.payload().as_slice(){return Err(bad("RExt lowdelay ownership mismatch"))}
            let PullOutcome::Item(f)=dec.pull()?else{return Err(bad("RExt lowdelay missing immediate frame"))};
            append(f)?;
            if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(bad("RExt lowdelay excess picture"))}
        }else{loop{match dec.pull()?{PullOutcome::Item(f)=>append(f)?,PullOutcome::NeedInput=>break,PullOutcome::Eof=>return Err(internal("HEVC B premature EOF"))}}}
    }
    if !input.is_empty(){return Err(bad("HEVC B fixture trailing bytes"));}
    dec.finish()?;
    loop{match dec.pull()?{PullOutcome::Item(f)=>append(f)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(internal("HEVC B drain requested input"))}}
    if frames!=count{return Err(bad("HEVC B output frame count"));}
    Ok(out)
}

#[cfg(test)]mod tests{
 use super::*;
 #[test]fn gop8_exact_order_and_bounds(){
  let g=Gop::Eight;
  assert_eq!((0..9).map(|i|g.rank(i)).collect::<Vec<_>>(),[0,8,4,1,2,3,5,6,7]);
  assert_eq!((0..17).filter(|&i|g.reference(i)).collect::<Vec<_>>(),[0,1,2,9,10]);
  let mut p=(0..g.max()).map(|i|g.rank(i)).collect::<Vec<_>>();p.sort_unstable();assert_eq!(p,(0..g.max()).collect::<Vec<_>>());
  assert_eq!(g.max(),33);assert_eq!(Gop::Four.max(),17);assert_eq!(Gop::LowDelay.max(),33);assert_eq!(Gop::LowDelay.reorder(),0);assert!((0..33).all(|i|Gop::LowDelay.rank(i)==i&&Gop::LowDelay.reference(i)));
  let b=MemoryBudget::new(1<<20);let s=VideoShape{width:128,height:128,format:PixelId::Yuv444p12Le};
  let mut d=Session::new(s,b.clone(),g);
  let p=Packet::new(StreamId(1),Epoch(1),SharedBytes::copy_from_slice(&b,&[0,0,1,0x28,1]).unwrap(),PacketHeader{pts:Some(Timestamp::new(0,clock())),dts:Some(Timestamp::new(-2,clock())),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default()).unwrap();
  assert!(d.submit(&p).is_err());assert_eq!(d.sent,0);assert!(!d.failed);
 }
 #[test]fn rext_profiles_and_reset(){
  for(format,_,_,_,_)in FORMATS{for gop in [Gop::Four,Gop::Eight,Gop::LowDelay]{
   if !supports(format,gop){continue}
   let shape=VideoShape{width:64,height:48,format};
   let b=MemoryBudget::new(16<<20);
   let cfg=fixture_config(shape,gop).unwrap();
   assert_eq!(crate::catalog(&b).unwrap().select(&cfg).unwrap().capability().id(),id(format,gop));
   assert!(shape_for(&cfg,format,if gop==Gop::Four{Gop::Eight}else{Gop::Four}).is_none());
   for (other,_,_,_,_)in FORMATS{if format!=other{assert!(shape_for(&cfg,other,gop).is_none());}}
   let mut d=Session::new(shape,b.clone(),gop);
   let packet=|pts,dts,key,ep|Packet::new(StreamId(3),Epoch(ep),SharedBytes::copy_from_slice(&b,&[0,0,1,0x28,1]).unwrap(),PacketHeader{pts:Some(Timestamp::new(pts,clock())),dts:Some(Timestamp::new(dts,clock())),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default()).unwrap();
   assert!(d.submit(&packet(-3,-3-i64::from(gop.reorder())+1,true,2)).is_err());
   assert!(d.submit(&packet(-3,-3-i64::from(gop.reorder()),false,2)).is_err());
   assert!(d.submit(&packet(-3,-3-i64::from(gop.reorder()),true,2)).is_err());
   assert_eq!(d.sent,0);assert!(!d.failed);assert!(d.finish().is_err());
   assert!(matches!(d.receive().unwrap(),PullOutcome::NeedInput));
   d.discard(Epoch(3)).unwrap();assert_eq!(d.sent,0);assert!(d.origin.is_none());
  }}
 }
}
