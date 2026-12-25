//! Bounded independent VC-2 HQ intra frames (SMPTE ST 2042-1), decoded
//! through pinned clean-room oxideav-dirac 0.0.9. Only version-2 symmetric
//! wavelets 9/7, 5/3, Haar, depth 1..4 and default quant matrices. Validate
//! geometry, sequence/slice envelopes and coefficient magnitude before IDWT.
//! No inter/LD/fragments/asymmetric transform, metadata/window preservation.
use crate::video::VideoShape;use fm_core::{ErrorKind,MediaError,Result};use fm_core::layout::PixelId;
use oxideav_dirac::{parse_info::ParseInfo,sequence::{parse_sequence_header,PictureCodingMode,SequenceHeader},video_format::{ChromaFormat,ScanFormat},picture::decode_picture,wavelet::WaveletFilter,quant::{QuantMatrix,slice_quantisers,quant_factor,quant_offset},subband::{subband_dims,slice_band_order}};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"VC-2 HQ bounded packet/parameters")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"VC-2 HQ bounds")}
pub(super) fn spec(s:VideoShape)->Option<(ChromaFormat,u32)>{
 if s.bytes().is_err()||s.width<16||s.height<16||s.width>1920||s.height>1080||s.width%2!=0||s.height%2!=0{return None}
 Some(match s.format{PixelId::Yuv420p8=>(ChromaFormat::Yuv420,8),PixelId::Yuv422p8=>(ChromaFormat::Yuv422,8),PixelId::Yuv444p8=>(ChromaFormat::Yuv444,8),PixelId::Yuv420p10Le=>(ChromaFormat::Yuv420,10),PixelId::Yuv422p10Le=>(ChromaFormat::Yuv422,10),PixelId::Yuv420p12Le=>(ChromaFormat::Yuv420,12),PixelId::Yuv444p12Le=>(ChromaFormat::Yuv444,12),_=>return None})
}
pub fn supported(s:VideoShape)->bool{spec(s).is_some()}
struct Bits<'a>{b:&'a[u8],i:usize}
impl Bits<'_>{
 fn bit(&mut self,implicit:bool)->Result<u32>{let v=if let Some(x)=self.b.get(self.i/8){u32::from((x>>(7-self.i%8))&1)}else if implicit{1}else{return Err(bad())};self.i+=1;Ok(v)}
 fn uint(&mut self,implicit:bool)->Result<u32>{let mut n=1u32;for _ in 0..21{if self.bit(implicit)?==1{return Ok(n-1)}n=(n<<1)|self.bit(implicit)?}Err(bad())}
}
fn check_transform(data:&[u8],seq:&SequenceHeader)->Result<()>{
 let mut b=Bits{b:data.get(4..).ok_or_else(bad)?,i:0};let filter=b.uint(false)?;let depth=b.uint(false)?;
 if !matches!(filter,0|1|3|4)||!(1..=4).contains(&depth){return Err(bad())}
 let sx=b.uint(false)?;let sy=b.uint(false)?;let prefix=b.uint(false)?;let scale=b.uint(false)?;
 if sx==0||sy==0||sx>64||sy>64||sx*sy>1024||prefix!=0||!(1..=255).contains(&scale)||b.bit(false)?!=0{return Err(bad())}
 let matrix=QuantMatrix::default_for(WaveletFilter::from_index(filter).ok_or_else(bad)?,depth).ok_or_else(bad)?;
 let mut p=b.b.get(b.i.div_ceil(8)..).ok_or_else(bad)?;
 let order=slice_band_order(depth,0);
 for y in 0..sy{for x in 0..sx{
  let q=u32::from(*p.first().ok_or_else(bad)?);p=&p[1..];if q>127{return Err(bad())}
  let qs=slice_quantisers(q,&matrix);
  for (w,h) in [(seq.luma_width,seq.luma_height),(seq.chroma_width,seq.chroma_height),(seq.chroma_width,seq.chroma_height)]{
   let len=usize::from(*p.first().ok_or_else(bad)?)*scale as usize;p=&p[1..];let bytes=p.get(..len).ok_or_else(bad)?;p=&p[len..];
   let mut r=Bits{b:bytes,i:0};
   for &(level,orient) in &order{let(w,h)=subband_dims(w,h,depth,level);let(nx,ny)=(w*(x as usize+1)/sx as usize-w*x as usize/sx as usize,h*(y as usize+1)/sy as usize-h*y as usize/sy as usize);
    let qi=qs[level as usize][orient.as_index()];let f=quant_factor(qi)as u64;let off=quant_offset(qi)as u64;
    for _ in 0..nx*ny{let mag=r.uint(true)? as u64;if mag!=0{r.bit(true)?;if(mag*f+off+2)/4>32768{return Err(cap())}}}
   }
  }
 }}
 if !p.is_empty(){return Err(bad())}Ok(())
}
pub fn decode(s:VideoShape,input:&[u8])->Result<Vec<u8>>{
 let(chroma,depth)=spec(s).ok_or_else(bad)?;if input.len()>8*1024*1024{return Err(cap())}
 let mut p=0;let mut prev=0;let mut sequence=None;let mut picture=None;
 for code in [0u8,0x20,0xe8,0x10]{
  let h=ParseInfo::parse(input,p).ok_or_else(bad)?;let n=h.next_parse_offset as usize;
  if h.parse_code!=code||h.previous_parse_offset as usize!=prev||n<13{return Err(bad())}
  let q=input.get(p+13..p+n).ok_or_else(bad)?;
  match code{
   0=>{if q.is_empty()||q.len()>243{return Err(bad())}let seq=std::panic::catch_unwind(||parse_sequence_header(q)).map_err(|_|bad())?.map_err(|_|bad())?;
    let v=&seq.video_params;let pp=seq.parse_parameters;
    if pp.version_major!=2||pp.version_minor!=0||pp.profile!=3||seq.picture_coding_mode!=PictureCodingMode::Frames||v.source_sampling!=ScanFormat::Progressive||v.frame_width!=s.width||v.frame_height!=s.height||v.chroma_format!=chroma||seq.luma_depth!=depth||seq.chroma_depth!=depth||v.frame_rate_numer!=25||v.frame_rate_denom!=1||v.signal_range.luma_offset!=(16<<(depth-8))||v.signal_range.luma_excursion!=(219<<(depth-8))||v.signal_range.chroma_offset!=(128<<(depth-8))||v.signal_range.chroma_excursion!=(224<<(depth-8)){return Err(bad())}sequence=Some(seq);
   }
   0x20=>{if q.is_empty()||q.len()>243{return Err(bad())}}
   0xe8=>{let seq=sequence.as_ref().ok_or_else(bad)?;check_transform(q,seq)?;
    let d=std::panic::catch_unwind(||decode_picture(q,h,seq)).map_err(|_|bad())?.map_err(|_|bad())?;picture=Some(d);}
   0x10=>{if !q.is_empty(){return Err(bad())}}
   _=>unreachable!()
  }
  prev=n;p+=n;
 }
 if p!=input.len(){return Err(bad())}
 let d=picture.ok_or_else(bad)?;let mut out=Vec::new();out.try_reserve_exact(s.bytes()?).map_err(|_|cap())?;
 for v in d.y.into_iter().chain(d.u).chain(d.v){if v<0||v>=(1<<depth){return Err(bad())}if depth==8{out.push(v as u8)}else{out.extend_from_slice(&(v as u16).to_le_bytes())}}
 if out.len()!=s.bytes()?{return Err(bad())}Ok(out)
}
