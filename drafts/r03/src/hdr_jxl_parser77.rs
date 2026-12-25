//! Two professional image-envelope parsers. Radiance HDR RGBE:
//! canonical -Y/+X geometry, old flat rows at widths <8 and new
//! component-plane RLE scanlines at widths 8..4096. JPEG XL: finite
//! signature + ftyp + one jxlc container, checks raw codestream signature.
//! No RGB conversion, JXL entropy decode, fragmented boxes, metadata
//! boxes, old RGBE repeat markers or arbitrary HDR orientation.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=32<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported HDR/JXL framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"HDR/JXL parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale HDR/JXL parser")}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub enum Kind{Hdr,Jxl}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub struct Header{pub width:u32,pub height:u32,pub form:u8}
#[derive(Clone,Copy)]enum Phase{HdrMagic,HdrLines,HdrResolution,HdrRow,HdrRle,HdrFlat,JxlHeader,JxlBody}
#[derive(Debug)]pub struct AccessUnit{pub packet:Packet,pub header:Header}
pub struct Parser{
 budget:MemoryBudget,stream:StreamId,epoch:Epoch,kind:Kind,closed:bool,buf:Vec<u8>,phase:Phase,
 at:usize,line:usize,offset:u64,header:Option<Header>,format:bool,row:u32,component:u8,filled:u32,extent:usize,
}
impl Parser{
 pub fn new(kind:Kind,stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{
 Self{budget,stream,epoch,kind,closed:false,buf:Vec::new(),phase:if kind==Kind::Hdr{Phase::HdrMagic}else{Phase::JxlHeader},at:0,line:0,offset:0,header:None,format:false,row:0,component:0,filled:0,extent:0}}
 fn emit(&mut self,n:usize)->Result<AccessUnit>{
 if n>CAP{return Err(cap())}let h=self.header.ok_or_else(state)?;
 let next=self.offset.checked_add(n as u64).ok_or_else(cap)?;
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..n])?,PacketHeader{position:Some(self.offset),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 self.buf.drain(..n);self.offset=next;self.phase=if self.kind==Kind::Hdr{Phase::HdrMagic}else{Phase::JxlHeader};self.at=0;self.line=0;self.header=None;self.format=false;self.row=0;self.component=0;self.filled=0;self.extent=0;
 Ok(AccessUnit{packet:q,header:h})
 }
 fn complete_line(&mut self)->Result<Option<(usize,usize)>>{
 while self.at<self.buf.len(){if self.at>=4096{return Err(cap())}let b=self.buf[self.at];self.at+=1;
 if b==b'\n'{let start=self.line;self.line=self.at;let mut end=self.at-1;if end>start&&self.buf[end-1]==b'\r'{end-=1}return Ok(Some((start,end)))}
 if b!=b'\r'&&b!=b'\t'&&!(32..=126).contains(&b){return Err(bad())}
 }Ok(None)
 }
 fn parse_hdr_resolution(v:&[u8])->Result<Header>{
 let mut t=v.split(|&v|v==b' ').filter(|x|!x.is_empty());if t.next()!=Some(b"-Y" as &[u8]){return Err(bad())}
 let dim=|d:Option<&[u8]>|{let v=d.ok_or_else(bad)?;if v.is_empty()||v.len()>4||v.iter().any(|b|!b.is_ascii_digit()){return Err(bad())}let n=v.iter().fold(0u32,|a,&b|a*10+u32::from(b-b'0'));if !(1..=4096).contains(&n){return Err(bad())}Ok(n)};
 let h=dim(t.next())?;if t.next()!=Some(b"+X" as &[u8]){return Err(bad())}let w=dim(t.next())?;if t.next().is_some(){return Err(bad())}
 Ok(Header{width:w,height:h,form:if w<8{0}else{1}})
 }
 fn inner(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{
 if b.len()>65536||self.buf.len()+b.len()>CAP+65536{return Err(cap())}
 self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);let mut out=Vec::new();
 loop{
 if self.at>CAP{return Err(cap())}
 match self.phase{
 Phase::HdrMagic=>{let Some((s,e))=self.complete_line()?else{break};if &self.buf[s..e]!=b"#?RADIANCE"{return Err(bad())}self.phase=Phase::HdrLines;}
 Phase::HdrLines=>{let Some((s,e))=self.complete_line()?else{break};let l=&self.buf[s..e];
 if l.is_empty(){if !self.format{return Err(bad())}self.phase=Phase::HdrResolution;}
 else if l.starts_with(b"FORMAT="){if self.format||l!=b"FORMAT=32-bit_rle_rgbe"{return Err(bad())}self.format=true}
 else if !l.starts_with(b"#")&&!l.contains(&b'='){return Err(bad())}
 }
 Phase::HdrResolution=>{let Some((s,e))=self.complete_line()?else{break};let h=Self::parse_hdr_resolution(&self.buf[s..e])?;self.header=Some(h);self.phase=if h.form==0{Phase::HdrFlat}else{Phase::HdrRow};}
 Phase::HdrFlat=>{let h=self.header.ok_or_else(state)?;let n=self.at+(h.width*h.height*4)as usize;let Some(v)=self.buf.get(self.at..n)else{break};
 if v.chunks_exact(4).any(|p|p[..3]==[1,1,1]){return Err(bad())}
 out.try_reserve(1).map_err(|_|cap())?;out.push(self.emit(n)?);}
 Phase::HdrRow=>{let h=self.header.ok_or_else(state)?;let Some(v)=self.buf.get(self.at..self.at+4)else{break};
 if v[..2]!=[2,2]||u32::from(u16::from_be_bytes([v[2],v[3]]))!=h.width{return Err(bad())}self.at+=4;self.phase=Phase::HdrRle;}
 Phase::HdrRle=>{let h=self.header.ok_or_else(state)?;let Some(&op)=self.buf.get(self.at)else{break};
 let (size,n)=if op>128{(2,u32::from(op-128))}else{(1+usize::from(op),u32::from(op))};
 if n==0||self.filled+n>h.width{return Err(bad())}if self.buf.len()<self.at+size{break}self.at+=size;self.filled+=n;
 if self.filled==h.width{self.filled=0;self.component+=1;if self.component==4{self.component=0;self.row+=1;
 if self.row==h.height{out.try_reserve(1).map_err(|_|cap())?;out.push(self.emit(self.at)?)}else{self.phase=Phase::HdrRow}
 }}}
 Phase::JxlHeader=>{
 let Some(h)=self.buf.get(..40)else{break};
 if h[..12]!=*b"\0\0\0\x0cJXL \r\n\x87\n"||h[12..32]!=*b"\0\0\0\x14ftypjxl \0\0\0\0jxl "||h[36..40]!=*b"jxlc"{return Err(bad())}
 let n=u32::from_be_bytes(h[32..36].try_into().unwrap())as usize;
 if n<11||n>CAP-32{return Err(bad())}self.extent=32+n;self.at=40;self.header=Some(Header{width:0,height:0,form:2});self.phase=Phase::JxlBody;
 }
 Phase::JxlBody=>{let Some(v)=self.buf.get(self.at..self.extent)else{break};if !v.starts_with(&[0xff,0x0a]){return Err(bad())}out.try_reserve(1).map_err(|_|cap())?;out.push(self.emit(self.extent)?);}
 }
 }if self.buf.len()>CAP{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.offset==0||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.kind,self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(kind:Kind,chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>32<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_hdr_jxl77(match kind{Kind::Hdr=>"hdr",Kind::Jxl=>"jpegxl"},kind,StreamId(0),Epoch(0),MemoryBudget::new(CAP))?;
 let mut pos=0;let mut out=Vec::new();
 for b in input.chunks(chunk){for a in p.feed(b)?{let q=a.packet;if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}
 let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(13+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&a.header.width.to_le_bytes());out.extend_from_slice(&a.header.height.to_le_bytes());out.push(a.header.form);out.extend_from_slice(d);
 }}p.finish()?;Ok(out)
}
#[test]fn state_and_partial(){for k in [Kind::Hdr,Kind::Jxl]{let mut p=Parser::new(k,StreamId(0),Epoch(0),MemoryBudget::new(128));assert!(p.feed(b"#").unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[0;40]).is_err());assert!(p.reset(Epoch(1)).is_err())}}
