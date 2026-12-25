//! BMP elementary file framing. One Windows 40-byte BITMAPINFOHEADER
//! per picture, BI_RGB (1/4/8/16/24/32-bit) or canonical 16-bit
//! BI_BITFIELDS 444/565. Supports top-down and bottom-up rows, indexed
//! palettes, and concatenation with per-picture dimensions. No OS/2,
//! RLE, V4/V5 profiles, embedded JPEG/PNG or arbitrary bitfield masks.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=32<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported BMP file framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"BMP parser extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale BMP parser")}
fn le32(b:&[u8])->u32{u32::from_le_bytes(b.try_into().unwrap())}
fn le16(b:&[u8])->u16{u16::from_le_bytes(b.try_into().unwrap())}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Header{pub width:u32,pub height:u32,pub depth:u16,pub top_down:bool,pub compression:u32}
fn inspect(b:&[u8])->Result<(Header,usize,usize,usize)>{
 let h=b.get(..54).ok_or_else(bad)?;
 if &h[..2]!=b"BM"||h[6..10]!=[0;4]||le32(&h[14..18])!=40||le16(&h[26..28])!=1{return Err(bad())}
 let n=le32(&h[2..6])as usize;
 let offset=le32(&h[10..14])as usize;
 let width=le32(&h[18..22]);let signed_h=le32(&h[22..26])as i32;let height=signed_h.unsigned_abs();
 if !(1..=4096).contains(&width)||!(1..=4096).contains(&height){return Err(bad())}
 let depth=le16(&h[28..30]);let compression=le32(&h[30..34]);let used=le32(&h[46..50]);let important=le32(&h[50..54]);
 let count=match (compression,depth){(0,1|4|8)=>{let max=1u32<<depth;let count=if used==0{max}else{used};if count>max||important>count{return Err(bad())}count as usize},(0,16|24|32)|(3,16)=>{if used!=0||important!=0{return Err(bad())}0},_=>return Err(bad())};
 let pixel_offset=54+4*count+if compression==3{12}else{0};
 if offset!=pixel_offset{return Err(bad())}
 let stride=(width as usize*usize::from(depth)).div_ceil(32)*4;
 let pixels=stride*(height as usize);let image_size=le32(&h[34..38])as usize;
 if offset+pixels!=n||n>CAP||(image_size!=pixels&&image_size!=0){return Err(bad())}
 Ok((Header{width,height,depth,top_down:signed_h<0,compression},n,offset,count))
}
fn body(b:&[u8],h:Header,off:usize,count:usize)->Result<()>{
 if h.compression==3{
 let q=[le32(&b[54..58]),le32(&b[58..62]),le32(&b[62..66])];
 if q!=[0xf800,0x07e0,0x001f]&&q!=[0x0f00,0x00f0,0x000f]{return Err(bad())}
 }
 // Reject any palette index outside the declared palette, ignoring only
 // unused packing bits and row-fill bytes.
 if count>0&&count<(1usize<<h.depth){let stride=(h.width as usize*usize::from(h.depth)).div_ceil(32)*4;
 for row in b[off..].chunks_exact(stride){
 for x in 0..h.width as usize{
 let idx=match h.depth{1=>(row[x/8]>>(7-x%8))&1,4=>(row[x/2]>>((1-x%2)*4))&15,_=>row[x]};
 if idx as usize>=count{return Err(bad())}
 }}}
 Ok(())
}
#[derive(Debug)]pub struct AccessUnit{pub packet:Packet,pub header:Header}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,pending:Option<(Header,usize,usize,usize)>,offset:u64}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:Vec::new(),pending:None,offset:0}}
 fn inner(&mut self,mut b:&[u8])->Result<Vec<AccessUnit>>{
 if b.len()>65536{return Err(cap())}let mut out=Vec::new();
 while !b.is_empty(){
 let target=self.pending.map_or(54,|p|p.1);let take=b.len().min(target-self.buf.len());
 self.buf.try_reserve_exact(take).map_err(|_|cap())?;self.buf.extend_from_slice(&b[..take]);b=&b[take..];
 if self.pending.is_none()&&self.buf.len()==54{let p=inspect(&self.buf)?;if p.1>self.budget.limit(){return Err(cap())}self.buf.try_reserve_exact(p.1-self.buf.len()).map_err(|_|cap())?;self.pending=Some(p);}
 if let Some((h,n,off,count))=self.pending{
 if self.buf.len()==n{body(&self.buf,h,off,count)?;let next=self.offset.checked_add(n as u64).ok_or_else(cap)?;
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf)?,PacketHeader{position:Some(self.offset),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 out.try_reserve(1).map_err(|_|cap())?;out.push(AccessUnit{packet:q,header:h});
 self.offset=next;self.buf.clear();self.pending=None;}
 }
 }Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<AccessUnit>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.offset==0||self.pending.is_some()||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>32<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_bmp("bmp",StreamId(0),Epoch(0),MemoryBudget::new(CAP))?;
 let mut pos=0;let mut out=Vec::new();
 for b in input.chunks(chunk){for a in p.feed(b)?{let q=a.packet;if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}
 let d=q.payload().as_slice();pos+=d.len()as u64;out.try_reserve(19+d.len()).map_err(|_|cap())?;
 out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&a.header.width.to_le_bytes());out.extend_from_slice(&a.header.height.to_le_bytes());out.extend_from_slice(&a.header.depth.to_le_bytes());out.extend_from_slice(&a.header.compression.to_le_bytes());out.push(u8::from(a.header.top_down));out.extend_from_slice(d);
 }}p.finish()?;Ok(out)
}
#[test]fn state_and_truncation(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(128));assert!(p.feed(b"BM").unwrap().is_empty());assert!(p.finish().is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[0;54]).is_err());assert!(p.reset(Epoch(1)).is_err())}
#[test]fn bounds_epoch_and_offsets(){
 let mut b=[0u8;62];b[..2].copy_from_slice(b"BM");b[2..6].copy_from_slice(&62u32.to_le_bytes());b[10..14].copy_from_slice(&54u32.to_le_bytes());b[14..18].copy_from_slice(&40u32.to_le_bytes());b[18..22].copy_from_slice(&2u32.to_le_bytes());b[22..26].copy_from_slice(&1u32.to_le_bytes());b[26..28].copy_from_slice(&1u16.to_le_bytes());b[28..30].copy_from_slice(&24u16.to_le_bytes());
 let mut p=Parser::new(StreamId(7),Epoch(5),MemoryBudget::new(62));assert!(p.feed(&b[..54]).unwrap().is_empty());let first=p.feed(&b[54..]).unwrap().pop().unwrap();assert_eq!(first.packet.position(),Some(0));assert_eq!(first.packet.epoch(),Epoch(5));assert_eq!(first.packet.stream(),StreamId(7));assert_eq!(first.header.width,2);assert_eq!(first.packet.payload().as_slice(),&b);
 assert!(p.feed(&b).is_err());assert!(p.feed(&[]).is_err());p.reset(Epoch(6)).unwrap();drop(first);let q=p.feed(&b).unwrap().pop().unwrap();assert_eq!(q.packet.position(),Some(0));drop(q);let q=p.feed(&b).unwrap().pop().unwrap();assert_eq!(q.packet.position(),Some(62));p.finish().unwrap();
 let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(61));assert!(p.feed(&b[..54]).is_err());
}
