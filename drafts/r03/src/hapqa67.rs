//! HAP Q Alpha dual-texture frames. Extract the complete original RGB-YCoCg
//! BC3 or alpha BC4 section, including its 24-bit size header. Supports
//! uncompressed or single Snappy block sections; no chunk table or GPU decode.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketAnnotations,PacketHeader};
const MAX:usize=32<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported Hap Q Alpha texture frame")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale Hap filter")}
fn section(b:&[u8])->Result<(u8,&[u8],usize)>{
 let h=b.get(..4).ok_or_else(bad)?;let n=u32::from_le_bytes([h[0],h[1],h[2],0])as usize;
 let start=4usize;
 let end=start.checked_add(n).ok_or_else(bad)?;
 if n==0||end>MAX{return Err(bad())}Ok((h[3],b.get(start..end).ok_or_else(bad)?,end))
}
// Verify the entire Snappy raw block without allocating its decoded texture.
fn snappy(b:&[u8],expected:usize)->Result<()>{
 let mut pos=0;let mut shift=0;let mut len=0u64;
 loop{let v=*b.get(pos).ok_or_else(bad)?;pos+=1;len|=u64::from(v&127)<<shift;
 if v&128==0{if pos>1&&v==0{return Err(bad())}break}shift+=7;if shift>28{return Err(bad())}}
 if len!=expected as u64{return Err(bad())}
 let mut out=0usize;
 while pos<b.len(){let t=b[pos];pos+=1;let k=t&3;
  let take=|p:&mut usize,n:usize|->Result<u32>{let s=b.get(*p..*p+n).ok_or_else(bad)?;*p+=n;Ok(s.iter().enumerate().fold(0,|v,(i,x)|v|(u32::from(*x)<<(8*i))))};
  let n=if k==0{let code=usize::from(t>>2);let n=if code<60{code+1}else{(take(&mut pos,code-59)? as usize).checked_add(1).ok_or_else(bad)?};
    pos=pos.checked_add(n).filter(|v|*v<=b.len()).ok_or_else(bad)?;n
  }else{let (n,off)=match k{1=>(usize::from((t>>2)&7)+4,(u32::from(t&224)<<3)|take(&mut pos,1)?),2=>(usize::from(t>>2)+1,take(&mut pos,2)?),_=>(usize::from(t>>2)+1,take(&mut pos,4)?)};
    if off==0||off as usize>out{return Err(bad())}n};
  out=out.checked_add(n).filter(|v|*v<=expected).ok_or_else(bad)?;
 }if out!=expected{return Err(bad())}Ok(())
}
#[derive(Clone,Copy)]pub enum Texture{Color,Alpha}
pub struct Filter{tex:Texture,blocks:usize,budget:MemoryBudget,s:StreamId,e:Epoch,closed:bool}
impl Filter{
 pub fn new(tex:Texture,w:u16,h:u16,budget:MemoryBudget,s:StreamId,e:Epoch)->Result<Self>{
 if w==0||h==0||w>4096||h>4096{return Err(bad())}
 Ok(Self{tex,blocks:usize::from(w).div_ceil(4)*usize::from(h).div_ceil(4),budget,s,e,closed:false})}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
 if self.closed||p.stream()!=self.s||p.epoch()!=self.e{return Err(state())}
 if p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}
 let b=p.payload().as_slice();let(t,body,end)=section(b)?;
 if t!=13||end!=b.len(){return Err(bad())}
 let mut rest=body;let mut slots=[None,None];
 for expected in 0..2{let(t,data,end)=section(rest)?;
 let (i,size)=match t&15{15=>(0,16*self.blocks),1=>(1,8*self.blocks),_=>return Err(bad())};
 if i!=expected||slots[i].is_some(){return Err(bad())}
 match t>>4{10 if data.len()==size=>{},11=>snappy(data,size)?,_=>return Err(bad())}
 slots[i]=Some(&rest[..end]);rest=&rest[end..];
 }if !rest.is_empty(){return Err(bad())}
 let raw=slots[match self.tex{Texture::Color=>0,Texture::Alpha=>1}].ok_or_else(bad)?;
 let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
 Packet::new(self.s,self.e,SharedBytes::copy_from_slice(&self.budget,raw)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.e{return Err(state())}self.e=e;self.closed=false;Ok(())}
}
#[test]fn snappy_bounds(){assert!(snappy(&[8,0,42,13,1],8).is_ok());for b in [&[8,13,1][..],&[8,0,42,13,0],&[7,0,42,13,1],&[8,0,42,13,1,0]]{assert!(snappy(b,8).is_err())}}
#[test]fn headers_budget_and_epoch(){
 use fm_core::packet::{MetadataEntry,PacketFlags};
 use fm_core::{TimeBase,Timestamp};
 let budget=MemoryBudget::new(1024);
 let bytes=|x:&[u8]|SharedBytes::copy_from_slice(&budget,x).unwrap();
 let mut wire=vec![32,0,0,13,16,0,0,0xaf];wire.extend([17;16]);wire.extend([8,0,0,0xa1]);wire.extend([33;8]);
 let mut tags=PacketAnnotations::default();tags.push_tag(MetadataEntry{namespace:*b"TEST",key:bytes(b"x"),value:bytes(b"y")}).unwrap();
 let ts=Some(Timestamp::new(7,TimeBase::new(1,25).unwrap()));
 let p=Packet::new(StreamId(3),Epoch(5),bytes(&wire),PacketHeader{pts:ts,dts:ts,duration:ts,position:Some(29),flags:PacketFlags{key:true,..Default::default()}},tags).unwrap();
 let mut f=Filter::new(Texture::Alpha,4,4,MemoryBudget::new(12),p.stream(),p.epoch()).unwrap();let q=f.transform(&p).unwrap();
 assert_eq!(q.payload().as_slice(),&wire[24..]);assert_eq!(q.metadata()[0].value.as_slice(),b"y");
 assert_eq!((q.pts(),q.dts(),q.duration(),q.position(),q.flags()),(p.pts(),p.dts(),p.duration(),p.position(),p.flags()));
 assert!(f.transform(&p).is_err());drop(q);assert!(f.transform(&p).is_ok());
 f.finish().unwrap();assert!(f.transform(&p).is_err());assert!(f.finish().is_err());assert!(f.reset(Epoch(5)).is_err());f.reset(Epoch(6)).unwrap();assert!(f.transform(&p).is_err());
}
