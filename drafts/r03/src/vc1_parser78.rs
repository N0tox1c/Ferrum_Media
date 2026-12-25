//! VC-1 Advanced Profile progressive Annex-B start-code framing.
//! Bounded fixed coded geometry, sequence and closed entry-point headers,
//! one frame NAL per AU (optional EOS on final frame), shallow PTYPE
//! classification. No BI, field/slice NALs, display/HRD extensions, entropy
//! decode, clock inference or main/simple-profile RCV framing.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=4<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported VC-1 advanced framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"VC-1 parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale VC-1 parser")}
struct Bits{raw:Vec<u8>,p:usize}
impl Bits{
 fn new(src:&[u8])->Result<Self>{
 let mut raw=Vec::new();raw.try_reserve_exact(src.len()).map_err(|_|cap())?;let mut z=0;
 for (i,&v) in src.iter().enumerate(){if z==2{if v==3{if src.get(i+1).is_none_or(|&b|b>3){return Err(bad())}z=0;continue}if v<3{return Err(bad())}}
 raw.push(v);z=if v==0{z+1}else{0};
 }Ok(Self{raw,p:0})
 }
 fn read(&mut self,n:usize)->Result<u32>{let mut r=0u32;for _ in 0..n{let v=*self.raw.get(self.p/8).ok_or_else(bad)?;r=(r<<1)|u32::from((v>>(7-self.p%8))&1);self.p+=1}Ok(r)}
 fn tail(&mut self)->Result<()>{if self.read(1)?!=1{return Err(bad())}while self.p<self.raw.len()*8{if self.read(1)?!=0{return Err(bad())}}Ok(())}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub struct Format{pub width:u32,pub height:u32,pub level:u8}
fn sequence(raw:&[u8])->Result<Format>{
 if raw.len()>256{return Err(bad())}let mut b=Bits::new(raw)?;
 if b.read(2)?!=3{return Err(bad())}let level=b.read(3)?;if level>4||b.read(2)?!=1{return Err(bad())}
 b.read(3)?;b.read(5)?;b.read(1)?;
 let width=(b.read(12)?+1)*2;let height=(b.read(12)?+1)*2;
 if width>4096||height>4096||b.read(4)?!=0||b.read(1)?!=1||b.read(3)?!=0{return Err(bad())}
 b.tail()?;Ok(Format{width,height,level:level as u8})
}
fn entry(raw:&[u8])->Result<()>{
 if raw.len()>256{return Err(bad())}let mut b=Bits::new(raw)?;
 // Closed progressive entry; no panscan/reference distance, no extended
 // MV or range map, no coded-size override. Keep coding-tool flags opaque
 // only where their values do not change the remaining header extent.
 if b.read(1)?!=0||b.read(1)?!=1||b.read(2)?!=0{return Err(bad())}
 b.read(1)?;b.read(1)?;if b.read(1)?!=0{return Err(bad())}
 b.read(2)?;b.read(1)?;b.read(1)?;b.read(2)?;
 if b.read(3)?!=0{return Err(bad())}b.tail()
}
fn picture(raw:&[u8])->Result<u8>{
 if raw.is_empty(){return Err(bad())}let mut b=Bits::new(raw)?;
 // Progressive PTYPE: P=0 B=10 I=110 BI=1110 (unsupported) skipped=1111.
 if b.read(1)?==0{Ok(0)}else if b.read(1)?==0{Ok(1)}else if b.read(1)?==0{Ok(2)}else if b.read(1)?==0{Err(bad())}else{Ok(4)}
}
#[derive(Debug)]pub struct AccessUnit{pub packet:Packet,pub format:Format,pub picture:u8}
pub struct Parser{
 budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,at:usize,look:usize,offset:u64,
 format:Option<Format>,entry:bool,frame:Option<u8>,sequence_pending:bool,eos:bool,
}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:Vec::new(),at:0,look:4,offset:0,format:None,entry:false,frame:None,sequence_pending:false,eos:false}}
 fn segment(&mut self,end:usize)->Result<()>{
 let h=self.buf.get(self.at..self.at+4).ok_or_else(bad)?;if h[..3]!=[0,0,1]||end<self.at+4||self.eos{return Err(bad())}
 let body=&self.buf[self.at+4..end];
 match h[3]{
 15 if self.frame.is_none()&&!self.sequence_pending=>{let f=sequence(body)?;if self.format.is_some_and(|x|x!=f){return Err(bad())}self.format=Some(f);self.entry=false;self.sequence_pending=true;},
 14 if self.frame.is_none()&&self.format.is_some()&&!self.entry=>{entry(body)?;self.entry=true;},
 13 if self.frame.is_none()&&self.entry=>{let p=picture(body)?;if self.sequence_pending&&p!=2{return Err(bad())}self.frame=Some(p);self.sequence_pending=false;},
 10 if self.frame.is_some()&&body.is_empty()=>{self.eos=true;},
 _=>return Err(bad())
 }Ok(())
 }
 fn emit(&mut self,n:usize)->Result<AccessUnit>{
 if n>CAP{return Err(cap())}let f=self.format.ok_or_else(bad)?;let picture=self.frame.ok_or_else(bad)?;
 let next=self.offset.checked_add(n as u64).ok_or_else(cap)?;
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..n])?,PacketHeader{position:Some(self.offset),flags:PacketFlags{key:picture==2,..Default::default()},..Default::default()},Default::default())?;
 self.buf.drain(..n);self.offset=next;self.at=0;self.look=4;self.frame=None;
 Ok(AccessUnit{packet:q,format:f,picture})
 }
 fn inner(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{
 if b.len()>65536||self.buf.len()+b.len()>CAP+65536{return Err(cap())}
 self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);let mut out=Vec::new();
 if self.buf.len()>=3&&self.buf[..3]!=[0,0,1]{return Err(bad())}
 loop{
 if self.look>self.buf.len(){break}
 let Some(rel)=self.buf[self.look..].windows(3).position(|w|w==[0,0,1])else{self.look=self.look.max(self.buf.len().saturating_sub(2));break};
 let end=self.look+rel;
 if end+4>self.buf.len(){self.look=end;break}
 self.segment(end)?;
 let next=self.buf[end+3];
 if self.frame.is_some()&&matches!(next,15|14|13){if self.eos{return Err(bad())}out.try_reserve(1).map_err(|_|cap())?;out.push(self.emit(end)?);}
 else{self.at=end;self.look=end+4;}
 }if self.buf.len()>CAP{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<AccessUnit>{if self.closed{return Err(state())}self.closed=true;if self.buf.is_empty(){return Err(bad())}let n=self.buf.len();self.segment(n)?;self.emit(n)}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}let mut p=crate::parser::ParserCatalog::new()?.open_vc1_78("vc1",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;
 let mut pos=0;let mut out=Vec::new();
 let mut append=|a:AccessUnit|->Result<()>{let q=a.packet;if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||q.flags().key!=(a.picture==2){return Err(bad())}
 let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(14+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&a.format.width.to_le_bytes());out.extend_from_slice(&a.format.height.to_le_bytes());out.push(a.format.level);out.push(a.picture);out.extend_from_slice(d);Ok(())};
 for b in input.chunks(chunk){for a in p.feed(b)?{append(a)?;}}
 append(p.finish()?)?;Ok(out)
}
#[test]fn state_and_partial(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(64));assert!(p.feed(&[0,0]).unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[1,2,3]).is_err());assert!(p.reset(Epoch(1)).is_err())}
