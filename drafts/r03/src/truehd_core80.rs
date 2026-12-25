//! TrueHD FBA core extraction, bounded fixed 28-byte major-sync header
//! and 1..4 substream-directory words (no extension or extra words).
//! Strip fourth substream only, retain first three exact payload regions,
//! update declared size, major sync CRC and check nibble. No entropy decode,
//! Atmos/object metadata interpretation or AC-3 interleave.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketAnnotations};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported TrueHD core packet")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale TrueHD core filter")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"TrueHD core extent")}
fn word(b:&[u8])->u16{u16::from_be_bytes(b.try_into().unwrap())}
fn crc(x:&[u8])->u16{let mut r=0u16;for &b in &x[..x.len()-2]{r^=u16::from(b)<<8;for _ in 0..8{r=(r<<1)^if r&0x8000!=0{0x002d}else{0}}}r^word(&x[x.len()-2..])}
fn parity(h:&[u8],dir:&[u8])->u8{h.iter().chain(dir).fold(0u8,|a,&v|a^v^(v>>4))&15}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]struct Format{count:u8,info:u32}
fn inspect(b:&[u8],prev:Option<Format>)->Result<(Option<Vec<u8>>,Format)>{
 if !(8..=8190).contains(&b.len())||usize::from(word(&b[..2])&4095)*2!=b.len(){return Err(bad())}
 let major=b[4..7]==[0xf8,0x72,0x6f];
 let (f,at)=if major{
 if b.len()<32||b[7]!=0xba||b[12..14]!=[0xb7,0x52]||b[29]&1!=0||crc(&b[4..30])!=word(&b[30..32]){return Err(bad())}
 let count=b[20]>>4;let info=u32::from_be_bytes(b[8..12].try_into().unwrap());
 if !(1..=4).contains(&count)||!matches!(b[8]>>4,0..=2|8..=10){return Err(bad())}
 let f=Format{count,info};if prev.is_some_and(|p|p!=f){return Err(bad())}(f,32)
 }else{(prev.ok_or_else(bad)?,4)};
 let end=at+usize::from(f.count)*2;let d=b.get(at..end).ok_or_else(bad)?;
 if parity(&b[..4],d)!=15{return Err(bad())}
 let mut last=0usize;let mut third=0usize;
 for (i,p) in d.chunks_exact(2).enumerate(){let v=word(p);
 if v&0x8000!=0||(v&0x4000==0)!=major{return Err(bad())}
 let n=usize::from(v&4095)*2;if n<=last||end+n>b.len(){return Err(bad())}last=n;if i==2{third=n}
 }
 if end+last!=b.len(){return Err(bad())}
 if f.count!=4{return Ok((None,f))}
 let n=at+6+third;let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|cap())?;
 out.extend_from_slice(&b[..at+6]);out.extend_from_slice(&b[end..end+third]);
 if major{out[20]=(out[20]&15)|0x30;let c=crc(&out[4..30]);out[30..32].copy_from_slice(&c.to_be_bytes())}
 out[..2].copy_from_slice(&((n/2)as u16).to_be_bytes());out[0]|=(15^parity(&out[..4],&out[at..at+6]))<<4;
 Ok((Some(out),f))
}
pub struct Filter{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,format:Option<Format>}
impl Filter{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{budget,stream,epoch,closed:false,format:None}}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
 if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
 if p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}
 let (b,f)=inspect(p.payload().as_slice(),self.format)?;
 let q=if let Some(v)=b{let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
 Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&v)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)?}
 else{p.clone()};self.format=Some(f);Ok(q)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.budget.clone(),self.stream,e);Ok(())}
}
pub fn fixture(mut input:&[u8])->Result<Vec<u8>>{
 if input.is_empty()||input.len()>16<<20{return Err(cap())}let budget=MemoryBudget::new(32768);let s=StreamId(0);let e=Epoch(0);let clock=TimeBase::new(1,1000)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_truehd_core80("truehd_core",budget.clone(),s,e)?;let mut i=0i64;let mut pos=0u64;let mut out=Vec::new();
 while !input.is_empty(){let h=input.get(..2).ok_or_else(bad)?;let n=usize::from(word(h)&4095)*2;if n<8{return Err(bad())}let b=input.get(..n).ok_or_else(bad)?;input=&input[n..];let t=Some(Timestamp::new(i,clock));
 let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new(1,clock)),position:Some(pos),..Default::default()},Default::default())?;
 let q=f.transform(&p)?;if q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.position()!=p.position()||q.flags()!=p.flags(){return Err(bad())}let d=q.payload().as_slice();out.try_reserve(d.len()).map_err(|_|cap())?;out.extend_from_slice(d);i+=1;pos+=n as u64;
 }f.finish()?;Ok(out)
}
#[test]fn state_and_missing_major(){let budget=MemoryBudget::new(128);let s=StreamId(0);let e=Epoch(0);let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,&[0x90,4,0,0,0x60,1,1,2]).unwrap(),Default::default(),Default::default()).unwrap();let mut f=Filter::new(budget,s,e);assert!(f.transform(&p).is_err());f.finish().unwrap();assert!(f.transform(&p).is_err());assert!(f.reset(e).is_err());f.reset(Epoch(1)).unwrap();assert!(f.transform(&p).is_err())}
