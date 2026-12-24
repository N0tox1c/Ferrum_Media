//! Native VP9 superframe construction from caller-aligned hidden frames
//! followed by one shown frame. No entropy decode or raw-stream framing.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=4*1024*1024;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid VP9 merge framing/clock")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale VP9 merge")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"VP9 merge extent")}
fn classify(b:&[u8])->Result<(bool,bool)>{
 if b.len()<2||b.len()>CAP{return Err(bad());}
 let m=b[b.len()-1];if m&0xe0==0xc0{let n=2+usize::from((m&7)+1)*usize::from(((m>>3)&3)+1);if b.len()>=n&&b[b.len()-n]==m{return Err(bad());}}
 // profile0 only, marker 10, profile bits 00.
 if b[0]&0xf0!=0x80{return Err(bad());}
 if b[0]&8!=0{return Ok((true,false));} // show_existing_frame
 let key=b[0]&4==0;let shown=b[0]&2!=0;
 if key&&(!shown||b.len()<5||b[1..4]!=[0x49,0x83,0x42]){return Err(bad());}
 Ok((shown,key))
}
pub struct Merge{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,pending:Vec<Packet>,bytes:usize}
impl Merge{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{budget,stream,epoch,closed:false,pending:Vec::new(),bytes:0}}
 pub fn transform(&mut self,p:&Packet)->Result<Option<Packet>>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state());}
  let b=p.payload().as_slice();let (shown,key)=classify(b)?;
  if p.flags().corrupt||p.flags().discard||p.flags().key!=key{return Err(bad());}
  if !shown||!self.pending.is_empty(){
   if !p.side_data().is_empty()||!p.metadata().is_empty(){return Err(bad());}
   if let Some(first)=self.pending.first(){
    if first.dts()!=p.dts()||first.duration()!=p.duration(){return Err(bad());}
   }
  }
  if !shown{
   if p.pts().is_some()||self.pending.len()>=7{return Err(bad());}
   let bytes=self.bytes.checked_add(b.len()).filter(|&n|n<CAP).ok_or_else(limit)?;
   // Own bounded budget-backed copy rather than retaining uncharged external input.
   let hdr=PacketHeader{pts:None,dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()};
   let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,b)?,hdr,Default::default())?;
   self.pending.push(q);self.bytes=bytes;return Ok(None)
  }
  if self.pending.is_empty(){return Ok(Some(p.clone()));}
  if key{return Err(bad());}
  let count=self.pending.len()+1;let max=self.pending.iter().map(|p|p.payload().len()).chain(std::iter::once(b.len())).max().unwrap();
  let width=if max<=255{1}else if max<=65535{2}else if max<=16777215{3}else{4};
  let extent=self.bytes.checked_add(b.len()).and_then(|n|n.checked_add(2+width*count)).filter(|&n|n<=CAP).ok_or_else(limit)?;
  let marker=0xc0|(((width-1)as u8)<<3)|((count-1)as u8);
  if extent>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit());}
  let mut v=Vec::new();v.try_reserve_exact(extent).map_err(|_|limit())?;
  for x in &self.pending{v.extend_from_slice(x.payload().as_slice());}v.extend_from_slice(b);v.push(marker);
  for n in self.pending.iter().map(|p|p.payload().len()).chain(std::iter::once(b.len())){v.extend_from_slice(&(n as u32).to_le_bytes()[..width]);}
  v.push(marker);
  let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&v)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},Default::default())?;
  self.pending.clear();self.bytes=0;Ok(Some(q))
 }
 pub fn finish(&mut self)->Result<()>{if self.closed||!self.pending.is_empty(){return Err(state());}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state());}self.epoch=e;self.closed=false;self.pending.clear();self.bytes=0;Ok(())}
}
pub fn fixture(mut input:&[u8])->Result<Vec<u8>>{
 if input.is_empty()||input.len()>16*1024*1024{return Err(limit());}
 let budget=MemoryBudget::new(16*1024*1024);let s=StreamId(0);let e=Epoch(0);let base=TimeBase::new(1,25)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_vp9_merge("vp9_superframe",budget.clone(),s,e)?;let mut output=Vec::new();let mut ticks=0;
 while !input.is_empty(){let h=input.get(..4).ok_or_else(bad)?;let n=u32::from_le_bytes(h.try_into().unwrap())as usize;input=&input[4..];let b=input.get(..n).ok_or_else(bad)?;input=&input[n..];let (shown,key)=classify(b)?;
 let ts=Some(Timestamp::new(ticks,base));let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:if shown{ts}else{None},dts:ts,duration:Some(Timestamp::new(1,base)),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
 if let Some(q)=f.transform(&p)?{if !shown||q.pts()!=ts||q.dts()!=ts||q.duration()!=p.duration(){return Err(bad());}let b=q.payload().as_slice();output.extend_from_slice(&(b.len()as u32).to_le_bytes());output.extend_from_slice(b);ticks+=1}else if shown{return Err(bad());}
 }
 f.finish()?;Ok(output)
}
#[cfg(test)]mod tests{
use super::*;
#[test]fn carry_epoch_and_index(){
 let budget=MemoryBudget::new(128);let s=StreamId(0);let e=Epoch(0);let base=TimeBase::new(1,25).unwrap();
 let p=|b:&[u8],shown:bool,t:i64|Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b).unwrap(),PacketHeader{pts:if shown{Some(Timestamp::new(t,base))}else{None},dts:Some(Timestamp::new(t,base)),duration:Some(Timestamp::new(1,base)),..Default::default()},Default::default()).unwrap();
 let mut f=Merge::new(budget.clone(),s,e);assert!(f.transform(&p(&[0x84,1,2],false,-4)).unwrap().is_none());assert!(f.finish().is_err());assert!(f.transform(&p(&[0x86,3],true,-3)).is_err());
 let q=f.transform(&p(&[0x86,3],true,-4)).unwrap().unwrap();assert_eq!(q.payload().as_slice(),[0x84,1,2,0x86,3,0xc1,3,2,0xc1]);assert_eq!(q.pts(),Some(Timestamp::new(-4,base)));f.finish().unwrap();f.reset(Epoch(1)).unwrap();assert!(f.transform(&p(&[0x86,3],true,-4)).is_err());
}
}
