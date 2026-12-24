//! ProRes progressive 422 version0 packet framing and color-description
//! edits. This does not decode entropy or expand the old codec profile.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags,PacketAnnotations};
use oxideav_prores::frame::{self,ChromaFormat};
const CAP:usize=8*1024*1024;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"ProRes progressive 422 framing")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale ProRes framing")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"ProRes framing extent")}
fn guarded<T>(f:impl FnOnce()->oxideav_core::Result<T>)->Result<T>{std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_|bad())?.map_err(|_|bad())}
fn extent(b:&[u8])->Result<usize>{if b.len()<8||&b[4..8]!=b"icpf"{return Err(bad());}let n=u32::from_be_bytes(b[..4].try_into().unwrap())as usize;if !(36..=CAP).contains(&n){return Err(limit());}Ok(n)}
fn check(b:&[u8])->Result<(u16,u16)>{
 if extent(b)?!=b.len(){return Err(bad());}
 let(h,picture)=guarded(||frame::parse_frame(b))?;
 if !(16..=1920).contains(&h.width)||!(16..=1080).contains(&h.height)||h.width%2!=0||h.chroma_format!=ChromaFormat::Y422||h.interlace_mode!=0||h.alpha_channel_type!=0||h.bitstream_version!=0||h.aspect_ratio_information!=0||!matches!(h.frame_rate_code,0|3){return Err(bad());}
 if h.frame_header_size as usize!=20+64*usize::from(h.load_luma_quantization_matrix)+64*usize::from(h.load_chroma_quantization_matrix)||h.luma_qmat.contains(&0)||h.chroma_qmat.contains(&0){return Err(bad());}
 let(ph,rest)=guarded(||frame::parse_picture_header(picture))?;
 if ph.picture_header_size!=8||ph.picture_size as usize!=picture.len(){return Err(bad());}
 let count=frame::slice_count((h.width as usize).div_ceil(16),ph.log2_desired_slice_size_in_mb,(h.height as usize).div_ceil(16));
 if count==0||count>120*68||rest.len()<count*2{return Err(bad());}
 let(table,mut payload)=rest.split_at(count*2);
 for size in table.chunks_exact(2){
  let n=u16::from_be_bytes(size.try_into().unwrap())as usize;
  let slice=payload.get(..n).ok_or_else(bad)?;payload=&payload[n..];
  let(sh,body)=guarded(||frame::parse_slice_header(slice,false))?;
  if sh.slice_header_size!=6||sh.coded_size_of_y_data==0||sh.coded_size_of_cb_data==0||(sh.coded_size_of_y_data as usize+sh.coded_size_of_cb_data as usize)>=body.len(){return Err(bad());}
 }
 if !payload.is_empty(){return Err(bad());}Ok((h.width,h.height))
}
pub struct Metadata{p:u8,t:u8,m:u8,budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl Metadata{
 pub fn new(primaries:u8,transfer:u8,matrix:u8,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Result<Self>{
  if !matches!(primaries,0|1|5|6|9|11|12)||!matches!(transfer,0|1|16|18)||!matches!(matrix,0|1|6|9){return Err(bad());}
  Ok(Self{p:primaries,t:transfer,m:matrix,budget,stream,epoch,closed:false})
 }
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state());}
  if !p.flags().key||p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad());}
  let b=p.payload().as_slice();check(b)?;
  if b.len()>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit());}
  let mut v=Vec::new();v.try_reserve_exact(b.len()).map_err(|_|limit())?;v.extend_from_slice(b);v[22..25].copy_from_slice(&[self.p,self.t,self.m]);let mut a=PacketAnnotations::default();for tag in p.metadata(){a.push_tag(tag.clone())?;}
  Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&v)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},a)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state());}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state());}self.epoch=e;self.closed=false;Ok(())}
}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,failed:bool,buf:Vec<u8>,offset:u64,shape:Option<(u16,u16)>}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,failed:false,buf:vec![],offset:0,shape:None}}
 fn inner(&mut self,chunk:&[u8])->Result<Vec<Packet>>{
  if chunk.len()>65536{return Err(limit());}self.buf.try_reserve(chunk.len()).map_err(|_|limit())?;self.buf.extend_from_slice(chunk);let mut out=vec![];let mut pos=0;
  while self.buf.len()-pos>=8{
   let n=extent(&self.buf[pos..])?;if self.buf.len()-pos<n{break;}
   let b=&self.buf[pos..pos+n];let shape=check(b)?;if self.shape.is_some_and(|x|x!=shape){return Err(bad());}
   let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,b)?,PacketHeader{position:Some(self.offset),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
   self.offset=self.offset.checked_add(n as u64).ok_or_else(limit)?;self.shape=Some(shape);out.push(q);pos+=n;
  }
  self.buf.drain(..pos);if self.buf.len()>CAP{return Err(limit());}Ok(out)
 }
 pub fn feed(&mut self,chunk:&[u8])->Result<Vec<Packet>>{if self.closed||self.failed{return Err(state());}let r=self.inner(chunk);if r.is_err(){self.failed=true;}r}
 pub fn finish(&mut self)->Result<()>{if self.closed||self.failed{return Err(state());}if !self.buf.is_empty()||self.shape.is_none(){self.failed=true;return Err(bad());}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state());}self.epoch=e;self.closed=false;self.failed=false;self.buf.clear();self.offset=0;self.shape=None;Ok(())}
}
pub fn fixture_metadata(p:u8,t:u8,m:u8,b:&[u8])->Result<Vec<u8>>{
 let budget=MemoryBudget::new(24*1024*1024);let s=StreamId(0);let e=Epoch(0);let ts=Some(fm_core::Timestamp::new(-7,fm_core::TimeBase::new(1,25)?));
 if b.len()>CAP{return Err(limit());}
 let q=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:ts,dts:ts,flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_prores_metadata("prores_metadata",p,t,m,budget,s,e)?;let o=f.transform(&q)?;if o.pts()!=q.pts()||o.dts()!=q.dts()||o.flags()!=q.flags(){return Err(bad());}f.finish()?;Ok(o.payload().as_slice().to_vec())
}
pub fn fixture_parser(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.is_empty()||input.len()>16*1024*1024{return Err(limit());}
 let mut f=crate::parser::ParserCatalog::new()?.open_prores("prores",StreamId(0),Epoch(0),MemoryBudget::new(16*1024*1024))?;let mut pos=0;let mut out=vec![];
 for c in input.chunks(chunk){for q in f.feed(c)?{if q.pts().is_some()||q.dts().is_some()||q.position()!=Some(pos)||!q.flags().key{return Err(bad());}let b=q.payload().as_slice();pos+=b.len()as u64;out.extend_from_slice(&(b.len()as u32).to_le_bytes());out.extend_from_slice(b);}}
 f.finish()?;if pos!=input.len()as u64{return Err(bad());}Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn extent_and_reset(){assert!(extent(b"\0\0\0\x24aprh").is_err());assert!(extent(b"\0\0\0\x20icpf").is_err());assert_eq!(extent(b"\0\0\0\x24icpf").unwrap(),36);let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(64));assert!(p.feed(b"\0\0\0").unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(b"\0").is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(b"\0\0\0\x24aprh").is_err());assert!(p.reset(Epoch(1)).is_err());}}
