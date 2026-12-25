//! HEVC Main / Main10 single closed GOP: IDR0, P8, B4, B1, B2, B3, B5, B6, B7, …
//! Seven B pictures per anchor interval, single midpoint B reference; no open GOP.
//! Caller-provided decode/presentation timestamps are validated against POC.
use crate::video::{copy_tight,VideoShape};
use crate::hevc_decode10::{nals,copy_picture};
use fm_core::{Epoch,ErrorKind,Frame,MediaError,MemoryBudget,Packet,Result,SharedBytes,StreamId,TimeBase,Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{FrameRate,MediaParams,CodingHints,ProfileId};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use rusty_h265::{bits::BitReader,nal::{unescape,NalHeader},ps::{parse_vps,parse_sps,parse_pps,Sps,Pps},slice::{parse_slice_header,SliceType},Decoder};
const MAX_PACKET:usize=512*1024;
const MAX_FRAMES:usize=33;
const ID:&str="rusty_h265.hevc.b-pyramid8-single-mid.decode";
const ID10:&str="rusty_h265.hevc.main10-b-pyramid8-single-mid.decode";
const IDWP:&str="rusty_h265.hevc.main-b-pyramid8-single-mid-weighted.decode";
const IDWP10:&str="rusty_h265.hevc.main10-b-pyramid8-single-mid-weighted.decode";
fn hint(pixel:PixelId,weighted:bool)->&'static str{match (pixel==PixelId::Yuv420p10Le,weighted){(true,true)=>"main10-b-pyramid8-single-mid-weighted",(false,true)=>"b-pyramid8-single-mid-weighted",(true,false)=>"main10-b-pyramid8-single-mid",(false,false)=>"b-pyramid8-single-mid"}}
fn id(pixel:PixelId,weighted:bool)->&'static str{match (pixel==PixelId::Yuv420p10Le,weighted){(true,true)=>IDWP10,(false,true)=>IDWP,(true,false)=>ID10,(false,false)=>ID}}
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn internal(m:&'static str)->MediaError{MediaError::new(ErrorKind::Internal,m)}
fn clock()->TimeBase{TimeBase::new(1,25).unwrap()}
fn profile(s:VideoShape)->bool{matches!(s.format,PixelId::Yuv420p8|PixelId::Yuv420p10Le)&&(32..=128).contains(&s.width)&&(32..=128).contains(&s.height)&&s.width%16==0&&s.height%16==0}
fn shape_for(c:&OpenConfig,format:PixelId,weighted:bool)->Option<VideoShape>{
    let s=c.stream();
    if c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||
       s.codec_name()!="hevc"||s.time_base()!=Some(clock())||s.extradata().is_some()||s.codec_tag().is_some()||
       !s.metadata().is_empty()||!s.side_data().is_empty(){return None}
    let p=s.params()?;
    if p.coding!= (CodingHints{profile:Some(ProfileId::Named(hint(format,weighted).into())),..Default::default()}){return None}
    let MediaParams::Video(v)=&p.media else{return None};let z=v.coded?;
    if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
    let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};(shape.format==format&&profile(shape)).then_some(shape)
}
fn rank(i:usize)->usize{if i==0{0}else{((i-1)/8)*8+[8,4,1,2,3,5,6,7][(i-1)%8]}}
struct Header{s:Sps,p:Pps}
fn inspect<'a>(shape:VideoShape,input:&'a[u8],i:usize,old:Option<&Header>,weighted:bool)->Result<(Vec<&'a[u8]>,Option<Header>)>{
    let units=nals(input)?;
    let (ptl,depth)=if shape.format==PixelId::Yuv420p10Le{(2,10)}else{(1,8)};
    if units.iter().any(|nal|NalHeader::parse(nal).is_none_or(|x|x.layer_id!=0||x.temporal_id!=0)){return Err(unsupported("HEVC B layer or temporal-id"))}
    if i==0{
        if units.len()!=4||units.iter().map(|n|(n[0]>>1)&63).collect::<Vec<_>>()!=[32,33,34,20]{return Err(unsupported("HEVC B initial VPS/SPS/PPS/IDR_N_LP only"))}
        if units[..3].iter().any(|n|n.len()>1024){return Err(limit("HEVC B parameter set cap"))}
        let v=parse_vps(&unescape(&units[0][2..]).data).map_err(|_|bad("HEVC B VPS"))?;
        if v.max_layers_minus1!=0||v.max_layer_id!=0||v.max_sub_layers_minus1!=0||v.num_layer_sets_minus1!=0||v.ptl.profile()!=ptl||v.ptl.interlaced_source_flag||v.ordering[0].max_num_reorder_pics!=2||v.ordering[0].max_dec_pic_buffering_minus1>5{return Err(unsupported("HEVC B VPS scope"))}
        let s=parse_sps(&unescape(&units[1][2..]).data).map_err(|_|bad("HEVC B SPS"))?;
        if s.vps_id!=v.id||s.ptl.profile()!=ptl||s.ptl.interlaced_source_flag||s.max_sub_layers_minus1!=0||s.chroma_format_idc!=1||s.bit_depth_luma!=depth||s.bit_depth_chroma!=depth||
            (s.width,s.height)!=(shape.width,shape.height)||s.conf_win!=[0;4]||s.ordering[0].max_num_reorder_pics!=2||s.ordering[0].max_dec_pic_buffering_minus1>5||
            s.range_extension||s.multilayer_extension||s.ext_3d||s.scc_extension||s.long_term_ref_pics_present||s.log2_max_poc_lsb<5{
            return Err(unsupported("HEVC B SPS scope"))
        }
        if let Some(v)=&s.vui{if v.unsupported_display||v.video_full_range_flag||!matches!(v.colour_primaries,0|2)||!matches!(v.transfer_characteristics,0|2)||!matches!(v.matrix_coeffs,0|2)||v.def_disp_win!=[0;4]||
            v.timing_info_present&&(v.num_units_in_tick==0||u64::from(v.time_scale)!=25*u64::from(v.num_units_in_tick)){return Err(unsupported("HEVC B VUI"))}}
        let p=parse_pps(&unescape(&units[2][2..]).data).map_err(|_|bad("HEVC B PPS"))?;
        if p.sps_id!=s.id||p.dependent_slice_segments_enabled||p.tiles_enabled||p.entropy_coding_sync_enabled||p.range_extension||p.multilayer_extension||p.ext_3d||p.scc_extension||p.slice_segment_header_extension_present||p.weighted_pred!=weighted||p.weighted_bipred!=weighted||p.lists_modification_present{return Err(unsupported("HEVC B PPS scope"))}
        let h=NalHeader::parse(units[3]).ok_or_else(||bad("HEVC B IDR header"))?;
        let r=unescape(&units[3][2..]);
        let sh=parse_slice_header(&mut BitReader::new(&r.data),&h,&|id|(id==p.id).then_some((&s,&p)),None).map_err(|_|bad("HEVC B IDR syntax"))?;
        if !sh.first_slice_segment_in_pic||sh.dependent_slice_segment||sh.segment_address!=0||sh.slice_type!=SliceType::I||!sh.pic_output_flag||sh.num_pic_total_curr!=0||!sh.entry_point_offsets.is_empty(){return Err(unsupported("HEVC B single IDR slice"))}
        return Ok((units,Some(Header{s,p})))
    }
    let h=old.ok_or_else(||bad("HEVC B missing initial parameters"))?;
    if units.len()!=1{return Err(unsupported("HEVC B single slice only"))}
    let nh=NalHeader::parse(units[0]).ok_or_else(||bad("HEVC B NAL header"))?;
    let is_p=(i-1)%8==0;
    let is_reference=(i-1)%8<2;
    if nh.nal_type.id()!=if is_reference{1}else{0}{return Err(unsupported("HEVC pyramid requires TRAIL_R anchors/B4 and TRAIL_N B1/B2/B3/B5/B6/B7"))}
    let r=unescape(&units[0][2..]);
    let sh=parse_slice_header(&mut BitReader::new(&r.data),&nh,&|id|(id==h.p.id).then_some((&h.s,&h.p)),None).map_err(|_|bad("HEVC pyramid slice header"))?;
    let poc=rank(i) as i32;
    if sh.slice_type!=if is_p{SliceType::P}else{SliceType::B}||!sh.first_slice_segment_in_pic||sh.dependent_slice_segment||sh.segment_address!=0||
        !sh.pic_output_flag||sh.poc_lsb!=poc as u32||!sh.long_term.is_empty()||!sh.entry_point_offsets.is_empty()||sh.num_ref_idx_l0_active==0||sh.num_ref_idx_l0_active>3||
        sh.ref_pic_list_modification_l0.is_some()||sh.ref_pic_list_modification_l1.is_some()||sh.num_pic_total_curr>5||
        sh.st_rps.neg.len()+sh.st_rps.pos.len()>5||
        sh.st_rps.neg.iter().chain(sh.st_rps.pos.iter()).any(|(delta,_)| {
            let ref_poc=i64::from(poc)+i64::from(*delta);
            ref_poc<0||! (0..i).any(|j|rank(j) as i64==ref_poc&&(j==0||(j-1)%8<2))
        }) {
        return Err(unsupported("HEVC pyramid restricted slice/RPS"))
    }
    if is_p {
        if !sh.st_rps.pos.is_empty()||sh.num_ref_idx_l1_active!=0{return Err(unsupported("HEVC pyramid P active refs"))}
    }else if sh.num_ref_idx_l1_active==0||sh.num_ref_idx_l1_active>3||!sh.st_rps.pos.iter().any(|&(d,used)|d>0&&used){return Err(unsupported("HEVC pyramid B needs forward reference"))}
    if weighted {
        let t=sh.pred_weight.as_ref().ok_or_else(||bad("HEVC pyramid weight table absent"))?;
        if t.l0.len()!=sh.num_ref_idx_l0_active as usize||t.l1.len()!=sh.num_ref_idx_l1_active as usize||t.luma_log2_weight_denom>7||t.chroma_log2_weight_denom>7{return Err(bad("HEVC pyramid weight table scope"));}
    }else if sh.pred_weight.is_some(){return Err(unsupported("HEVC unweighted pyramid profile"));}
    Ok((units,None))
}
struct FactoryImpl(MemoryBudget,PixelId,bool);
struct Session{shape:VideoShape,weighted:bool,budget:MemoryBudget,decoder:Decoder,header:Option<Header>,origin:Option<(StreamId,Epoch,i64)>,sent:usize,emitted:usize,pending:std::collections::VecDeque<Frame>,end:bool,failed:bool}
impl Session{
    fn new(shape:VideoShape,budget:MemoryBudget,weighted:bool)->Self{Self{shape,weighted,budget,decoder:Decoder::new(),header:None,origin:None,sent:0,emitted:0,pending:Default::default(),end:false,failed:false}}
    fn harvest(&mut self,complete:usize)->Result<()>{
        let st=self.decoder.stats;
        if st.errors!=0||st.generated_refs!=0||st.incomplete_pictures!=0||st.skipped_rasl!=0||st.sei_mismatch!=0||st.slices!=self.sent as u64||st.pictures!=complete as u64{return Err(bad("HEVC B incomplete or concealed reconstruction"))}
        while let Ok(f)=self.decoder.next_frame(){
            let (stream,epoch,t0)=self.origin.ok_or_else(||internal("HEVC B lost timeline"))?;
            let t=t0.checked_add(self.emitted as i64).ok_or_else(||bad("HEVC B PTS overflow"))?;
            if self.emitted>=self.sent||f.poc!=self.emitted as i32||f.pts!=Some(t){return Err(bad("HEVC B display order contradicts POC or PTS"))}
            let raw=copy_picture(self.shape,&f)?;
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
        if self.sent>=MAX_FRAMES{return Err(limit("HEVC B frame cap"))}
        let pts=p.pts().ok_or_else(||unsupported("HEVC B requires PTS"))?;let dts=p.dts().ok_or_else(||unsupported("HEVC B requires DTS"))?;
        if pts.base()!=clock()||dts.base()!=clock()||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.flags().key!=(self.sent==0){return Err(unsupported("HEVC B packet attributes"))}
        let origin=self.origin.unwrap_or((p.stream(),p.epoch(),pts.ticks()));
        let t=origin.2;
        if (p.stream(),p.epoch())!=(origin.0,origin.1)||t.checked_add(rank(self.sent) as i64)!=Some(pts.ticks())||
            t.checked_sub(2).and_then(|x|x.checked_add(self.sent as i64))!=Some(dts.ticks())||pts.ticks().checked_add(1).is_none(){return Err(bad("HEVC B PTS/DTS cadence contradicts POC"))}
        let input=p.payload().as_slice();if input.len()>MAX_PACKET{return Err(limit("HEVC B packet cap"))}
        if 2*input.len()+16*self.shape.bytes()?+65536>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit("HEVC B quota"))}
        let (units,update)=guarded(||inspect(self.shape,input,self.sent,self.header.as_ref(),self.weighted))?;
        self.failed=true;
        guarded(||{for nal in units{self.decoder.push_nal(nal,Some(pts.ticks())).map_err(|_|bad("HEVC B decode failed"))?;}Ok(())})?;
        if let Some(h)=update{self.header=Some(h)}
        self.sent+=1;self.origin=Some(origin);
        self.harvest(self.sent-1)?;
        self.failed=false;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{
        if self.failed{return Err(state("HEVC B failed"))}
        Ok(match self.pending.pop_front(){Some(f)=>PullOutcome::Item(f),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})
    }
    fn finish(&mut self)->Result<()>{
        if self.end||self.failed{return Err(state("closed HEVC B decoder"))}
        if self.sent<9||(self.sent-1)%8!=0{return Err(bad("HEVC B incomplete anchor pair"))}
        self.failed=true;guarded(||{self.decoder.flush();Ok(())})?;
        self.harvest(self.sent)?;
        if self.emitted!=self.sent{return Err(bad("HEVC B missing output on drain"))}
        self.end=true;self.failed=false;Ok(())
    }
    fn discard(&mut self,_:Epoch)->Result<()>{*self=Session::new(self.shape,self.budget.clone(),self.weighted);Ok(())}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    for (id,format,weighted) in [(ID,PixelId::Yuv420p8,false),(ID10,PixelId::Yuv420p10Le,false),(IDWP,PixelId::Yuv420p8,true),(IDWP10,PixelId::Yuv420p10Le,true)]{
    b.register(Capability::new(id.into(),"hevc".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.7.3".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(FactoryImpl(budget.clone(),format,weighted))))?;
    }
    Ok(())
}
fn fixture_config(shape:VideoShape,weighted:bool)->Result<OpenConfig>{
    use fm_core::params::{CodecParams,CodedSize,VideoParams};
    use fm_core::provider::BackendPolicy;
    use fm_core::stream::StreamOptions;
    OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"hevc",StreamOptions{
        time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:shape.width,height:shape.height}),pixel_id:Some(shape.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(hint(shape.format,weighted).into())),..Default::default()}}),..Default::default()
    })?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
/// Per decode-order packet record: PTS i64, DTS i64, key byte, u32 AU length,
/// all big-endian. Output records: presentation PTS i64 + tight planar YUV420 (8-bit or LE10).
pub fn fixture_decode(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(PixelId::Yuv420p8,w,h,count,input,false)}
pub fn fixture_decode_main10(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{fixture(PixelId::Yuv420p10Le,w,h,count,input,false)}
pub fn fixture_decode_weighted(w:u32,h:u32,count:usize,input:&[u8],main10:bool)->Result<Vec<u8>>{fixture(if main10{PixelId::Yuv420p10Le}else{PixelId::Yuv420p8},w,h,count,input,true)}
fn fixture(format:PixelId,w:u32,h:u32,count:usize,mut input:&[u8],weighted:bool)->Result<Vec<u8>>{
    use fm_core::codec::{Decoder as _,PushOutcome};
    use fm_core::provider::Instance;
    let shape=VideoShape{width:w,height:h,format};
    if !self::profile(shape)||!(9..=MAX_FRAMES).contains(&count)||(count-1)%8!=0{return Err(unsupported("HEVC B fixture profile/shape/count"));}
    let budget=MemoryBudget::new(16*1024*1024);
    let cat=crate::catalog(&budget)?;
    let c=fixture_config(shape,weighted)?;
    let selected=cat.select(&c)?;
    if selected.capability().id()!=id(format,weighted){return Err(internal("wrong HEVC B provider"));}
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
        if !matches!(dec.push(packet).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(internal("HEVC B unexpected backpressure"));}
        loop{match dec.pull()?{PullOutcome::Item(f)=>append(f)?,PullOutcome::NeedInput=>break,PullOutcome::Eof=>return Err(internal("HEVC B premature EOF"))}}
    }
    if !input.is_empty(){return Err(bad("HEVC B fixture trailing bytes"));}
    dec.finish()?;
    loop{match dec.pull()?{PullOutcome::Item(f)=>append(f)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(internal("HEVC B drain requested input"))}}
    if frames!=count{return Err(bad("HEVC B output frame count"));}
    Ok(out)
}

#[cfg(test)]
mod pyramid_negotiation {
    use super::*;
    #[test]
    fn weighted_gop8_pyramid_exact_provider_and_reset(){
        for format in [PixelId::Yuv420p8,PixelId::Yuv420p10Le] {
            let shape=VideoShape{width:64,height:48,format};
            let cfg=fixture_config(shape,true).unwrap();
            let budget=MemoryBudget::new(1<<20);
            let cat=crate::catalog(&budget).unwrap();
            assert_eq!(cat.select(&cfg).unwrap().capability().id(),id(format,true));
            assert!(shape_for(&cfg,format,false).is_none());
            let mut d=Session::new(shape,budget,true);
            d.discard(Epoch(1)).unwrap();assert!(d.weighted);
        }
    }
    #[test]
    fn exact_pixel_and_named_hint_select_one_b_provider() {
        for (format, expected) in [(PixelId::Yuv420p8, ID), (PixelId::Yuv420p10Le, ID10)] {
            let shape = VideoShape { width: 64, height: 48, format };
            let cfg = fixture_config(shape,false).unwrap();
            let cat = crate::catalog(&MemoryBudget::new(1 << 20)).unwrap();
            assert_eq!(cat.select(&cfg).unwrap().capability().id(), expected);
            let opposite = if format == PixelId::Yuv420p8 { PixelId::Yuv420p10Le } else { PixelId::Yuv420p8 };
            assert!(shape_for(&cfg, opposite,false).is_none());
        }
    }
}
