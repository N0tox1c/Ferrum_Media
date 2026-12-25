//! Structured H.265 Annex-B HEVC trace subset (ITU-T H.265 §7.3):
//! single layer/sublayer Main/Main10 progressive 4:2:0, stable in-band
//! VPS/SPS/PPS, one independent IDR/TRAIL slice per packet. Parameter-set
//! prefixes (profile, geometry, crop, depth, reorder, coding configuration),
//! full bounded nonextension VPS/PPS, AUD and slice prefix through POC.
//! Remaining SPS VUI/RPS, slice entropy and SEI payload are not traced.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use crate::trace_avc86::{Bits,Field};
use rusty_h265::{nal::unescape,ps::{parse_vps,parse_sps,parse_pps}};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid/unsupported HEVC trace header profile")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"HEVC trace extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale HEVC trace session")}
const COMPAT:[&str;32]=[
 "general_profile_compatibility_flag[0]","general_profile_compatibility_flag[1]","general_profile_compatibility_flag[2]","general_profile_compatibility_flag[3]",
 "general_profile_compatibility_flag[4]","general_profile_compatibility_flag[5]","general_profile_compatibility_flag[6]","general_profile_compatibility_flag[7]",
 "general_profile_compatibility_flag[8]","general_profile_compatibility_flag[9]","general_profile_compatibility_flag[10]","general_profile_compatibility_flag[11]",
 "general_profile_compatibility_flag[12]","general_profile_compatibility_flag[13]","general_profile_compatibility_flag[14]","general_profile_compatibility_flag[15]",
 "general_profile_compatibility_flag[16]","general_profile_compatibility_flag[17]","general_profile_compatibility_flag[18]","general_profile_compatibility_flag[19]",
 "general_profile_compatibility_flag[20]","general_profile_compatibility_flag[21]","general_profile_compatibility_flag[22]","general_profile_compatibility_flag[23]",
 "general_profile_compatibility_flag[24]","general_profile_compatibility_flag[25]","general_profile_compatibility_flag[26]","general_profile_compatibility_flag[27]",
 "general_profile_compatibility_flag[28]","general_profile_compatibility_flag[29]","general_profile_compatibility_flag[30]","general_profile_compatibility_flag[31]"];
#[derive(Clone,Copy,Debug,Eq,PartialEq)]struct Vps{id:u32,profile:u32}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]struct Sps{id:u32,vps:u32,profile:u32,poc:usize,w:u32,h:u32}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]struct Pps{id:u32,sps:u32,output:bool}
fn header(r:&mut Bits)->Result<u32>{
 r.expect("forbidden_zero_bit",1,0)?;let t=r.u("nal_unit_type",6)?;r.expect("nuh_layer_id",6,0)?;r.expect("nuh_temporal_id_plus1",3,1)?;Ok(t)
}
fn ptl(r:&mut Bits)->Result<u32>{
 r.expect("general_profile_space",2,0)?;r.u("general_tier_flag",1)?;let profile=r.u("general_profile_idc",5)?;
 if !matches!(profile,1|2){return Err(bad())}for name in COMPAT{r.u(name,1)?;}
 r.expect("general_progressive_source_flag",1,1)?;r.expect("general_interlaced_source_flag",1,0)?;
 r.u("general_non_packed_constraint_flag",1)?;r.expect("general_frame_only_constraint_flag",1,1)?;
 // The 44 reserved/constraint bits differ by profile compatibility;
 // full parameter-set validation is also performed via native provider.
 r.raw(32)?;r.raw(12)?;
 if r.u("general_level_idc",8)?==0{return Err(bad())}Ok(profile)
}
fn ordering(r:&mut Bits,prefix:&str)->Result<()>{
 let names=if prefix=="vps"{["vps_sub_layer_ordering_info_present_flag","vps_max_dec_pic_buffering_minus1[0]","vps_max_num_reorder_pics[0]","vps_max_latency_increase_plus1[0]"]}else{["sps_sub_layer_ordering_info_present_flag","sps_max_dec_pic_buffering_minus1[0]","sps_max_num_reorder_pics[0]","sps_max_latency_increase_plus1[0]"]};
 r.u(names[0],1)?;let buffer=r.ue(names[1])?;let reorder=r.ue(names[2])?;if buffer>15||reorder>buffer{return Err(bad())}r.ue(names[3])?;Ok(())
}
fn vps(r:&mut Bits,n:&[u8])->Result<Vps>{
 let id=r.u("vps_video_parameter_set_id",4)?;r.expect("vps_base_layer_internal_flag",1,1)?;r.expect("vps_base_layer_available_flag",1,1)?;
 r.expect("vps_max_layers_minus1",6,0)?;r.expect("vps_max_sub_layers_minus1",3,0)?;r.expect("vps_temporal_id_nesting_flag",1,1)?;
 r.expect("vps_reserved_0xffff_16bits",16,65535)?;let profile=ptl(r)?;ordering(r,"vps")?;
 r.expect("vps_max_layer_id",6,0)?;if r.ue("vps_num_layer_sets_minus1")?!=0{return Err(bad())}
 r.expect("vps_timing_info_present_flag",1,0)?;r.expect("vps_extension_flag",1,0)?;
 if r.p!=r.stop(){return Err(bad())}r.trailing()?;
 let v=parse_vps(&unescape(&n[2..]).data).map_err(|_|bad())?;
 if u32::from(v.id)!=id||v.ptl.profile()!=profile as u8||v.max_layers_minus1!=0||v.max_layer_id!=0||v.max_sub_layers_minus1!=0{return Err(bad())}
 Ok(Vps{id,profile})
}
fn sps(r:&mut Bits,n:&[u8],v:Vps)->Result<Sps>{
 let vid=r.u("sps_video_parameter_set_id",4)?;if vid!=v.id{return Err(bad())}
 r.expect("sps_max_sub_layers_minus1",3,0)?;r.expect("sps_temporal_id_nesting_flag",1,1)?;
 let profile=ptl(r)?;if profile!=v.profile{return Err(bad())}
 let id=r.ue("sps_seq_parameter_set_id")?;if id>15||r.ue("chroma_format_idc")?!=1{return Err(bad())}
 let w=r.ue("pic_width_in_luma_samples")?;let h=r.ue("pic_height_in_luma_samples")?;
 if !(16..=4096).contains(&w)||!(16..=4096).contains(&h)||w%2!=0||h%2!=0{return Err(bad())}
 if r.u("conformance_window_flag",1)?==1{let x=r.ue("conf_win_left_offset")?+r.ue("conf_win_right_offset")?;let y=r.ue("conf_win_top_offset")?+r.ue("conf_win_bottom_offset")?;if x*2>=w||y*2>=h{return Err(bad())}}
 let dl=r.ue("bit_depth_luma_minus8")?;let dc=r.ue("bit_depth_chroma_minus8")?;
 if !matches!((profile,dl,dc),(1,0,0)|(2,2,2)){return Err(bad())}
 let poc=r.ue("log2_max_pic_order_cnt_lsb_minus4")?;if poc>12{return Err(bad())}ordering(r,"sps")?;
 for name in ["log2_min_luma_coding_block_size_minus3","log2_diff_max_min_luma_coding_block_size","log2_min_luma_transform_block_size_minus2","log2_diff_max_min_luma_transform_block_size","max_transform_hierarchy_depth_inter","max_transform_hierarchy_depth_intra"]{if r.ue(name)?>6{return Err(bad())}}
 r.expect("scaling_list_enabled_flag",1,0)?;r.u("amp_enabled_flag",1)?;r.u("sample_adaptive_offset_enabled_flag",1)?;r.expect("pcm_enabled_flag",1,0)?;
 // A zero SPS RPS count is the admitted profile; slice RPS is opaque.
 if r.ue("num_short_term_ref_pic_sets")?!=0{return Err(bad())}
 r.expect("long_term_ref_pics_present_flag",1,0)?;r.u("sps_temporal_mvp_enabled_flag",1)?;r.u("strong_intra_smoothing_enabled_flag",1)?;r.u("vui_parameters_present_flag",1)?;
 let s=parse_sps(&unescape(&n[2..]).data).map_err(|_|bad())?;
 if u32::from(s.id)!=id||u32::from(s.vps_id)!=vid||s.ptl.profile()!=profile as u8||s.width!=w||s.height!=h||s.chroma_format_idc!=1||u32::from(s.bit_depth_luma)!=8+dl||u32::from(s.bit_depth_chroma)!=8+dc||s.max_sub_layers_minus1!=0||s.range_extension||s.multilayer_extension||s.ext_3d||s.scc_extension||s.long_term_ref_pics_present{return Err(bad())}
 Ok(Sps{id,vps:vid,profile,poc:(poc+4)as usize,w,h})
}
fn pps(r:&mut Bits,n:&[u8],s:Sps)->Result<Pps>{
 let id=r.ue("pps_pic_parameter_set_id")?;let sid=r.ue("pps_seq_parameter_set_id")?;if id>63||sid!=s.id{return Err(bad())}
 r.expect("dependent_slice_segments_enabled_flag",1,0)?;let output=r.u("output_flag_present_flag",1)?==1;r.expect("num_extra_slice_header_bits",3,0)?;
 r.u("sign_data_hiding_enabled_flag",1)?;r.u("cabac_init_present_flag",1)?;
 if r.ue("num_ref_idx_l0_default_active_minus1")?>15||r.ue("num_ref_idx_l1_default_active_minus1")?>15{return Err(bad())}
 if !(-38..=25).contains(&r.se("init_qp_minus26")?){return Err(bad())}
 r.u("constrained_intra_pred_flag",1)?;r.u("transform_skip_enabled_flag",1)?;
 if r.u("cu_qp_delta_enabled_flag",1)?==1&&r.ue("diff_cu_qp_delta_depth")?>6{return Err(bad())}
 if !(-12..=12).contains(&r.se("pps_cb_qp_offset")?)||!(-12..=12).contains(&r.se("pps_cr_qp_offset")?){return Err(bad())}
 for name in ["pps_slice_chroma_qp_offsets_present_flag","weighted_pred_flag","weighted_bipred_flag","transquant_bypass_enabled_flag"]{r.u(name,1)?;}
 r.expect("tiles_enabled_flag",1,0)?;r.expect("entropy_coding_sync_enabled_flag",1,0)?;r.u("pps_loop_filter_across_slices_enabled_flag",1)?;
 if r.u("deblocking_filter_control_present_flag",1)?==1{r.u("deblocking_filter_override_enabled_flag",1)?;if r.u("pps_deblocking_filter_disabled_flag",1)?==0{r.se("pps_beta_offset_div2")?;r.se("pps_tc_offset_div2")?;}}
 r.expect("pps_scaling_list_data_present_flag",1,0)?;r.u("lists_modification_present_flag",1)?;if r.ue("log2_parallel_merge_level_minus2")?>6{return Err(bad())}
 r.expect("slice_segment_header_extension_present_flag",1,0)?;r.expect("pps_extension_present_flag",1,0)?;if r.p!=r.stop(){return Err(bad())}r.trailing()?;
 let p=parse_pps(&unescape(&n[2..]).data).map_err(|_|bad())?;
 if u32::from(p.id)!=id||u32::from(p.sps_id)!=sid||p.tiles_enabled||p.entropy_coding_sync_enabled||p.dependent_slice_segments_enabled||p.range_extension||p.multilayer_extension||p.ext_3d||p.scc_extension{return Err(bad())}
 Ok(Pps{id,sps:sid,output})
}
fn slice(r:&mut Bits,s:Sps,p:Pps,t:u32)->Result<()>{
 r.expect("first_slice_segment_in_pic_flag",1,1)?;if matches!(t,19|20){r.u("no_output_of_prior_pics_flag",1)?;}
 if r.ue("slice_pic_parameter_set_id")?!=p.id{return Err(bad())}
 let k=r.ue("slice_type")?;if k>2||matches!(t,19|20)&&k!=2{return Err(bad())}
 if p.output{r.u("pic_output_flag",1)?;}
 if !matches!(t,19|20){r.u("slice_pic_order_cnt_lsb",s.poc)?;}
 if r.p>=r.stop(){return Err(bad())}Ok(())
}
#[derive(Clone,Debug,Eq,PartialEq)]struct Params{v:Vps,s:Sps,p:Pps,vps:Vec<u8>,sps:Vec<u8>,pps:Vec<u8>}
fn parse(b:&[u8],old:Option<&Params>)->Result<(Vec<Field>,Option<Params>)>{
 let units=crate::hevc_decode10::nals(b)?;let mut fields=Vec::new();let mut vv=None;let mut ss=None;let mut pp=None;let mut vcl=false;let mut sei=false;
 for (i,n) in units.into_iter().enumerate(){
 if vcl{return Err(bad())}let mut r=Bits::new(n,&mut fields)?;let t=header(&mut r)?;
 match t{
 35 if i==0=>{if r.u("pic_type",3)?>2||r.p!=r.stop(){return Err(bad())}r.trailing()?;}
 32 if vv.is_none()&&!sei&&n.len()<=4096=>{vv=Some((vps(&mut r,n)?,n.to_vec()));}
 33 if vv.is_some()&&ss.is_none()&&!sei&&n.len()<=4096=>{ss=Some((sps(&mut r,n,vv.as_ref().unwrap().0)?,n.to_vec()));}
 34 if ss.is_some()&&pp.is_none()&&!sei&&n.len()<=4096=>{pp=Some((pps(&mut r,n,ss.as_ref().unwrap().0)?,n.to_vec()));}
 39=>{sei=true;}
 0|1|19|20=>{
 let(s,p)=match (&vv,&ss,&pp){(Some(_),Some((s,_)),Some((p,_)))=>{if !matches!(t,19|20){return Err(bad())}(*s,*p)},(None,None,None)=>{let o=old.ok_or_else(bad)?;(o.s,o.p)},_=>return Err(bad())};
 if old.is_none()&&!matches!(t,19|20){return Err(bad())}slice(&mut r,s,p,t)?;vcl=true;
 }
 _=>return Err(bad())
 }
 }
 if !vcl{return Err(bad())}let update=match(vv,ss,pp){(Some((v,vps)),Some((s,sps)),Some((p,pps)))=>{let c=Params{v,s,p,vps,sps,pps};if old.is_some_and(|o|o!=&c){return Err(bad())}Some(c)},(None,None,None)=>None,_=>return Err(bad())};
 Ok((fields,update))
}
pub struct Filter{stream:StreamId,epoch:Epoch,closed:bool,params:Option<Params>}
impl Filter{
 pub fn new(stream:StreamId,epoch:Epoch)->Self{Self{stream,epoch,closed:false,params:None}}
 pub fn transform(&mut self,p:&Packet)->Result<(Packet,Vec<Field>)>{
 if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}if p.flags().corrupt||p.flags().discard{return Err(bad())}
 let(fields,update)=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||parse(p.payload().as_slice(),self.params.as_ref()))).map_err(|_|bad())??;
 if let Some(c)=update{self.params=Some(c)}Ok((p.clone(),fields))
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e);Ok(())}
}
pub fn fixture(mut b:&[u8])->Result<Vec<u8>>{
 use std::fmt::Write;if b.is_empty()||b.len()>16<<20{return Err(bad())}
 let budget=MemoryBudget::new(4<<20);let mut f=crate::bsf::BsfCatalog::new()?.open_trace_hevc87("trace_headers",StreamId(0),Epoch(0))?;let mut out=Vec::new();
 while !b.is_empty(){let h=b.get(..4).ok_or_else(bad)?;b=&b[4..];let n=u32::from_le_bytes(h.try_into().unwrap())as usize;if n>4<<20{return Err(cap())}let raw=b.get(..n).ok_or_else(bad)?;b=&b[n..];
 let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,raw)?,Default::default(),Default::default())?;let(q,fields)=f.transform(&p)?;if q.payload().as_slice().as_ptr()!=p.payload().as_slice().as_ptr(){return Err(bad())}
 let mut text=String::new();text.try_reserve(fields.len()*72).map_err(|_|cap())?;for x in fields{writeln!(text,"{} {} {} {}",x.offset,x.width,x.name,x.value).map_err(|_|cap())?}
 if out.len()+8+text.len()+n>64<<20{return Err(cap())}out.try_reserve(8+text.len()+n).map_err(|_|cap())?;out.extend_from_slice(&(text.len()as u32).to_le_bytes());out.extend_from_slice(text.as_bytes());out.extend_from_slice(h);out.extend_from_slice(q.payload().as_slice());
 }f.finish()?;Ok(out)
}
#[test]
fn hevc_nal_header_epoch(){let mut f=Filter::new(StreamId(0),Epoch(0));f.finish().unwrap();assert!(f.finish().is_err());assert!(f.reset(Epoch(0)).is_err());f.reset(Epoch(1)).unwrap();let mut fields=Vec::new();let mut r=Bits::new(&[64,1,128],&mut fields).unwrap();assert_eq!(header(&mut r).unwrap(),32);assert_eq!(fields.iter().map(|f|(f.offset,f.width,f.value)).collect::<Vec<_>>(),[(0,1,0),(1,6,32),(7,6,0),(13,3,1)]);}
