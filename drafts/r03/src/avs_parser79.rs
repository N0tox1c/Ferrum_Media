//! AVS1 JiZhun/CAVS and AVS2 progressive 8-bit 4:2:0 Annex-B
//! start-code envelope. Sequence prefix geometry, I/non-I picture
//! start, opaque slice/user/extension units, optional final sequence end.
//! No entropy decode, full sequence/picture syntax, AVS3 or clock inference.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=4<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported AVS1/AVS2 envelope")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AVS parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale AVS parser")}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub enum Kind{Cavs,Avs2}
struct Bits<'a>{b:&'a[u8],p:usize}
impl Bits<'_>{fn read(&mut self,n:usize)->Result<u32>{let mut r=0u32;for _ in 0..n{let x=*self.b.get(self.p/8).ok_or_else(bad)?;r=(r<<1)|u32::from((x>>(7-self.p%8))&1);self.p+=1}Ok(r)}}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub struct Format{pub width:u32,pub height:u32,pub level:u8}
fn sequence(kind:Kind,raw:&[u8])->Result<Format>{
 if !(12..=4096).contains(&raw.len()){return Err(bad())}let mut b=Bits{b:raw,p:0};
 if b.read(8)?!=0x20{return Err(bad())}let level=b.read(8)?;
 if level==0||b.read(1)?!=1||(kind==Kind::Avs2&&b.read(1)?!=0){return Err(bad())}
 let width=b.read(14)?;let height=b.read(14)?;if !(16..=4096).contains(&width)||!(16..=4096).contains(&height)||width%2!=0||height%2!=0||b.read(2)?!=1||b.read(3)?!=1{return Err(bad())}
 Ok(Format{width,height,level:level as u8})
}
#[derive(Debug)]pub struct AccessUnit{pub packet:Packet,pub format:Format}
pub struct Parser{
 budget:MemoryBudget,stream:StreamId,epoch:Epoch,kind:Kind,closed:bool,buf:Vec<u8>,at:usize,look:usize,offset:u64,
 format:Option<Format>,frame:Option<bool>,sequence_pending:bool,eos:bool,
}
impl Parser{
 pub fn new(kind:Kind,stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,kind,closed:false,buf:Vec::new(),at:0,look:4,offset:0,format:None,frame:None,sequence_pending:false,eos:false}}
 fn segment(&mut self,end:usize)->Result<()>{
 let h=self.buf.get(self.at..self.at+4).ok_or_else(bad)?;if h[..3]!=[0,0,1]||end<self.at+4||self.eos{return Err(bad())}
 let body=&self.buf[self.at+4..end];
 match h[3]{
 0xb0 if self.frame.is_none()&&!self.sequence_pending=>{let f=sequence(self.kind,body)?;if self.format.is_some_and(|x|x!=f){return Err(bad())}self.format=Some(f);self.sequence_pending=true;},
 0xb3|0xb6 if self.frame.is_none()&&self.format.is_some()&&body.len()>=4=>{let key=h[3]==0xb3;if self.sequence_pending&&!key{return Err(bad())}self.frame=Some(key);self.sequence_pending=false},
 0x00..=0xaf if self.frame.is_some()&&!body.is_empty()=>{},
 0xb2|0xb5 if self.format.is_some()&&!body.is_empty()=>{},
 0xb1 if self.frame.is_some()&&body.is_empty()=>{self.eos=true;},
 _=>return Err(bad())
 }Ok(())
 }
 fn emit(&mut self,n:usize)->Result<AccessUnit>{
 if n>CAP{return Err(cap())}let f=self.format.ok_or_else(bad)?;let key=self.frame.ok_or_else(bad)?;
 let next=self.offset.checked_add(n as u64).ok_or_else(cap)?;
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..n])?,PacketHeader{position:Some(self.offset),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
 self.buf.drain(..n);self.offset=next;self.at=0;self.look=4;self.frame=None;
 Ok(AccessUnit{packet:q,format:f})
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
 if self.frame.is_some()&&matches!(next,0xb0|0xb3|0xb6){if self.eos{return Err(bad())}out.try_reserve(1).map_err(|_|cap())?;out.push(self.emit(end)?);}
 else{self.at=end;self.look=end+4;}
 }if self.buf.len()>CAP{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<AccessUnit>{if self.closed{return Err(state())}self.closed=true;if self.buf.is_empty()||self.buf.ends_with(&[0,0,1]){return Err(bad())}let n=self.buf.len();self.segment(n)?;self.emit(n)}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.kind,self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(kind:Kind,chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}let mut p=crate::parser::ParserCatalog::new()?.open_avs79(match kind{Kind::Cavs=>"cavsvideo",Kind::Avs2=>"avs2"},kind,StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;
 let mut pos=0;let mut out=Vec::new();
 let mut append=|a:AccessUnit|->Result<()>{let q=a.packet;if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some(){return Err(bad())}
 let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(14+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&a.format.width.to_le_bytes());out.extend_from_slice(&a.format.height.to_le_bytes());out.push(a.format.level);out.push(u8::from(q.flags().key));out.extend_from_slice(d);Ok(())};
 for b in input.chunks(chunk){for a in p.feed(b)?{append(a)?;}}
 append(p.finish()?)?;Ok(out)
}
#[test]fn state_and_partial(){for k in [Kind::Cavs,Kind::Avs2]{let mut p=Parser::new(k,StreamId(0),Epoch(0),MemoryBudget::new(64));assert!(p.feed(&[0,0]).unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[1,2,3]).is_err());assert!(p.reset(Epoch(1)).is_err())}}
#[test]fn sequence_picture_boundary_quota_and_epoch(){
 let pre=[0,0,1,0xb0,0x20,0x10,0x80,0x80,0x01,0x82,0x44,0xc0,0,0x08,0,0x20,0,0,0x80];
 let pic=[0,0,1,0xb3,0xff,0xff,0x40,0x55,0x80];
 let pframe=[0,0,1,0xb6,0xff,0xff,0x40,0x55,0x80];
 let mut p=Parser::new(Kind::Cavs,StreamId(7),Epoch(4),MemoryBudget::new(pre.len()+pic.len()));assert!(p.feed(&pre).unwrap().is_empty());assert!(p.feed(&pic).unwrap().is_empty());let first=p.feed(&pframe).unwrap().pop().unwrap();assert_eq!(first.packet.position(),Some(0));assert_eq!(first.packet.epoch(),Epoch(4));assert_eq!(first.format.width,64);assert_eq!(first.format.height,48);assert!(first.packet.flags().key);assert!(p.finish().is_err());drop(first);p.reset(Epoch(5)).unwrap();p.feed(&pre).unwrap();p.feed(&pic).unwrap();let first=p.feed(&pframe).unwrap().pop().unwrap();drop(first);let last=p.finish().unwrap();assert_eq!(last.packet.position(),Some((pre.len()+pic.len())as u64));assert!(!last.packet.flags().key);
}
