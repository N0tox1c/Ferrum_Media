//! SMPTE IMX MPEG-2 picture KLV prefix insertion. Qualified 720x480 /
//! 720x576 4:2:2 intra frame pictures with ordinary sequence header and
//! one slice per macroblock row. No MXF container, D-10 bitrate/VBV,
//! entropy, interlaced field picture or general MPEG-2 validation claim.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags,PacketAnnotations};
const CAP:usize=8<<20;
// SMPTE UL for MPEG D-10 picture essence element.
const UL:[u8;16]=[0x06,0x0e,0x2b,0x34,0x01,0x02,0x01,0x01,0x0d,0x01,0x03,0x01,0x05,0x01,0x01,0x00];
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"IMX MPEG-2 intra picture framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"IMX KLV extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale IMX filter")}
fn inspect(b:&[u8])->Result<()>{
 if b.len()>CAP-20{return Err(cap())}
 let mut at=0;let mut seq=false;let mut height=0u32;let mut rate=0u8;let mut ext=false;let mut gop=false;let mut picture=false;let mut coding=false;let mut row=0u32;
 while at<b.len(){
  let h=b.get(at..at+4).ok_or_else(bad)?;if h[..3]!=[0,0,1]{return Err(bad())}
  let pos=at+4;let end=b[pos..].windows(3).position(|w|w==[0,0,1]).map_or(b.len(),|i|pos+i);let data=&b[pos..end];
  match h[3]{
   0xb3 if at==0&&data.len()==8=>{
    let w=u32::from(data[0])*16+u32::from(data[1]>>4);height=u32::from(data[1]&15)*256+u32::from(data[2]);rate=data[3]&15;
    if w!=720||!matches!((height,rate),(576,3)|(480,4))||data[7]&7!=0{return Err(bad())}seq=true;
   },
   0xb5 if seq&&!ext&&!picture&&data.len()==6=>{
    // Sequence extension id 1; chroma_format=2 (4:2:2).
    if data[0]>>4!=1||(data[1]>>1)&3!=2||data[1]&1!=0||data[2]&0xe0!=0||data[5]!=0{return Err(bad())}ext=true;
   },
   0xb8 if ext&&!gop&&!picture&&data.len()==4=>gop=true,
   0 if ext&&!picture&&data.len()==4=>{
    if (data[1]>>3)&7!=1{return Err(bad())}picture=true;
   },
   0xb5 if picture&&!coding&&data.len()==5=>{
    if data[0]>>4!=8||data[2]&3!=3{return Err(bad())}coding=true;
   },
   s@1..=0xaf if coding=>{
    if u32::from(s)!=row+1||data.len()<2||data[0]>>3==0{return Err(bad())}row+=1;
   },
   0xb7 if coding&&row==height.div_ceil(16)&&data.is_empty()&&end==b.len()=>{},
   _=>return Err(bad())
  }at=end;
 }
 if !(seq&&ext&&picture&&coding&&row==height.div_ceil(16))||rate==0{return Err(bad())}Ok(())
}
pub struct Filter{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl Filter{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{budget,stream,epoch,closed:false}}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  if !p.flags().key||p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}
  let b=p.payload().as_slice();inspect(b)?;
  let len=b.len().checked_add(20).ok_or_else(cap)?;if len>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap())}
  let mut v=Vec::new();v.try_reserve_exact(len).map_err(|_|cap())?;
  v.extend_from_slice(&UL);v.push(0x83);v.extend_from_slice(&(b.len()as u32).to_be_bytes()[1..]);v.extend_from_slice(b);
  let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
  Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&v)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}self.epoch=e;self.closed=false;Ok(())}
}
pub fn fixture(mut input:&[u8])->Result<Vec<u8>>{
 if input.is_empty()||input.len()>16<<20{return Err(cap())}
 let budget=MemoryBudget::new(24<<20);let s=StreamId(0);let e=Epoch(0);let tb=TimeBase::new(1,25)?;let mut tick=0;
 let mut f=crate::bsf::BsfCatalog::new()?.open_imxdump("imxdump",budget.clone(),s,e)?;let mut out=vec![];
 while !input.is_empty(){let h=input.get(..4).ok_or_else(bad)?;let n=u32::from_le_bytes(h.try_into().unwrap())as usize;input=&input[4..];let b=input.get(..n).ok_or_else(bad)?;input=&input[n..];let pts=Some(Timestamp::new(tick,tb));let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(1,tb)),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
  let q=f.transform(&p)?;if q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.flags()!=p.flags(){return Err(bad())}
  let b=q.payload().as_slice();out.extend_from_slice(&(b.len()as u32).to_le_bytes());out.extend_from_slice(b);tick+=1;
 }f.finish()?;Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn state_and_truncation(){assert!(inspect(&[]).is_err());assert!(inspect(&[0,0,1,0xb3]).is_err());let mut f=Filter::new(MemoryBudget::new(1),StreamId(0),Epoch(0));assert!(f.finish().is_ok());assert!(f.finish().is_err());assert!(f.reset(Epoch(1)).is_ok());}}
