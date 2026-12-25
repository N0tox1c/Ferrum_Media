//! GIF87a/GIF89a single logical-screen stream parser, including animated
//! image fragments. Global/local palettes, bounded image rectangles, GCE
//! and initial Netscape loop extension; LZW subblock framing, not decoding.
//! First packet carries header/table, later packets carry image updates;
//! final packet includes trailer as in FFmpeg gif_pipe. No concatenated
//! GIF files, comments, plain-text/application variants or clock inference.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=8<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported GIF image stream framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"GIF parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale GIF parser")}
fn word(b:&[u8])->u16{u16::from_le_bytes(b.try_into().unwrap())}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]enum Phase{Header,Blocks,Lzw,Subblocks,Boundary,Ended}
#[derive(Debug)]
pub struct AccessUnit{pub packet:Packet,pub width:u16,pub height:u16}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,phase:Phase,at:usize,offset:u64,width:u16,height:u16,global:usize,frames:u64,loop_seen:bool,gce:Option<Option<u8>>,seen_data:bool}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:Vec::new(),phase:Phase::Header,at:0,offset:0,width:0,height:0,global:0,frames:0,loop_seen:false,gce:None,seen_data:false}}
 fn emit(&mut self,n:usize)->Result<AccessUnit>{
  if n>CAP{return Err(cap())}
  let next=self.offset.checked_add(n as u64).ok_or_else(cap)?;
  let frames=self.frames.checked_add(1).ok_or_else(cap)?;
  let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..n])?,PacketHeader{position:Some(self.offset),flags:PacketFlags{key:self.frames==0,..Default::default()},..Default::default()},Default::default())?;
  self.frames=frames;self.offset=next;self.buf.drain(..n);self.at=0;self.gce=None;self.seen_data=false;
  Ok(AccessUnit{packet:q,width:self.width,height:self.height})
 }
 fn inner(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{
  if b.len()>65536{return Err(cap())}
  self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);let mut out=Vec::new();
  loop{
   if self.at>CAP{return Err(cap())}
   match self.phase{
    Phase::Header=>{
     let Some(h)=self.buf.get(..13)else{break};
     if &h[..6]!=b"GIF87a"&&&h[..6]!=b"GIF89a"{return Err(bad())}
     let w=word(&h[6..8]);let hgt=word(&h[8..10]);let global=2usize<<(h[10]&7);
     if !(1..=4096).contains(&w)||!(1..=4096).contains(&hgt)||h[10]&128==0||usize::from(h[11])>=global||h[12]!=0{return Err(bad())}
     let end=13+3*global;if self.buf.len()<end{break}
     self.width=w;self.height=hgt;self.global=global;self.at=end;self.phase=Phase::Blocks
    },
    Phase::Blocks=>{
     let Some(&v)=self.buf.get(self.at)else{break};
     if v==0x21{
      let Some(&label)=self.buf.get(self.at+1)else{break};
      if label==0xf9{
       let Some(g)=self.buf.get(self.at..self.at+8)else{break};
       if self.gce.is_some()||g[2]!=4||g[3]&0xe2!=0||((g[3]>>2)&7)>3||g[7]!=0{return Err(bad())}
       self.gce=Some(if g[3]&1!=0{Some(g[6])}else{None});self.at+=8
      }else if label==0xff{
       let Some(g)=self.buf.get(self.at..self.at+19)else{break};
       if self.frames!=0||self.loop_seen||self.gce.is_some()||g[2..16]!=*b"\x0bNETSCAPE2.0\x03\x01"||g[18]!=0{return Err(bad())}
       self.loop_seen=true;self.at+=19
      }else{return Err(bad())}
     }else if v==0x2c{
      let Some(g)=self.buf.get(self.at..self.at+10)else{break};
      let x=u32::from(word(&g[1..3]));let y=u32::from(word(&g[3..5]));let w=u32::from(word(&g[5..7]));let h=u32::from(word(&g[7..9]));let flag=g[9];
      if w==0||h==0||x+w>u32::from(self.width)||y+h>u32::from(self.height)||flag&0x18!=0{return Err(bad())}
      let local=if flag&128!=0{2usize<<(flag&7)}else{0};let active=if local>0{local}else{self.global};
      if self.gce.flatten().is_some_and(|t|usize::from(t)>=active){return Err(bad())}
      let end=self.at+10+3*local;if self.buf.len()<end{break}self.at=end;self.phase=Phase::Lzw;
     }else{return Err(bad())}
    },
    Phase::Lzw=>{let Some(&v)=self.buf.get(self.at)else{break};if !(2..=8).contains(&v){return Err(bad())}self.at+=1;self.phase=Phase::Subblocks},
    Phase::Subblocks=>{
     let Some(&n)=self.buf.get(self.at)else{break};if n==0{if !self.seen_data{return Err(bad())}self.at+=1;self.phase=Phase::Boundary;continue}
     let end=self.at+1+usize::from(n);if self.buf.len()<end{break}self.at=end;self.seen_data=true
    },
    Phase::Boundary=>{
     let Some(&v)=self.buf.get(self.at)else{break};
     if v==0x3b{let q=self.emit(self.at+1)?;out.push(q);self.phase=Phase::Ended}
     else if v==0x21||v==0x2c{let q=self.emit(self.at)?;out.push(q);self.phase=Phase::Blocks}
     else{return Err(bad())}
    },
    Phase::Ended=>{if !self.buf.is_empty(){return Err(bad())}break}
   }
  }
  if self.buf.len()>CAP{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.frames==0||self.phase!=Phase::Ended||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_gif("gif",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;
 let mut pos=0;let mut out=Vec::new();let mut first=true;
 for b in input.chunks(chunk){for a in p.feed(b)?{
  let q=a.packet;if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||q.flags().key!=first{return Err(bad())}
  let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(9+d.len()).map_err(|_|cap())?;
  out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&a.width.to_le_bytes());out.extend_from_slice(&a.height.to_le_bytes());out.push(u8::from(first));out.extend_from_slice(d);first=false
 }}
 p.finish()?;Ok(out)
}
#[test]fn state_and_truncation(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(128));assert!(p.feed(b"GIF89a").unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[0;13]).is_err());assert!(p.reset(Epoch(1)).is_err())}
