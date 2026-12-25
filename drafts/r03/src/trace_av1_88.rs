//! Structured AV1 header trace for sized, base-layer low-overhead OBUs,
//! Main profile 8/10-bit 4:2:0, reduced still or regular single operating
//! point, no timing model/frame IDs/film grain. Sequence syntax and OBU
//! headers traced; one visible key/inter frame prefix through order_hint.
//! Remaining frame syntax and tile entropy are opaque, not decoded.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use crate::trace_avc86::Field;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid/unsupported AV1 trace profile")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AV1 trace extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale AV1 trace session")}
struct Bits<'a,'b>{b:&'a[u8],i:usize,fields:&'b mut Vec<Field>}
impl Bits<'_,'_>{
 fn raw(&mut self,n:usize)->Result<u32>{
  let end=self.i.checked_add(n).ok_or_else(cap)?;if n>32||end>self.b.len()*8{return Err(bad())}
  let mut v=0u32;for i in self.i..end{v=(v<<1)|u32::from((self.b[i/8]>>(7-i%8))&1)}self.i=end;Ok(v)
 }
 fn add(&mut self,start:usize,name:&'static str,v:u32)->Result<()>{
  if self.fields.len()>=4096{return Err(cap())}self.fields.try_reserve(1).map_err(|_|cap())?;
  self.fields.push(Field{offset:start,width:self.i-start,name,value:i64::from(v)});Ok(())
 }
 fn u(&mut self,name:&'static str,n:usize)->Result<u32>{let p=self.i;let v=self.raw(n)?;self.add(p,name,v)?;Ok(v)}
 fn expect(&mut self,name:&'static str,n:usize,v:u32)->Result<()>{if self.u(name,n)?!=v{return Err(bad())}Ok(())}
 fn size(&mut self)->Result<usize>{let start=self.i;let mut size=0u32;
  for i in 0..4{let b=self.raw(8)?;size|=(b&127)<<(7*i);
   if b&128==0{if i!=0&&b==0{return Err(bad())}self.add(start,"obu_size",size)?;return Ok(size as usize)}
  }Err(bad())
 }
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Seq{reduced:bool,screen:u32,integer:u32,order_bits:usize}
fn sequence(r:&mut Bits)->Result<Seq>{
 r.expect("seq_profile",3,0)?;let still=r.u("still_picture",1)?==1;let reduced=r.u("reduced_still_picture_header",1)?==1;if still!=reduced{return Err(bad())}
 if reduced{if r.u("seq_level_idx[0]",5)?>23{return Err(bad())}}
 else{
  r.expect("timing_info_present_flag",1,0)?;r.expect("initial_display_delay_present_flag",1,0)?;
  r.expect("operating_points_cnt_minus_1",5,0)?;r.expect("operating_point_idc[0]",12,0)?;
  let l=r.u("seq_level_idx[0]",5)?;if l>23{return Err(bad())}if l>7{r.u("seq_tier[0]",1)?;}
 }
 let wb=r.u("frame_width_bits_minus_1",4)?+1;let hb=r.u("frame_height_bits_minus_1",4)?+1;
 let w=r.u("max_frame_width_minus_1",wb as usize)?+1;let h=r.u("max_frame_height_minus_1",hb as usize)?+1;
 if !(16..=4096).contains(&w)||!(16..=4096).contains(&h)||w%2!=0||h%2!=0{return Err(bad())}
 if !reduced{r.expect("frame_id_numbers_present_flag",1,0)?;}
 r.u("use_128x128_superblock",1)?;r.u("enable_filter_intra",1)?;r.u("enable_intra_edge_filter",1)?;
 let(mut screen,mut integer,mut order_bits)=(2,2,0usize);
 if !reduced{
  for name in ["enable_interintra_compound","enable_masked_compound","enable_warped_motion","enable_dual_filter"]{r.u(name,1)?;}
  let order=r.u("enable_order_hint",1)?==1;if order{r.u("enable_jnt_comp",1)?;r.u("enable_ref_frame_mvs",1)?;}
  screen=if r.u("seq_choose_screen_content_tools",1)?==1{2}else{r.u("seq_force_screen_content_tools",1)?};
  if screen>0{integer=if r.u("seq_choose_integer_mv",1)?==1{2}else{r.u("seq_force_integer_mv",1)?};}
  if order{order_bits=(r.u("order_hint_bits_minus_1",3)?+1)as usize;}
 }
 r.expect("enable_superres",1,0)?;r.u("enable_cdef",1)?;r.u("enable_restoration",1)?;
 r.u("high_bitdepth",1)?;r.expect("mono_chrome",1,0)?;
 if r.u("color_description_present_flag",1)?==1{
  let c=r.u("color_primaries",8)?;let t=r.u("transfer_characteristics",8)?;let m=r.u("matrix_coefficients",8)?;
  if (c,t,m)==(1,13,0){return Err(bad())}
 }
 r.u("color_range",1)?;if r.u("chroma_sample_position",2)?>2{return Err(bad())}r.u("separate_uv_delta_q",1)?;
 r.expect("film_grain_params_present",1,0)?;r.expect("trailing_one_bit",1,1)?;
 while r.i<r.b.len()*8{r.expect("trailing_zero_bit",1,0)?;}
 Ok(Seq{reduced,screen,integer,order_bits})
}
fn frame(r:&mut Bits,s:Seq)->Result<bool>{
 let key=if s.reduced{true}else{
  r.expect("show_existing_frame",1,0)?;let t=r.u("frame_type",2)?;if t>1{return Err(bad())}r.expect("show_frame",1,1)?;
  if t!=0{r.u("error_resilient_mode",1)?;}t==0
 };
 r.u("disable_cdf_update",1)?;
 let allow=if s.screen==2{r.u("allow_screen_content_tools",1)?}else{s.screen};
 if allow!=0&&s.integer==2{r.u("force_integer_mv",1)?;}
 if !s.reduced{r.u("frame_size_override_flag",1)?;}
 if s.order_bits!=0{r.u("order_hint",s.order_bits)?;}
 if r.i>=r.b.len()*8{return Err(bad())}Ok(key)
}
#[derive(Clone,Debug,Eq,PartialEq)]struct Config{seq:Seq,bytes:Vec<u8>}
fn parse(b:&[u8],old:Option<&Config>)->Result<(Vec<Field>,Option<Config>)>{
 if b.len()>4<<20||b.is_empty(){return Err(bad())}let mut fields=Vec::new();let mut at=0;let mut td=false;let mut new=None;let mut picture=false;
 while at<b.len(){
  if picture{return Err(bad())}
  let mut h=Bits{b:&b[at..],i:0,fields:&mut fields};
  h.expect("obu_forbidden_bit",1,0)?;let kind=h.u("obu_type",4)?;h.expect("obu_extension_flag",1,0)?;h.expect("obu_has_size_field",1,1)?;h.expect("obu_reserved_1bit",1,0)?;
  let size=h.size()?;let header=h.i/8;let extent=header.checked_add(size).ok_or_else(cap)?;
  let obu=b.get(at..at+extent).ok_or_else(bad)?;
  let mut r=Bits{b:obu,i:header*8,fields:&mut fields};
  match kind{
   2 if at==0&&size==0=>td=true,
   1 if td&&new.is_none()&&size>0&&size<=4096=>{
    let s=sequence(&mut r)?;let c=Config{seq:s,bytes:obu[header..].to_vec()};if old.is_some_and(|o|o!=&c){return Err(bad())}new=Some(c);
   }
   6 if td&&size>0=>{
    let s=new.as_ref().or(old).ok_or_else(bad)?.seq;
    let key=frame(&mut r,s)?;if (old.is_none()||new.is_some())&&!key||s.reduced&&new.is_none(){return Err(bad())}picture=true;
   }
   _=>return Err(bad())
  }
  at+=extent;
 }
 if !picture{return Err(bad())}Ok((fields,new))
}
pub struct Filter{stream:StreamId,epoch:Epoch,closed:bool,config:Option<Config>}
impl Filter{
 pub fn new(stream:StreamId,epoch:Epoch)->Self{Self{stream,epoch,closed:false,config:None}}
 pub fn transform(&mut self,p:&Packet)->Result<(Packet,Vec<Field>)>{
 if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}if p.flags().corrupt||p.flags().discard{return Err(bad())}
 let(fields,update)=parse(p.payload().as_slice(),self.config.as_ref())?;if let Some(c)=update{self.config=Some(c)}Ok((p.clone(),fields))
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e);Ok(())}
}
pub fn fixture(mut b:&[u8])->Result<Vec<u8>>{
 use std::fmt::Write;if b.is_empty()||b.len()>16<<20{return Err(bad())}
 let budget=MemoryBudget::new(4<<20);let mut f=crate::bsf::BsfCatalog::new()?.open_trace_av1_88("trace_headers",StreamId(0),Epoch(0))?;let mut out=Vec::new();
 while !b.is_empty(){let h=b.get(..4).ok_or_else(bad)?;b=&b[4..];let n=u32::from_le_bytes(h.try_into().unwrap())as usize;if n>4<<20{return Err(cap())}let raw=b.get(..n).ok_or_else(bad)?;b=&b[n..];
 let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,raw)?,Default::default(),Default::default())?;let(q,fields)=f.transform(&p)?;if q.payload().as_slice().as_ptr()!=p.payload().as_slice().as_ptr(){return Err(bad())}
 let mut text=String::new();text.try_reserve(fields.len()*72).map_err(|_|cap())?;for x in fields{writeln!(text,"{} {} {} {}",x.offset,x.width,x.name,x.value).map_err(|_|cap())?}
 if out.len()+8+text.len()+n>64<<20{return Err(cap())}out.try_reserve(8+text.len()+n).map_err(|_|cap())?;out.extend_from_slice(&(text.len()as u32).to_le_bytes());out.extend_from_slice(text.as_bytes());out.extend_from_slice(h);out.extend_from_slice(q.payload().as_slice());
 }f.finish()?;Ok(out)
}
#[test]
fn leb_width_and_epoch(){
 let mut fields=Vec::new();let mut r=Bits{b:&[0x32,0xf1,3],i:8,fields:&mut fields};assert_eq!(r.size().unwrap(),497);assert_eq!((fields[0].offset,fields[0].width,fields[0].value),(8,16,497));
 let mut f=Filter::new(StreamId(0),Epoch(0));f.finish().unwrap();assert!(f.finish().is_err());assert!(f.reset(Epoch(0)).is_err());f.reset(Epoch(1)).unwrap();
}
