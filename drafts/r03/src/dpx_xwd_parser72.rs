//! DPX V1.0 single image element (8/10/12/16-bit), canonical FFmpeg
//! 1664-byte header, both endians, no compression or user data.
//! XWD v7 ZPixmap, big-endian metadata, monochrome/gray/indexed/truecolor,
//! bounded title, palette and exact row pitch. Framing only, not decoding.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=32<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported DPX/XWD framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"DPX/XWD parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale DPX/XWD parser")}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub enum Kind{Dpx,Xwd}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub struct Header{pub width:u32,pub height:u32,pub depth:u8,pub form:u8,pub byte_order:u8}
#[derive(Clone,Copy)]struct Layout{header:Header,n:usize,off:usize,palette:usize}
fn geom(w:u32,h:u32)->Result<()>{if !(1..=4096).contains(&w)||!(1..=4096).contains(&h){return Err(bad())}Ok(())}
fn dpx(b:&[u8])->Result<Layout>{
 if b.len()<1664{return Err(bad())}
 let little=match &b[..4]{b"XPDS"=>true,b"SDPX"=>false,_=>return Err(bad())};
 let read=|i|{let v=b[i..i+4].try_into().unwrap();if little{u32::from_le_bytes(v)}else{u32::from_be_bytes(v)}};
 let word=|i|{let v=b[i..i+2].try_into().unwrap();if little{u16::from_le_bytes(v)}else{u16::from_be_bytes(v)}};
 if &b[8..12]!=b"V1.0"||read(4)!=1664||read(24)!=1664||read(28)!=0||read(32)!=0||word(768)!=0||word(770)!=1||read(780)!=0||word(806)!=0||read(808)!=1664||read(816)!=0{return Err(bad())}
 let w=read(772);let h=read(776);geom(w,h)?;
 let desc=b[800];let bits=b[803];let packing=word(804);
 let line=match (desc,bits,packing){(6,8,0)=>w as usize,(50,8,0)=>w as usize*3,(51|52,8,0)=>w as usize*4,
 (6,16,0)=>w as usize*2,(50,16,0)|(50,12,1)=>w as usize*6,(51,16,0)=>w as usize*8,(50,10,1)=>w as usize*4,_=>return Err(bad())};
 let stride=line.next_multiple_of(4);let padding=read(812);if padding!=0&&padding!=u32::MAX&&padding as usize!=stride-line{return Err(bad())}
 let n=1664+stride*h as usize;if n>CAP||read(16)as usize!=n{return Err(bad())}
 Ok(Layout{header:Header{width:w,height:h,depth:bits,form:desc,byte_order:u8::from(!little)},n,off:1664,palette:0})
}
fn xwd(b:&[u8])->Result<Layout>{
 let h=b.get(..100).ok_or_else(bad)?;let mut f=[0u32;25];for (v,b) in f.iter_mut().zip(h.chunks_exact(4)){*v=u32::from_be_bytes(b.try_into().unwrap())}
 let title=f[0]as usize;let w=f[4];let height=f[5];geom(w,height)?;
 if !(101..=4096).contains(&title)||f[1]!=7||f[2]!=2||f[6]!=0||f[7]>1||f[8]!=32||f[9]>1||f[17]!=8||f[20]!=w||f[21]!=height||f[22..25]!=[0;3]{return Err(bad())}
 let depth=f[3];let bpp=f[11];let class=f[13];let masks=[f[14],f[15],f[16]];let rgb=[0xff0000,0xff00,0xff];let bgr=[0xff,0xff00,0xff0000];
 let (stride,palette)=match (class,depth,bpp){
 (0,1,1) if f[7]==1&&f[9]==1&&f[10]==8&&masks==[0;3]&&f[18]==0&&f[19]==0=>((w as usize).div_ceil(8),0),
 (0,8,8) if f[7]==0&&f[9]==0&&f[10]==8&&masks==[0;3]&&f[18]==0&&f[19]==0=>(w as usize,0),
 (3,4|8,8) if f[7]==0&&f[9]==0&&f[10]==8&&masks==[0;3]&&f[18]==256&&f[19]==256=>(w as usize,256),
 (4,15,16) if f[9]==0&&f[10]==16&&f[18]==0&&f[19]==0&&(masks==[0x7c00,0x3e0,0x1f]||masks==[0x1f,0x3e0,0x7c00])=>(w as usize*2,0),
 (4,16,16) if f[9]==0&&f[10]==16&&f[18]==0&&f[19]==0&&(masks==[0xf800,0x7e0,0x1f]||masks==[0x1f,0x7e0,0xf800])=>(w as usize*2,0),
 (4,24,24) if f[9]==0&&f[10]==32&&f[18]==0&&f[19]==0&&masks==rgb=>((w as usize*3).next_multiple_of(4),0),
 (4,24,32) if f[9]==0&&f[10]==32&&f[18]==0&&f[19]==0&&(masks==rgb||masks==bgr)=>(w as usize*4,0),
 _=>return Err(bad())};
 if f[12]as usize!=stride{return Err(bad())}let off=title+palette*12;let n=off+stride*height as usize;if n>CAP{return Err(cap())}
 Ok(Layout{header:Header{width:w,height,depth:bpp as u8,form:class as u8,byte_order:f[7]as u8},n,off,palette})
}
fn xwd_body(b:&[u8],l:Layout)->Result<()>{
 let title=l.off-l.palette*12;let name=&b[100..title];if name.last()!=Some(&0)||name[..name.len()-1].contains(&0){return Err(bad())}
 for (i,p) in b[title..l.off].chunks_exact(12).enumerate(){if p[..4]!=(i as u32).to_be_bytes()||p[10]!=7||p[11]!=0{return Err(bad())}}
 // FFmpeg represents the 4-bit palette in a byte; only the 0..15
 // palette entries are meaningful for that declared depth.
 if l.palette!=0&&b[15]==4&&b[l.off..].iter().any(|&v|v>15){return Err(bad())}Ok(())
}
#[derive(Debug)]pub struct AccessUnit{pub packet:Packet,pub header:Header}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,kind:Kind,closed:bool,buf:Vec<u8>,pending:Option<Layout>,offset:u64}
impl Parser{
 pub fn new(kind:Kind,stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,kind,closed:false,buf:Vec::new(),pending:None,offset:0}}
 fn inner(&mut self,mut b:&[u8])->Result<Vec<AccessUnit>>{
 if b.len()>65536{return Err(cap())}let mut out=Vec::new();
 while !b.is_empty(){let target=self.pending.map_or(if self.kind==Kind::Dpx{1664}else{100},|p|p.n);let take=b.len().min(target-self.buf.len());
 self.buf.try_reserve_exact(take).map_err(|_|cap())?;self.buf.extend_from_slice(&b[..take]);b=&b[take..];
 if self.pending.is_none()&&self.buf.len()==target{let l=if self.kind==Kind::Dpx{dpx(&self.buf)?}else{xwd(&self.buf)?};if l.n>self.budget.limit(){return Err(cap())}self.buf.try_reserve_exact(l.n-self.buf.len()).map_err(|_|cap())?;self.pending=Some(l);}
 if let Some(l)=self.pending{if self.buf.len()==l.n{
 if self.kind==Kind::Xwd{xwd_body(&self.buf,l)?}
 let next=self.offset.checked_add(l.n as u64).ok_or_else(cap)?;
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf)?,PacketHeader{position:Some(self.offset),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 out.try_reserve(1).map_err(|_|cap())?;out.push(AccessUnit{packet:q,header:l.header});self.offset=next;self.buf.clear();self.pending=None;
 }}
 }Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.offset==0||self.pending.is_some()||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.kind,self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(kind:Kind,chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>32<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_raster72(match kind{Kind::Dpx=>"dpx",Kind::Xwd=>"xwd"},kind,StreamId(0),Epoch(0),MemoryBudget::new(CAP))?;
 let mut pos=0;let mut out=Vec::new();
 for b in input.chunks(chunk){for a in p.feed(b)?{let q=a.packet;if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}
 let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(15+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&a.header.width.to_le_bytes());out.extend_from_slice(&a.header.height.to_le_bytes());out.extend([a.header.depth,a.header.form,a.header.byte_order]);out.extend_from_slice(d);
 }}p.finish()?;Ok(out)
}
#[test]fn state_and_truncation(){for k in [Kind::Xwd,Kind::Dpx]{let mut p=Parser::new(k,StreamId(0),Epoch(0),MemoryBudget::new(2048));assert!(p.feed(b"XP").unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[0;1664]).is_err());assert!(p.reset(Epoch(1)).is_err())}}
#[test]fn xwd_offset_epoch_budget(){
 let mut b=Vec::new();for f in [101u32,7,2,8,1,1,0,0,32,0,8,8,1,0,0,0,0,8,0,0,1,1,0,0,0]{b.extend(f.to_be_bytes())}b.extend([0,17]);
 let mut p=Parser::new(Kind::Xwd,StreamId(7),Epoch(4),MemoryBudget::new(b.len()));
 let q=p.feed(&b).unwrap().pop().unwrap();assert_eq!(q.packet.position(),Some(0));assert_eq!(q.packet.epoch(),Epoch(4));assert_eq!(q.header.depth,8);assert_eq!(q.packet.payload().as_slice(),&b);
 assert!(p.feed(&b).is_err());drop(q);p.reset(Epoch(5)).unwrap();let q=p.feed(&b).unwrap().pop().unwrap();drop(q);let q=p.feed(&b).unwrap().pop().unwrap();assert_eq!(q.packet.position(),Some(b.len()as u64));assert!(p.finish().is_ok());
}
#[test]fn dpx_frame_size_endian(){
 let mut b=vec![0;1668];b[..4].copy_from_slice(b"SDPX");b[8..12].copy_from_slice(b"V1.0");for(i,n) in [(4,1664u32),(16,1668),(24,1664),(772,1),(776,1),(808,1664)]{b[i..i+4].copy_from_slice(&n.to_be_bytes())}b[770..772].copy_from_slice(&1u16.to_be_bytes());b[800]=50;b[803]=10;b[804..806].copy_from_slice(&1u16.to_be_bytes());
 let mut p=Parser::new(Kind::Dpx,StreamId(0),Epoch(0),MemoryBudget::new(1668));assert!(p.feed(&b[..1664]).unwrap().is_empty());let q=p.feed(&b[1664..]).unwrap().pop().unwrap();assert_eq!(q.header.byte_order,1);assert_eq!(q.header.depth,10);assert!(p.finish().is_ok());
}
