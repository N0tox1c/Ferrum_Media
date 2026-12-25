//! Deterministic packet-loss/byte-corruption simulator, a bounded profile
//! of FFmpeg's noise BSF: constant amount (0 disables rewriting) and
//! optional drop expression eq(mod(n,period),phase). No expression VM,
//! time-dependent random modes, deprecated dropamount or entropy parsing.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketAnnotations};
const CAP:usize=4<<20;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported noise BSF profile")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"noise BSF extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale noise BSF")}
#[derive(Clone,Copy,Debug)]pub struct Config{pub amount:u32,pub period:u32,pub phase:u32}
impl Config{fn check(self)->Result<()>{if self.amount>i32::MAX as u32||self.period>i32::MAX as u32||(self.period==0&&self.phase!=0)||(self.period!=0&&self.phase>=self.period){return Err(bad())}Ok(())}}
pub struct Filter{cfg:Config,budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,index:u64,acc:u32}
impl Filter{
 pub fn new(cfg:Config,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Result<Self>{cfg.check()?;Ok(Self{cfg,budget,stream,epoch,closed:false,index:0,acc:0})}
 pub fn transform(&mut self,p:&Packet)->Result<Option<Packet>>{
 if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
 let b=p.payload().as_slice();if b.is_empty()||b.len()>CAP{return Err(bad())}
 let next=self.index.checked_add(1).ok_or_else(cap)?;
 if self.cfg.period!=0&&self.index%u64::from(self.cfg.period)==u64::from(self.cfg.phase){
 self.acc=self.acc.wrapping_add(1);self.index=next;return Ok(None)}
 if self.cfg.amount==0{self.index=next;return Ok(Some(p.clone()))}
 let mut acc=self.acc;let mut v=Vec::new();v.try_reserve_exact(b.len()).map_err(|_|cap())?;
 for &x in b{acc=acc.wrapping_add(u32::from(x)+1);v.push(if acc%self.cfg.amount==0{acc as u8}else{x})}
 let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}for sd in p.side_data(){tags.push_side(sd.clone())?}
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&v)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)?;
 self.acc=acc;self.index=next;Ok(Some(q))
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.cfg,self.budget.clone(),self.stream,e)?;Ok(())}
}
/// Repeated LE u32 size + packet. Output kept packet index u64 + size + payload.
pub fn fixture(cfg:Config,mut input:&[u8])->Result<Vec<u8>>{
 if input.is_empty()||input.len()>32<<20{return Err(cap())}let budget=MemoryBudget::new(CAP*2);let s=StreamId(0);let e=Epoch(0);let clock=TimeBase::new(1,1000)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_noise73("noise",cfg,budget.clone(),s,e)?;let mut index=0u64;let mut pos=0u64;let mut out=Vec::new();
 while !input.is_empty(){let h=input.get(..4).ok_or_else(bad)?;let n=u32::from_le_bytes(h.try_into().unwrap())as usize;input=&input[4..];let raw=input.get(..n).ok_or_else(bad)?;input=&input[n..];let t=Some(Timestamp::new(index as i64,clock));
 let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,raw)?,PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new(1,clock)),position:Some(pos),..Default::default()},Default::default())?;
 if let Some(q)=f.transform(&p)?{if q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.position()!=p.position()||q.flags()!=p.flags(){return Err(bad())}
 let b=q.payload().as_slice();out.try_reserve(12+b.len()).map_err(|_|cap())?;out.extend_from_slice(&index.to_le_bytes());out.extend_from_slice(&(b.len()as u32).to_le_bytes());out.extend_from_slice(b);}
 index+=1;pos+=n as u64;
 }f.finish()?;Ok(out)
}
#[test]fn state_wrap_and_atomic_quota(){
 let budget=MemoryBudget::new(16);let s=StreamId(0);let e=Epoch(0);
 let source=|x:&[u8]|Packet::new(s,e,SharedBytes::copy_from_slice(&budget,x).unwrap(),Default::default(),Default::default()).unwrap();
 let mut f=Filter::new(Config{amount:1,period:3,phase:0},MemoryBudget::new(3),s,e).unwrap();
 assert!(f.transform(&source(&[11,22])).unwrap().is_none());let q=f.transform(&source(&[0,1,2])).unwrap().unwrap();assert_eq!(q.payload().as_slice(),[2,4,7]);
 assert!(f.transform(&source(&[3])).is_err());drop(q);let q=f.transform(&source(&[3])).unwrap().unwrap();assert_eq!(q.payload().as_slice(),[11]);drop(q);
 f.acc=u32::MAX;assert!(f.transform(&source(&[8])).unwrap().is_none());let q=f.transform(&source(&[0])).unwrap().unwrap();assert_eq!(q.payload().as_slice(),[1]);f.finish().unwrap();assert!(f.transform(&source(&[0])).is_err());assert!(f.reset(e).is_err());f.reset(Epoch(1)).unwrap();assert!(f.transform(&source(&[0])).is_err());
}
