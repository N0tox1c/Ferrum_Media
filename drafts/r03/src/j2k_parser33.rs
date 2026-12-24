//! Raw Part-1 JPEG2000 framing, one length-declared tile part per picture.
//! No entropy validation, JP2 boxes, coding-style overrides or inferred timing.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=8<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"malformed JPEG2000 framing")}
fn no()->MediaError{MediaError::new(ErrorKind::Unsupported,"outside raw single-tile JPEG2000 parser profile")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"JPEG2000 parser cap")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or failed JPEG2000 parser")}
fn u16be(b:&[u8])->usize{u16::from_be_bytes([b[0],b[1]])as usize}
fn u32be(b:&[u8])->usize{u32::from_be_bytes([b[0],b[1],b[2],b[3]])as usize}
// Called only when the requested prefix length has been accumulated.
enum Step{Need(usize),Tile(usize,Vec<u8>)}
fn header(b:&[u8])->Result<Step>{
 if b.len()<2{return Ok(Step::Need(2))}
 if b[..2]!=[255,79]{return Err(no())}
 let mut i=2;let mut stage=0;let mut siz=&[][..];
 loop{
  if i>2048{return Err(cap())}if b.len()<i+4{return Ok(Step::Need(i+4))}
  if b[i]!=255{return Err(bad())}let n=u16be(&b[i+2..]);if !(2..=512).contains(&n){return Err(bad())}
  let end=i+2+n;if b.len()<end{return Ok(Step::Need(end))}let p=&b[i+4..end];
  match (b[i+1],stage){
   (0x51,0)=>{
    if n<41||u16be(p)!=0{return Err(no())}
    let comps=u16be(&p[34..]);if !matches!(comps,1|3)||n!=38+3*comps{return Err(no())}
    let w=u32be(&p[2..]);let h=u32be(&p[6..]);
    if !(1..=4096).contains(&w)||!(1..=4096).contains(&h)||p[10..18]!=[0;8]||u32be(&p[18..])<w||u32be(&p[22..])<h||p[26..34]!=[0;8]||p[36..].chunks_exact(3).any(|c|c!=[7,1,1]){return Err(no())}
    siz=p;stage=1
   }
   (0x52,1)=>{if n!=12||p[0]!=0||p[1]>4||u16be(&p[2..])==0||p[4]>1||p[5]>32||p[6]>8||p[7]>8||p[6]+p[7]>8||p[9]>1{return Err(no())}stage=2}
   (0x5c,2)=>{if n<4||p[0]&31>2{return Err(no())}stage=3}
   (0x64,3)=>{if n<4{return Err(bad())}stage=4}
   (0x90,3|4)=>{if n!=10||p[..2]!=[0,0]||p[6]!=0||p[7]>1{return Err(no())}
    if b.len()<end+2{return Ok(Step::Need(end+2))}if b[end..end+2]!=[255,147]{return Err(no())}
    let psot=u32be(&p[2..]);if psot<=14{return Err(no())}let total=i.checked_add(psot).and_then(|v|v.checked_add(2)).ok_or_else(cap)?;
    if total>CAP{return Err(cap())}return Ok(Step::Tile(total,siz.to_vec()))
   }
   _=>return Err(no())
  }i=end
 }
}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:Vec<u8>,need:usize,tile:bool,pos:u64,shape:Option<Vec<u8>>}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:vec![],need:2,tile:false,pos:0,shape:None}}
 fn inner(&mut self,mut b:&[u8])->Result<Vec<Packet>>{
  if b.len()>65536{return Err(cap())}let mut out=vec![];
  while !b.is_empty(){let take=(self.need-self.buf.len()).min(b.len());self.buf.try_reserve(take).map_err(|_|cap())?;self.buf.extend_from_slice(&b[..take]);b=&b[take..];
   if self.buf.len()<self.need{break}if self.tile{
    if !self.buf.ends_with(&[255,217]){return Err(bad())}
    out.push(Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf)?,PacketHeader{position:Some(self.pos),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
    self.pos=self.pos.checked_add(self.buf.len()as u64).ok_or_else(cap)?;self.buf.clear();self.need=2;self.tile=false
   }else{match header(&self.buf)?{Step::Need(n)=>self.need=n,Step::Tile(n,s)=>{if self.shape.as_ref().is_some_and(|x|x!=&s){return Err(no())}self.shape=Some(s);self.need=n;self.tile=true}}}
  }Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.pos==0||!self.buf.is_empty(){return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture_parser(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_jpeg2000("jpeg2000",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;let mut pos=0;let mut out=vec![];
 for b in input.chunks(chunk){for q in p.feed(b)?{if q.position()!=Some(pos)||q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||!q.flags().key{return Err(bad())}let d=q.payload().as_slice();pos+=d.len()as u64;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(d)}}
 p.finish()?;Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn terminal_reset(){let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(8192));assert!(p.feed(b"jp").is_err());assert!(p.feed(&[]).is_err());assert!(p.reset(Epoch(0)).is_err());p.reset(Epoch(1)).unwrap();assert!(p.feed(&[255,79]).unwrap().is_empty());assert!(p.finish().is_err());}}
