//! VC-2 HQ intra raw Dirac framing for independent sequences generated as
//! sequence header + auxiliary + HQ picture + end-of-sequence. Fixed
//! sequence-header bytes per epoch, exact forward/backward parse offsets.
//! Matches FFmpeg's intermediate-EOS omission and terminal EOS packet.
//! No sequence/transform entropy decode, inter pictures, or clock inference.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=8<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported VC-2 HQ parse-unit sequence")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"VC-2 parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale VC-2 parser")}
fn be32(b:&[u8])->u32{u32::from_be_bytes(b.try_into().unwrap())}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]enum Phase{Sequence,Aux,Picture,Eos}
#[derive(Debug)]
pub struct AccessUnit{pub packet:Packet,pub picture_number:Option<u32>}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,at:usize,phase:Phase,previous:usize,sequence:Option<Vec<u8>>,offset:u64,pictures:u32,eos:Option<([u8;13],u64)>}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:Vec::new(),at:0,phase:Phase::Sequence,previous:0,sequence:None,offset:0,pictures:0,eos:None}}
 fn packet(&self,b:&[u8],offset:u64,num:Option<u32>)->Result<AccessUnit>{
  Ok(AccessUnit{packet:Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,b)?,PacketHeader{position:Some(offset),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?,picture_number:num})
 }
 fn inner(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{
  if b.len()>65536{return Err(cap())}
  self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);let mut out=Vec::new();
  loop{
   let Some(h)=self.buf.get(self.at..self.at+13)else{break};
   if h[..4]!=*b"BBCD"||be32(&h[9..13])as usize!=self.previous{return Err(bad())}
   let n=be32(&h[5..9])as usize;
   let end=self.at.checked_add(n).ok_or_else(cap)?;
   if end>CAP{return Err(cap())}
   match(self.phase,h[4]){
    (Phase::Sequence,0x00)|(Phase::Aux,0x20) if (14..=256).contains(&n)=>{},
    (Phase::Picture,0xe8) if n>=18=>{},
    (Phase::Eos,0x10) if n==13=>{},
    _=>return Err(bad())
   }
   if self.buf.len()<end{break}
   match self.phase{
    Phase::Sequence=>{
     let data=&self.buf[self.at+13..end];
     if self.sequence.as_ref().is_some_and(|p|p.as_slice()!=data){return Err(bad())}
     if self.sequence.is_none(){self.sequence=Some(data.to_vec())}
     // Prior EOS is omitted once a subsequent independent sequence is
     // confirmed, exactly as the bounded FFmpeg parser reference does.
     self.eos=None;self.phase=Phase::Aux
    },
    Phase::Aux=>self.phase=Phase::Picture,
    Phase::Picture=>{
     let num=be32(&self.buf[self.at+13..self.at+17]);
     if num!=self.pictures{return Err(bad())}
     let pictures=self.pictures.checked_add(1).ok_or_else(cap)?;
     let next=self.offset.checked_add(end as u64).ok_or_else(cap)?;
     let q=self.packet(&self.buf[..end],self.offset,Some(num))?;
     out.push(q);self.pictures=pictures;self.offset=next;self.buf.drain(..end);self.at=0;self.previous=n;self.phase=Phase::Eos;continue
    },
    Phase::Eos=>{
     let next=self.offset.checked_add(13).ok_or_else(cap)?;
     self.eos=Some((self.buf[..13].try_into().unwrap(),self.offset));
     self.buf.drain(..13);self.offset=next;self.at=0;self.previous=0;self.phase=Phase::Sequence;continue
    }
   }
   self.at=end;self.previous=n;
  }
  if self.buf.len()>CAP{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 /// Terminal EOS is emitted separately at EOF; intermediate EOS units are
 /// suppressed by design. Position remains the original elementary offset.
 pub fn finish(&mut self)->Result<AccessUnit>{if self.closed{return Err(state())}self.closed=true;if self.pictures==0||self.phase!=Phase::Sequence||!self.buf.is_empty(){return Err(bad())}
  let (eos,pos)=self.eos.take().ok_or_else(bad)?;self.packet(&eos,pos,None)
 }
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_dirac("dirac",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;
 let mut pos=0u64;let mut number=0u32;let mut out=Vec::new();
 let mut append=|a:AccessUnit|->Result<()>{
  let q=a.packet;if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}
  let d=q.payload().as_slice();if let Some(n)=a.picture_number{if n!=number{return Err(bad())}number+=1;pos+=d.len()as u64+13}else{if d.len()!=13{return Err(bad())}}
  out.try_reserve(4+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(d);Ok(())
 };
 for b in input.chunks(chunk){for a in p.feed(b)?{append(a)?;}}
 // Position of the terminal EOS follows final picture, while pos tracks
 // the start of the next independent sequence; subtract one EOS extent.
 let a=p.finish()?;let q=a.packet;if q.position()!=Some(pos-13)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key||a.picture_number.is_some(){return Err(bad())}
 let d=q.payload().as_slice();if d.len()!=13{return Err(bad())}out.extend_from_slice(&13u32.to_le_bytes());out.extend_from_slice(d);Ok(out)
}
#[test]fn state_and_truncation(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(128));assert!(p.feed(b"BBCD").unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[0;13]).is_err());assert!(p.reset(Epoch(1)).is_err())}
