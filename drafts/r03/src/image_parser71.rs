//! Concatenated image framing: QOI opcode counts and 8-byte end marker,
//! and binary Netpbm P4/P5/P6 with bounded token/comment headers, exact
//! raster length, and sample range validation. No pixel reconstruction,
//! PAM/ASCII Netpbm or inferred padding/trailing data.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=32<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported QOI/PNM framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"image parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale image parser")}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub enum Kind{Qoi,Pnm}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub struct Header{pub width:u32,pub height:u32,pub form:u8,pub channels:u8,pub maxval:u32}
fn le(v:&[u8])->u32{u32::from_be_bytes(v.try_into().unwrap())}
fn geometry(w:u32,h:u32)->Result<usize>{if !(1..=4096).contains(&w)||!(1..=4096).contains(&h){return Err(bad())}Ok(w as usize*h as usize)}
fn ws(v:u8)->bool{matches!(v,b' '|9..=13)}
#[derive(Clone,Copy)]enum Phase{Magic,PnmHeader,PnmRaster,QoiHeader,QoiBody,QoiEnd}
#[derive(Debug)]pub struct AccessUnit{pub packet:Packet,pub header:Header}
pub struct Parser{
 budget:MemoryBudget,stream:StreamId,epoch:Epoch,kind:Kind,closed:bool,buf:Vec<u8>,phase:Phase,
 at:usize,offset:u64,header:Option<Header>,left:usize,prev_index:Option<u8>,
 fields:[u32;3],field:usize,digits:u8,value:u32,comment:bool,separated:bool,form:u8,
}
impl Parser{
 pub fn new(kind:Kind,stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{
 Self{budget,stream,epoch,kind,closed:false,buf:Vec::new(),phase:Phase::Magic,at:0,offset:0,header:None,left:0,prev_index:None,fields:[0;3],field:0,digits:0,value:0,comment:false,separated:false,form:0}}
 fn emit(&mut self,n:usize)->Result<AccessUnit>{
 if n>CAP{return Err(cap())}let h=self.header.ok_or_else(state)?;
 let next=self.offset.checked_add(n as u64).ok_or_else(cap)?;
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..n])?,PacketHeader{position:Some(self.offset),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 self.buf.drain(..n);self.offset=next;self.phase=Phase::Magic;self.at=0;self.header=None;self.left=0;self.prev_index=None;self.fields=[0;3];self.field=0;self.digits=0;self.value=0;self.comment=false;self.separated=false;self.form=0;
 Ok(AccessUnit{packet:q,header:h})
 }
 fn pnm_header_byte(&mut self,b:u8)->Result<bool>{
 if self.comment{if b==b'\n'||b==b'\r'{self.comment=false}return Ok(false)}
 if b.is_ascii_digit(){
 if !self.separated&&self.digits==0{return Err(bad())}
 if self.digits==10{return Err(cap())}self.digits+=1;
 self.value=self.value.checked_mul(10).and_then(|v|v.checked_add(u32::from(b-b'0'))).ok_or_else(bad)?;
 return Ok(false)}
 if !ws(b)&&b!=b'#'{return Err(bad())}
 if self.digits>0{self.fields[self.field]=self.value;self.field+=1;self.digits=0;self.value=0;
 if self.field==if self.form==4{2}else{3}{
 if !ws(b){return Err(bad())}let w=self.fields[0];let h=self.fields[1];let pixels=geometry(w,h)?;
 let max=if self.form==4{1}else{self.fields[2]};if max==0||max>65535{return Err(bad())}
 let channels=if self.form==6{3}else{1};let n=if self.form==4{(w as usize).div_ceil(8)*h as usize}else{pixels*usize::from(channels)*if max>255{2}else{1}};
 self.header=Some(Header{width:w,height:h,form:self.form,channels,maxval:max});self.left=n;
 return Ok(true)
 }}
 if b==b'#'{self.comment=true}self.separated=true;Ok(false)
 }
 fn inner(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{
 if b.len()>65536{return Err(cap())}if self.buf.len()+b.len()>CAP+65536{return Err(cap())}
 self.buf.try_reserve(b.len()).map_err(|_|cap())?;self.buf.extend_from_slice(b);let mut out=Vec::new();
 loop{
 if self.at>CAP{return Err(cap())}
 match self.phase{
 Phase::Magic=>{match self.kind{Kind::Qoi=>{self.phase=Phase::QoiHeader;},Kind::Pnm=>{let Some(h)=self.buf.get(..2)else{break};if h[0]!=b'P'||!matches!(h[1],b'4'..=b'6'){return Err(bad())}
 self.form=h[1]-b'0';self.at=2;self.phase=Phase::PnmHeader;}}}
 Phase::PnmHeader=>{if self.at>=4096{return Err(cap())}let Some(&b)=self.buf.get(self.at)else{break};self.at+=1;
 if self.pnm_header_byte(b)?{if self.at+self.left>CAP{return Err(cap())}self.phase=Phase::PnmRaster;}}
 Phase::PnmRaster=>{let n=self.at+self.left;let Some(raster)=self.buf.get(self.at..n)else{break};
 let h=self.header.ok_or_else(state)?;if h.form!=4{
 if h.maxval<255&&raster.iter().any(|&v|u32::from(v)>h.maxval){return Err(bad())}
 if h.maxval>255&&h.maxval<65535&&raster.chunks_exact(2).any(|s|u32::from(u16::from_be_bytes([s[0],s[1]]))>h.maxval){return Err(bad())}}
 out.try_reserve(1).map_err(|_|cap())?;out.push(self.emit(n)?);}
 Phase::QoiHeader=>{let Some(h)=self.buf.get(..14)else{break};if &h[..4]!=b"qoif"||!matches!(h[12],3|4)||h[13]>1{return Err(bad())}
 let w=le(&h[4..8]);let height=le(&h[8..12]);self.left=geometry(w,height)?;
 self.header=Some(Header{width:w,height,form:h[13],channels:h[12],maxval:255});self.at=14;self.phase=Phase::QoiBody;}
 Phase::QoiBody=>{let Some(&op)=self.buf.get(self.at)else{break};let (n,count)=match op{0xfe=>(4,1),0xff=>(5,1),0x80..=0xbf=>(2,1),0xc0..=0xfd=>(1,usize::from(op&63)+1),_=>(1,1)};
 if count>self.left||self.prev_index==Some(op){return Err(bad())}
 if self.buf.len()<self.at+n{break}
 self.prev_index=(op<64).then_some(op);self.at+=n;self.left-=count;if self.left==0{self.phase=Phase::QoiEnd;}}
 Phase::QoiEnd=>{let Some(e)=self.buf.get(self.at..self.at+8)else{break};
 if e!=[0,0,0,0,0,0,0,1]{return Err(bad())}out.try_reserve(1).map_err(|_|cap())?;out.push(self.emit(self.at+8)?);}
 }
 }if self.buf.len()>CAP{return Err(cap())}Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.offset==0||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.kind,self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(kind:Kind,chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>32<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_image71(match kind{Kind::Qoi=>"qoi",Kind::Pnm=>"pnm"},kind,StreamId(0),Epoch(0),MemoryBudget::new(CAP))?;
 let mut pos=0;let mut out=Vec::new();
 for b in input.chunks(chunk){for a in p.feed(b)?{let q=a.packet;if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}
 let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(18+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&a.header.width.to_le_bytes());out.extend_from_slice(&a.header.height.to_le_bytes());out.push(a.header.form);out.push(a.header.channels);out.extend_from_slice(&a.header.maxval.to_le_bytes());out.extend_from_slice(d);
 }}p.finish()?;Ok(out)
}
#[test]fn state_and_partial(){for k in [Kind::Qoi,Kind::Pnm]{let mut p=Parser::new(k,StreamId(0),Epoch(0),MemoryBudget::new(128));assert!(p.feed(b"P").unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[0;14]).is_err());assert!(p.reset(Epoch(1)).is_err())}}
#[test]fn clock_budget_offsets_and_reset(){
 let data=b"P5\n2 1\n3\n\x01\x02";let mut p=Parser::new(Kind::Pnm,StreamId(7),Epoch(4),MemoryBudget::new(data.len()));
 let q=p.feed(data).unwrap().pop().unwrap();assert_eq!(q.packet.position(),Some(0));assert_eq!(q.packet.epoch(),Epoch(4));assert_eq!(q.header.maxval,3);assert!(p.feed(data).is_err());drop(q);p.reset(Epoch(5)).unwrap();let q=p.feed(data).unwrap().pop().unwrap();drop(q);let q=p.feed(data).unwrap().pop().unwrap();assert_eq!(q.packet.position(),Some(data.len()as u64));assert!(p.finish().is_ok());
}
#[test]fn qoi_run_and_resume(){
 let mut data=b"qoif\0\0\0\x02\0\0\0\x01\x03\0\xc1".to_vec();data.extend([0,0,0,0,0,0,0,1]);let mut p=Parser::new(Kind::Qoi,StreamId(0),Epoch(0),MemoryBudget::new(64));
 assert!(p.feed(&data[..15]).unwrap().is_empty());let q=p.feed(&data[15..]).unwrap().pop().unwrap();assert_eq!(q.packet.payload().as_slice(),&data);assert_eq!(q.header.width,2);assert!(p.finish().is_ok());
}
