//! Merge aligned PGS segment packets to one complete display set. Profile:
//! one un-cropped object with single window, palette, complete ODS and END,
//! or a clear presentation with zero objects and END. No object/RLE decode,
//! SUP demux, fragmented objects, forced/cropped/multiple objects or inferred timing.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
const CAP:usize=512<<10;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"PGS display-set framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"PGS frame merge quota")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale PGS merge")}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]enum Stage{Start,Window,Palette,Object,End}
#[derive(Clone,Copy)]struct Layout{width:u16,height:u16,object:u16,window:u8,x:u16,y:u16,palette:u8,wx:u16,wy:u16,ww:u16,wh:u16}
fn u16be(b:&[u8])->u16{u16::from_be_bytes([b[0],b[1]])}
fn inspect(b:&[u8],stage:Stage,prior:Option<Layout>)->Result<(Stage,Option<Layout>)>{
 if b.len()<3||b.len()!=usize::from(u16be(&b[1..3]))+3{return Err(bad())}let d=&b[3..];
 match (stage,b[0]){
  (Stage::Start,0x16)=>{
    if d.len()<11||!matches!(d[7],0|0x40|0x80)||d[8]!=0{return Err(bad())}
    let width=u16be(d);let height=u16be(&d[2..]);if width==0||height==0||width>4096||height>4096{return Err(bad())}
    match d[10]{
      0 if d.len()==11=>Ok((Stage::End,None)),
      1 if d.len()==19&&d[14]==0=>{let x=u16be(&d[15..]);let y=u16be(&d[17..]);if x>=width||y>=height{return Err(bad())}Ok((Stage::Window,Some(Layout{width,height,object:u16be(&d[11..]),window:d[13],x,y,palette:d[9],wx:0,wy:0,ww:0,wh:0})))},
      _=>Err(bad())
    }
  },
  (Stage::Window,0x17)=>{
    let mut l=prior.ok_or_else(bad)?;if d.len()!=10||d[0]!=1||d[1]!=l.window{return Err(bad())}
    l.wx=u16be(&d[2..]);l.wy=u16be(&d[4..]);l.ww=u16be(&d[6..]);l.wh=u16be(&d[8..]);
    if l.ww==0||l.wh==0||u32::from(l.wx)+u32::from(l.ww)>u32::from(l.width)||u32::from(l.wy)+u32::from(l.wh)>u32::from(l.height)||l.x<l.wx||l.y<l.wy{return Err(bad())}
    Ok((Stage::Palette,Some(l)))
  },
  (Stage::Palette,0x14)=>{
    let l=prior.ok_or_else(bad)?;if d.len()<7||(d.len()-2)%5!=0||d.len()>1282||d[0]!=l.palette{return Err(bad())}
    let mut seen=[false;256];for entry in d[2..].chunks_exact(5){if seen[usize::from(entry[0])]{return Err(bad())}seen[usize::from(entry[0])]=true}
    Ok((Stage::Object,Some(l)))
  },
  (Stage::Object,0x15)=>{
    let l=prior.ok_or_else(bad)?;if d.len()<12||u16be(d)!=l.object||d[3]!=0xc0{return Err(bad())}
    let n=usize::from(d[4])*65536+usize::from(d[5])*256+usize::from(d[6]);if n!=d.len()-7{return Err(bad())}
    let w=u16be(&d[7..]);let h=u16be(&d[9..]);if w==0||h==0||u32::from(l.x)+u32::from(w)>u32::from(l.wx)+u32::from(l.ww)||u32::from(l.y)+u32::from(h)>u32::from(l.wy)+u32::from(l.wh){return Err(bad())}
    Ok((Stage::End,Some(l)))
  },
  (Stage::End,0x80) if d.is_empty()=>Ok((Stage::Start,None)),
  _=>Err(bad())
 }
}
/// Validate the same complete segment-list profile without staging copies.
pub(crate) fn validate_display_set(mut b:&[u8])->Result<()> {
 if b.is_empty()||b.len()>CAP{return Err(bad())}
 let mut stage=Stage::Start;let mut layout=None;
 loop{let h=b.get(..3).ok_or_else(bad)?;let n=usize::from(u16be(&h[1..3]))+3;let seg=b.get(..n).ok_or_else(bad)?;
  (stage,layout)=inspect(seg,stage,layout)?;b=&b[n..];
  if stage==Stage::Start{return if b.is_empty(){Ok(())}else{Err(bad())}}
 }
}
pub struct Merge{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,parts:Vec<Packet>,bytes:usize,stage:Stage,layout:Option<Layout>}
impl Merge{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{budget,stream,epoch,closed:false,parts:vec![],bytes:0,stage:Stage::Start,layout:None}}
 pub fn transform(&mut self,p:&Packet)->Result<Option<Packet>>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  if !p.flags().key||p.flags().corrupt||p.flags().discard||!p.side_data().is_empty()||!p.metadata().is_empty(){return Err(bad())}
  let pts=p.pts().ok_or_else(bad)?;let dts=p.dts().ok_or_else(bad)?;if pts.base()!=dts.base()||p.duration().is_some_and(|x|x.base()!=pts.base()||x.ticks()!=0){return Err(bad())}
  let b=p.payload().as_slice();let (stage,layout)=inspect(b,self.stage,self.layout)?;
  if let Some(first)=self.parts.first(){if first.pts()!=p.pts()||first.dts()!=p.dts()||first.duration()!=p.duration(){return Err(bad())}}
  let size=self.bytes.checked_add(b.len()).filter(|&n|n<=CAP).ok_or_else(cap)?;
  if stage==Stage::Start{
   let first=self.parts.first().ok_or_else(bad)?;let mut v=Vec::new();v.try_reserve_exact(size).map_err(|_|cap())?;
   for q in &self.parts{v.extend_from_slice(q.payload().as_slice())}v.extend_from_slice(b);
   let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&v)?,PacketHeader{pts:first.pts(),dts:first.dts(),duration:first.duration(),position:first.position(),flags:first.flags()},Default::default())?;
   self.parts.clear();self.bytes=0;self.stage=Stage::Start;self.layout=None;Ok(Some(q))
  }else{
   let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,b)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},Default::default())?;
   self.parts.push(q);self.bytes=size;self.stage=stage;self.layout=layout;Ok(None)
  }
 }
 pub fn finish(&mut self)->Result<()>{if self.closed||self.stage!=Stage::Start||!self.parts.is_empty(){return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.budget.clone(),self.stream,e);Ok(())}
}
pub fn fixture(mut input:&[u8])->Result<Vec<u8>>{
 if input.is_empty()||input.len()>16<<20{return Err(cap())}
 let budget=MemoryBudget::new(4<<20);let s=StreamId(0);let e=Epoch(0);let tb=TimeBase::new(1,90000)?;let mut pos=0u64;
 let mut f=crate::bsf::BsfCatalog::new()?.open_pgs_merge("pgs_frame_merge",budget.clone(),s,e)?;let mut out=vec![];
 while !input.is_empty(){let h=input.get(..12).ok_or_else(bad)?;let tick=i64::from_le_bytes(h[..8].try_into().unwrap());let n=u32::from_le_bytes(h[8..].try_into().unwrap())as usize;input=&input[12..];let b=input.get(..n).ok_or_else(bad)?;input=&input[n..];let t=Some(Timestamp::new(tick,tb));
  let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new(0,tb)),position:Some(pos),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;pos+=n as u64;
  if let Some(q)=f.transform(&p)?{if q.pts()!=t||q.dts()!=t||q.duration()!=p.duration(){return Err(bad())}let b=q.payload().as_slice();out.extend_from_slice(&tick.to_le_bytes());out.extend_from_slice(&(b.len()as u32).to_le_bytes());out.extend_from_slice(b)}
 }
 f.finish()?;Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn stage_bounds(){assert!(inspect(&[0x80,0,0],Stage::Start,None).is_err());assert!(inspect(&[0x80,0,0],Stage::End,None).is_ok());let mut f=Merge::new(MemoryBudget::new(16),StreamId(0),Epoch(0));assert!(f.finish().is_ok());assert!(f.finish().is_err());assert!(f.reset(Epoch(1)).is_ok())}}
