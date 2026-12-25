//! Structured H.264 header trace subset, syntax per ITU-T H.264 §7.3.
//! Annex B, constrained Baseline/Main/High 8-bit 4:2:0 progressive, stable
//! one SPS/PPS, one IDR/I/P/B slice per packet. SPS/PPS/AUD fully validated
//! for the admitted non-HRD/non-scaling syntax; slice and SEI bodies opaque
//! beyond explicitly reported header fields.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Field{pub offset:usize,pub width:usize,pub name:&'static str,pub value:i64}
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid/unsupported AVC trace header profile")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AVC trace extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale AVC trace session")}
pub(crate) struct Bits<'a>{b:Vec<u8>,pub(crate) p:usize,fields:&'a mut Vec<Field>}
impl<'a> Bits<'a>{
 pub(crate) fn new(nal:&[u8],fields:&'a mut Vec<Field>)->Result<Self>{
  if nal.len()<2||nal.len()>4<<20{return Err(bad())}
  let mut b=Vec::new();b.try_reserve_exact(nal.len()).map_err(|_|cap())?;b.push(nal[0]);let mut zeros=0;
  let mut end=nal.len();while end>1&&nal[end-1]==0{end-=1}
  for i in 1..end{let v=nal[i];if zeros==2{if v==3{if nal.get(i+1).is_none_or(|&x|x>3){return Err(bad())}zeros=0;continue}if v<3{return Err(bad())}}b.push(v);zeros=if v==0{zeros+1}else{0};}
  if b.len()<2{return Err(bad())}Ok(Self{b,p:0,fields})
 }
 pub(crate) fn raw(&mut self,n:usize)->Result<u32>{
  let end=self.p.checked_add(n).ok_or_else(cap)?;if n>32||end>self.b.len()*8{return Err(bad())}
  let mut x=0u32;for i in self.p..end{x=(x<<1)|u32::from((self.b[i/8]>>(7-i%8))&1)}self.p=end;Ok(x)
 }
 fn add(&mut self,start:usize,name:&'static str,v:i64)->Result<()>{
  if self.fields.len()>=4096{return Err(cap())}self.fields.try_reserve(1).map_err(|_|cap())?;
  self.fields.push(Field{offset:start,width:self.p-start,name,value:v});Ok(())
 }
 pub(crate) fn u(&mut self,name:&'static str,n:usize)->Result<u32>{let p=self.p;let v=self.raw(n)?;self.add(p,name,i64::from(v))?;Ok(v)}
 pub(crate) fn expect(&mut self,name:&'static str,n:usize,v:u32)->Result<()>{if self.u(name,n)?!=v{return Err(bad())}Ok(())}
 fn exp(&mut self)->Result<u32>{let mut z=0;while self.raw(1)?==0{z+=1;if z>16{return Err(bad())}}Ok((1<<z)-1+self.raw(z)?)}
 pub(crate) fn ue(&mut self,name:&'static str)->Result<u32>{let p=self.p;let v=self.exp()?;self.add(p,name,i64::from(v))?;Ok(v)}
 pub(crate) fn se(&mut self,name:&'static str)->Result<i32>{let p=self.p;let v=self.exp()? as i32;let v=if v&1==0{-v/2}else{(v+1)/2};self.add(p,name,i64::from(v))?;Ok(v)}
 pub(crate) fn stop(&self)->usize{self.b.len()*8-self.b.last().unwrap().trailing_zeros()as usize-1}
 pub(crate) fn trailing(&mut self)->Result<()>{self.expect("rbsp_stop_one_bit",1,1)?;while self.p<self.b.len()*8{self.expect("rbsp_alignment_zero_bit",1,0)?}Ok(())}
 fn header(&mut self)->Result<(u32,u32)>{self.expect("forbidden_zero_bit",1,0)?;let refid=self.u("nal_ref_idc",2)?;let typ=self.u("nal_unit_type",5)?;Ok((refid,typ))}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Sps{id:u32,profile:u32,fb:usize,poc:usize,w:u32,h:u32}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Pps{id:u32,sps:u32,bottom:bool}
fn vui(r:&mut Bits)->Result<()>{
 if r.u("aspect_ratio_info_present_flag",1)?==1{let v=r.u("aspect_ratio_idc",8)?;if v==255{if r.u("sar_width",16)?==0||r.u("sar_height",16)?==0{return Err(bad())}}else if v>16{return Err(bad())}}
 if r.u("overscan_info_present_flag",1)?==1{r.u("overscan_appropriate_flag",1)?;}
 if r.u("video_signal_type_present_flag",1)?==1{r.u("video_format",3)?;r.u("video_full_range_flag",1)?;if r.u("colour_description_present_flag",1)?==1{r.u("colour_primaries",8)?;r.u("transfer_characteristics",8)?;r.u("matrix_coefficients",8)?;}}
 if r.u("chroma_loc_info_present_flag",1)?==1{if r.ue("chroma_sample_loc_type_top_field")?>5||r.ue("chroma_sample_loc_type_bottom_field")?>5{return Err(bad())}}
 if r.u("timing_info_present_flag",1)?==1{if r.u("num_units_in_tick",32)?==0||r.u("time_scale",32)?==0{return Err(bad())}r.u("fixed_frame_rate_flag",1)?;}
 r.expect("nal_hrd_parameters_present_flag",1,0)?;r.expect("vcl_hrd_parameters_present_flag",1,0)?;
 r.u("pic_struct_present_flag",1)?;
 if r.u("bitstream_restriction_flag",1)?==1{r.u("motion_vectors_over_pic_boundaries_flag",1)?;for name in ["max_bytes_per_pic_denom","max_bits_per_mb_denom","log2_max_mv_length_horizontal","log2_max_mv_length_vertical"]{if r.ue(name)?>16{return Err(bad())}}
 let reorder=r.ue("max_num_reorder_frames")?;let buffer=r.ue("max_dec_frame_buffering")?;if reorder>buffer||buffer>16{return Err(bad())}}
 Ok(())
}
fn sps(r:&mut Bits)->Result<Sps>{
 let profile=r.u("profile_idc",8)?;if !matches!(profile,66|77|100){return Err(bad())}
 for name in ["constraint_set0_flag","constraint_set1_flag","constraint_set2_flag","constraint_set3_flag","constraint_set4_flag","constraint_set5_flag"]{r.u(name,1)?;}
 r.expect("reserved_zero_2bits",2,0)?;if r.u("level_idc",8)?==0{return Err(bad())}
 let id=r.ue("seq_parameter_set_id")?;if id>31{return Err(bad())}
 if profile==100{if r.ue("chroma_format_idc")?!=1||r.ue("bit_depth_luma_minus8")?!=0||r.ue("bit_depth_chroma_minus8")?!=0{return Err(bad())}
 r.u("qpprime_y_zero_transform_bypass_flag",1)?;r.expect("seq_scaling_matrix_present_flag",1,0)?;}
 let fb=r.ue("log2_max_frame_num_minus4")?;if fb>12{return Err(bad())}
 let poc=match r.ue("pic_order_cnt_type")?{0=>{let v=r.ue("log2_max_pic_order_cnt_lsb_minus4")?;if v>12{return Err(bad())}(v+4)as usize},2=>0,_=>return Err(bad())};
 if r.ue("max_num_ref_frames")?>16{return Err(bad())}r.expect("gaps_in_frame_num_allowed_flag",1,0)?;
 let w=r.ue("pic_width_in_mbs_minus1")?;let h=r.ue("pic_height_in_map_units_minus1")?;if w>=256||h>=256{return Err(bad())}
 r.expect("frame_mbs_only_flag",1,1)?;r.u("direct_8x8_inference_flag",1)?;
 if r.u("frame_cropping_flag",1)?==1{
 let x=r.ue("frame_crop_left_offset")?+r.ue("frame_crop_right_offset")?;
 let y=r.ue("frame_crop_top_offset")?+r.ue("frame_crop_bottom_offset")?;
 if 2*x>=16*(w+1)||2*y>=16*(h+1){return Err(bad())}}
 if r.u("vui_parameters_present_flag",1)?==1{vui(r)?;}if r.p!=r.stop(){return Err(bad())}r.trailing()?;
 Ok(Sps{id,profile,fb:(fb+4)as usize,poc,w,h})
}
fn pps(r:&mut Bits,s:Sps)->Result<Pps>{
 let id=r.ue("pic_parameter_set_id")?;let sid=r.ue("seq_parameter_set_id")?;if id>255||sid!=s.id{return Err(bad())}
 let cabac=r.u("entropy_coding_mode_flag",1)?;if s.profile==66&&cabac!=0{return Err(bad())}
 let bottom=r.u("bottom_field_pic_order_in_frame_present_flag",1)?==1;
 if r.ue("num_slice_groups_minus1")?!=0||r.ue("num_ref_idx_l0_default_active_minus1")?>15||r.ue("num_ref_idx_l1_default_active_minus1")?>15{return Err(bad())}
 r.u("weighted_pred_flag",1)?;if r.u("weighted_bipred_idc",2)?>2{return Err(bad())}
 if !(-26..=25).contains(&r.se("pic_init_qp_minus26")?)||!(-26..=25).contains(&r.se("pic_init_qs_minus26")?)||!(-12..=12).contains(&r.se("chroma_qp_index_offset")?){return Err(bad())}
 r.u("deblocking_filter_control_present_flag",1)?;r.u("constrained_intra_pred_flag",1)?;r.expect("redundant_pic_cnt_present_flag",1,0)?;
 if r.p<r.stop(){if s.profile!=100{return Err(bad())}r.u("transform_8x8_mode_flag",1)?;r.expect("pic_scaling_matrix_present_flag",1,0)?;if !(-12..=12).contains(&r.se("second_chroma_qp_index_offset")?){return Err(bad())}}
 if r.p!=r.stop(){return Err(bad())}r.trailing()?;Ok(Pps{id,sps:sid,bottom})
}
fn slice(r:&mut Bits,s:Sps,p:Pps,t:u32,refid:u32)->Result<()>{
 if r.ue("first_mb_in_slice")?!=0{return Err(bad())}let typ=r.ue("slice_type")?;
 if typ>9||!matches!(typ%5,0|1|2)||t==5&&(typ%5!=2||refid==0){return Err(bad())}
 if r.ue("pic_parameter_set_id")?!=p.id{return Err(bad())}r.u("frame_num",s.fb)?;
 if t==5{if r.ue("idr_pic_id")?>65535{return Err(bad())}}
 if s.poc!=0{r.u("pic_order_cnt_lsb",s.poc)?;if p.bottom{r.se("delta_pic_order_cnt_bottom")?;}}
 // Further slice syntax, including reference lists and CABAC/CAVLC entropy,
 // is intentionally not decoded or claimed by this diagnostic.
 if r.p>=r.stop(){return Err(bad())}Ok(())
}
#[derive(Clone,Debug,Eq,PartialEq)]
struct Params{s:Sps,p:Pps,sps:Vec<u8>,pps:Vec<u8>}
fn next(b:&[u8],at:usize)->Option<usize>{let pos=b.get(at..)?.windows(3).position(|w|w==[0,0,1])?+at;Some(if pos>at&&b[pos-1]==0{pos-1}else{pos})}
fn prefix(b:&[u8],at:usize)->usize{if b.get(at..at+4)==Some(&[0,0,0,1]){4}else{3}}
fn parse(b:&[u8],old:Option<&Params>)->Result<(Vec<Field>,Option<Params>)>{
 if b.len()>4<<20||next(b,0)!=Some(0){return Err(bad())}
 let mut fields=Vec::new();let mut at=0;let mut aud=false;let mut vcl=false;let mut sei=false;let mut new_s=None;let mut new_p=None;let mut count=0;
 loop{
 let start=at+prefix(b,at);let end=next(b,start+1).unwrap_or(b.len());let n=b.get(start..end).ok_or_else(bad)?;
 if n.len()<2||vcl{return Err(bad())}
 count+=1;if count>32{return Err(cap())}let mut r=Bits::new(n,&mut fields)?;let(refid,t)=r.header()?;
 match t{
  9 if !aud&&at==0&&refid==0=>{r.u("primary_pic_type",3)?;if r.p!=r.stop(){return Err(bad())}r.trailing()?;aud=true}
  7 if new_s.is_none()&&new_p.is_none()&&!sei&&refid!=0=>{if n.len()>4096{return Err(cap())}new_s=Some((sps(&mut r)?,n.to_vec()));}
  8 if new_s.is_some()&&new_p.is_none()&&!sei&&refid!=0=>{if n.len()>4096{return Err(cap())}new_p=Some((pps(&mut r,new_s.as_ref().unwrap().0)?,n.to_vec()));}
  6 if refid==0=>{sei=true;/* SEI payload intentionally opaque. */}
  1|5=>{
   let (s,p)=match (&new_s,&new_p){(Some((s,_)),Some((p,_)))=>{if t!=5{return Err(bad())}(*s,*p)},(None,None)=>{let o=old.ok_or_else(bad)?;(o.s,o.p)},_=>return Err(bad())};
   if old.is_none()&&t!=5{return Err(bad())}slice(&mut r,s,p,t,refid)?;vcl=true;
  }
  _=>return Err(bad())
 }
 if end==b.len(){break}at=end;
 }
 if !vcl{return Err(bad())}
 let update=match (new_s,new_p){(Some((s,sps)),Some((p,pps)))=>{let c=Params{s,p,sps,pps};if old.is_some_and(|o|o!=&c){return Err(bad())}Some(c)},(None,None)=>None,_=>return Err(bad())};
 Ok((fields,update))
}
pub struct Filter{stream:StreamId,epoch:Epoch,closed:bool,params:Option<Params>}
impl Filter{
 pub fn new(stream:StreamId,epoch:Epoch)->Self{Self{stream,epoch,closed:false,params:None}}
 pub fn transform(&mut self,p:&Packet)->Result<(Packet,Vec<Field>)>{
 if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}if p.flags().corrupt||p.flags().discard{return Err(bad())}
 let (fields,update)=parse(p.payload().as_slice(),self.params.as_ref())?;if let Some(c)=update{self.params=Some(c)}Ok((p.clone(),fields))
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e);Ok(())}
}
pub fn fixture(mut b:&[u8])->Result<Vec<u8>>{
 use std::fmt::Write;if b.is_empty()||b.len()>16<<20{return Err(bad())}
 let budget=MemoryBudget::new(4<<20);let mut f=crate::bsf::BsfCatalog::new()?.open_trace_avc86("trace_headers",StreamId(0),Epoch(0))?;let mut out=Vec::new();
 while !b.is_empty(){let h=b.get(..4).ok_or_else(bad)?;b=&b[4..];let n=u32::from_le_bytes(h.try_into().unwrap())as usize;if n>4<<20{return Err(cap())}let raw=b.get(..n).ok_or_else(bad)?;b=&b[n..];
 let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,raw)?,Default::default(),Default::default())?;let(q,fields)=f.transform(&p)?;if q.payload().as_slice().as_ptr()!=p.payload().as_slice().as_ptr(){return Err(bad())}
 let mut text=String::new();text.try_reserve(fields.len()*72).map_err(|_|cap())?;for x in fields{writeln!(text,"{} {} {} {}",x.offset,x.width,x.name,x.value).map_err(|_|cap())?}
 if out.len()+8+text.len()+n>64<<20{return Err(cap())}out.try_reserve(8+text.len()+n).map_err(|_|cap())?;out.extend_from_slice(&(text.len()as u32).to_le_bytes());out.extend_from_slice(text.as_bytes());out.extend_from_slice(h);out.extend_from_slice(q.payload().as_slice());
 }f.finish()?;Ok(out)
}
#[test]
fn signed_codes_and_epb(){let mut fields=Vec::new();let mut r=Bits::new(&[0x09,0x24,0x80],&mut fields).unwrap();r.p=8;assert_eq!(r.se("x").unwrap(),2);assert_eq!(r.se("y").unwrap(),0);assert_eq!(fields[0].value,2);let mut f=Filter::new(StreamId(0),Epoch(0));f.finish().unwrap();assert!(f.finish().is_err());assert!(f.reset(Epoch(0)).is_err());f.reset(Epoch(1)).unwrap();assert!(Bits::new(&[9,0,0,3,4],&mut fields).is_err());}
