//! Structured diagnostic subset of MPEG-2 video headers (ISO/IEC 13818-2).
//! Main profile progressive frame pictures, 4:2:0, no custom matrices,
//! one complete access unit per packet, sequence and coding extensions
//! mandatory. Slice macroblock/entropy contents are deliberately opaque.
//! Diagnostics do not mutate the packet, and no global logging is required.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Field{pub offset:usize,pub width:u8,pub name:&'static str,pub value:u32}
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid/unsupported MPEG2 trace header profile")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"MPEG2 trace resource limit")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale trace session")}
struct Bits<'a,'b>{b:&'a[u8],i:usize,fields:&'b mut Vec<Field>}
impl Bits<'_,'_>{
 fn read(&mut self,name:&'static str,n:u8)->Result<u32>{
  let start=self.i;let end=start.checked_add(n as usize).ok_or_else(cap)?;
  if n==0||n>32||end>self.b.len()*8{return Err(bad())}
  let mut v=0u32;for i in start..end{v=(v<<1)|u32::from((self.b[i/8]>>(7-i%8))&1)}
  if self.fields.len()>=65536{return Err(cap())}self.fields.try_reserve(1).map_err(|_|cap())?;
  self.fields.push(Field{offset:start,width:n,name,value:v});self.i=end;Ok(v)
 }
 fn expect(&mut self,name:&'static str,n:u8,v:u32)->Result<()>{
  if self.read(name,n)?!=v{return Err(bad())}Ok(())
 }
 fn skipzero(&self)->Result<()>{ // only zero alignment/trailing bits behind a complete header
  for i in self.i..self.b.len()*8{if (self.b[i/8]>>(7-i%8))&1!=0{return Err(bad())}}
  Ok(())
 }
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Geometry{width:u32,height:u32,aspect:u32,rate:u32}
fn sequence(r:&mut Bits)->Result<Geometry>{
 r.expect("sequence_header_code",8,0xb3)?;
 let width=r.read("horizontal_size_value",12)?;let height=r.read("vertical_size_value",12)?;
 if !(16..=1920).contains(&width)||!(16..=1080).contains(&height)||width%2!=0||height%2!=0{return Err(bad())}
 let aspect=r.read("aspect_ratio_information",4)?;let rate=r.read("frame_rate_code",4)?;
 if !(1..=4).contains(&aspect)||!(1..=8).contains(&rate){return Err(bad())}
 if r.read("bit_rate_value",18)?==0{return Err(bad())};r.expect("marker_bit",1,1)?;
 if r.read("vbv_buffer_size_value",10)?==0{return Err(bad())}
 r.expect("constrained_parameters_flag",1,0)?;
 r.expect("load_intra_quantiser_matrix",1,0)?;
 r.expect("load_non_intra_quantiser_matrix",1,0)?;
 r.skipzero()?;Ok(Geometry{width,height,aspect,rate})
}
fn sequence_ext(r:&mut Bits)->Result<()>{
 let p=r.read("profile_and_level_indication",8)?;
 if !matches!(p,0x44|0x46|0x48|0x4a){return Err(bad())}
 r.expect("progressive_sequence",1,1)?;r.expect("chroma_format",2,1)?;
 r.expect("horizontal_size_extension",2,0)?;r.expect("vertical_size_extension",2,0)?;
 r.read("bit_rate_extension",12)?;r.expect("marker_bit",1,1)?;
 r.read("vbv_buffer_size_extension",8)?;r.read("low_delay",1)?;
 r.read("frame_rate_extension_n",2)?;r.read("frame_rate_extension_d",5)?;
 r.skipzero()
}
fn gop(r:&mut Bits)->Result<()>{
 r.expect("group_start_code",8,0xb8)?;let time=r.read("time_code",25)?;
 if time&4096==0||((time>>19)&31)>=24||((time>>13)&63)>=60||((time>>6)&63)>=60{return Err(bad())}
 r.read("closed_gop",1)?;r.read("broken_link",1)?;r.skipzero()
}
fn picture(r:&mut Bits)->Result<u32>{
 r.expect("picture_start_code",8,0)?;r.read("temporal_reference",10)?;
 let typ=r.read("picture_coding_type",3)?;if !(1..=3).contains(&typ){return Err(bad())}
 r.read("vbv_delay",16)?;
 if typ>=2{r.expect("full_pel_forward_vector",1,0)?;r.expect("forward_f_code",3,7)?}
 if typ==3{r.expect("full_pel_backward_vector",1,0)?;r.expect("backward_f_code",3,7)?}
 r.expect("extra_bit_picture",1,0)?;r.skipzero()?;Ok(typ)
}
fn picture_ext(r:&mut Bits)->Result<()>{
 for name in ["f_code[0][0]","f_code[0][1]","f_code[1][0]","f_code[1][1]"]{if r.read(name,4)?==0{return Err(bad())}}
 r.read("intra_dc_precision",2)?;r.expect("picture_structure",2,3)?;
 for name in ["top_field_first","frame_pred_frame_dct","concealment_motion_vectors","q_scale_type","intra_vlc_format","alternate_scan","repeat_first_field"]{r.read(name,1)?;}
 r.expect("chroma_420_type",1,1)?;r.expect("progressive_frame",1,1)?;r.expect("composite_display_flag",1,0)?;
 r.skipzero()
}
fn parse(b:&[u8],old:Option<Geometry>)->Result<(Vec<Field>,Option<Geometry>)>{
 if b.len()<8||b.len()>4<<20||!b.starts_with(&[0,0,1]){return Err(bad())}
 let mut geometry=old;let mut seq=false;let mut seq_ext=false;let mut grp=false;let mut pic=false;let mut pic_ext=false;let mut slices=0u32;let mut ended=false;
 let mut fields=Vec::new();let mut at=0usize;
 while at<b.len(){
  if ended||b.get(at..at+3)!=Some(&[0,0,1])||at+4>b.len(){return Err(bad())}
  let start=at+3;let end=b[start+1..].windows(3).position(|w|w==[0,0,1]).map_or(b.len(),|i|start+1+i);
  let u=&b[start..end];let mut r=Bits{b:u,i:0,fields:&mut fields};
  match u[0]{
   0xb3 if !seq&&!grp&&!pic=>{
    let g=sequence(&mut r)?;if geometry.is_some_and(|x|x!=g){return Err(bad())}geometry=Some(g);seq=true;
   }
   0xb5=>{
    r.expect("extension_start_code",8,0xb5)?;
    match r.read("extension_start_code_identifier",4)?{
      1 if seq&&!seq_ext&&!grp&&!pic=>{sequence_ext(&mut r)?;seq_ext=true}
      8 if pic&&!pic_ext&&slices==0=>{picture_ext(&mut r)?;pic_ext=true}
      _=>return Err(bad())
    }
   }
   0xb8 if !grp&&!pic&&(!seq||seq_ext)&&geometry.is_some()=>{gop(&mut r)?;grp=true}
   0x00 if !pic&&(!seq||seq_ext)&&geometry.is_some()=>{picture(&mut r)?;pic=true}
   0x01..=0xaf if pic_ext=>{
    let g=geometry.ok_or_else(bad)?;
    let v=r.read("slice_vertical_position",8)?;
    if v!=slices+1||v>g.height.div_ceil(16){return Err(bad())}
    if r.read("quantiser_scale_code",5)?==0{return Err(bad())}
    r.expect("extra_bit_slice",1,0)?;
    if r.i>=u.len()*8{return Err(bad())}slices+=1;
   }
   // Sequence end is accepted only after all slices and must be
   // the final code; subsequent packets require a new sequence header.
   0xb7 if pic_ext&&slices>0=>{if u.len()!=1{return Err(bad())}r.expect("sequence_end_code",8,0xb7)?;ended=true}
   _=>return Err(bad())
  }
  at=end;
 }
 let g=geometry.ok_or_else(bad)?;
 if !pic_ext||slices!=g.height.div_ceil(16){return Err(bad())}
 Ok((fields,if ended{None}else{Some(g)}))
}
pub struct Filter{stream:StreamId,epoch:Epoch,geometry:Option<Geometry>,closed:bool}
impl Filter{
 pub fn new(stream:StreamId,epoch:Epoch)->Self{Self{stream,epoch,geometry:None,closed:false}}
 pub fn transform(&mut self,p:&Packet)->Result<(Packet,Vec<Field>)>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  if p.flags().corrupt||p.flags().discard{return Err(bad())}
  let (fields,g)=parse(p.payload().as_slice(),self.geometry)?;
  self.geometry=g;Ok((p.clone(),fields))
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e);Ok(())}
}
/// LE records input: packet extent u32, payload. Output: uint32 diagnostic
/// text extent, ASCII rows offset/width/name/value; original packet record.
/// This text is a deterministic fixture representation, not FFmpeg log text.
pub fn fixture(mut b:&[u8])->Result<Vec<u8>>{
 use std::fmt::Write; if b.is_empty()||b.len()>16<<20{return Err(bad())}
 let budget=MemoryBudget::new(4<<20);let mut f=crate::bsf::BsfCatalog::new()?.open_trace85("trace_headers",StreamId(0),Epoch(0))?;let mut out=Vec::new();
 while !b.is_empty(){let h=b.get(..4).ok_or_else(bad)?;b=&b[4..];let n=u32::from_le_bytes(h.try_into().unwrap())as usize;if n>4<<20{return Err(cap())}
 let raw=b.get(..n).ok_or_else(bad)?;b=&b[n..];let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,raw)?,Default::default(),Default::default())?;
 let(q,fields)=f.transform(&p)?;if q.payload().as_slice().as_ptr()!=p.payload().as_slice().as_ptr(){return Err(bad())}
 let mut text=String::new();text.try_reserve(fields.len()*72).map_err(|_|cap())?;
 for x in fields{writeln!(text,"{} {} {} {}",x.offset,x.width,x.name,x.value).map_err(|_|cap())?}
 if out.len()+8+text.len()+n>64<<20{return Err(cap())}out.try_reserve(8+text.len()+n).map_err(|_|cap())?;
 out.extend_from_slice(&(text.len()as u32).to_le_bytes());out.extend_from_slice(text.as_bytes());out.extend_from_slice(h);out.extend_from_slice(q.payload().as_slice());
 }f.finish()?;Ok(out)
}
#[test]
fn bit_offsets_and_epoch(){
 let mut fields=Vec::new();let b=[0x12,0x34,0x56];let mut r=Bits{b:&b,i:0,fields:&mut fields};
 assert_eq!(r.read("first",4).unwrap(),1);assert_eq!(r.read("next",12).unwrap(),0x234);assert_eq!(r.read("tail",8).unwrap(),0x56);
 assert!(r.read("truncated",1).is_err());assert!(r.skipzero().is_ok());
 assert_eq!(fields.iter().map(|f|(f.offset,f.width,f.value)).collect::<Vec<_>>(),[(0,4,1),(4,12,0x234),(16,8,0x56)]);
 let mut f=Filter::new(StreamId(0),Epoch(1));assert!(f.finish().is_ok());assert!(f.finish().is_err());assert!(f.reset(Epoch(1)).is_err());assert!(f.reset(Epoch(2)).is_ok());
}
