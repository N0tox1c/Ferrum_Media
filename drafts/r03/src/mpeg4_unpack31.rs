//! Bounded MPEG-4 Part2 packed P+B followed by a noncoded P placeholder.
//! Packet-aligned, 25-tick rectangular VOL from the first canonical I,
//! no DivX user data rewrite, multi-B packing, entropy or timestamp synthesis.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};

const CAP:usize=512*1024;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"MPEG4 packed B narrow profile")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale MPEG4 unpack")}
fn vops(b:&[u8])->Vec<usize>{b.windows(4).enumerate().filter_map(|(i,x)|(x==[0,0,1,0xb6]).then_some(i)).take(3).collect()}
fn vop(b:&[u8])->Result<(u8,bool)>{
 if b.len()<6||!b.starts_with(&[0,0,1,0xb6]){return Err(bad());}
 // restricted modulo_time_base=0, 25Hz increments 5 bits.
 let a=b[4];let d=b[5];let k=a>>6;let inc=((a&15)<<1)|(d>>7);
 if k>2||a&0x30!=0x10||inc>=25||d&0x40==0{return Err(bad());}
 let coded=d&0x20!=0;
 if coded&&b.len()<7{return Err(bad());}
 if !coded&&(b.len()!=6||d&31!=0){return Err(bad());}
 Ok((k,coded))
}
fn anchor(b:&[u8])->Result<bool>{
 let mut p=crate::mpeg4_parser25::Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(CAP));let t=fm_core::cancellation::CancellationSource::new(None).token();let f=p.feed(b,&t)?;if f.consumed!=b.len(){return Err(bad());}p.finish(&t)?;let fm_core::codec::PullOutcome::Item(a)=p.pull(&t)? else{return Err(bad());};Ok(a.picture_type==0&&a.vop_coded&&a.time_increment_resolution==25&&a.packet.payload().len()==b.len()&&matches!(p.pull(&t)?,fm_core::codec::PullOutcome::Eof))
}
pub struct Unpack{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,started:bool,pending:Option<SharedBytes>,last_dts:Option<i64>}
impl Unpack{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{budget,stream,epoch,closed:false,started:false,pending:None,last_dts:None}}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state());}
  let b=p.payload().as_slice();let base=TimeBase::new(1,25)?;let dts=p.dts().ok_or_else(bad)?;
  if dts.base()!=base||p.duration()!=Some(Timestamp::new(1,base))||p.pts().is_some_and(|t|t.base()!=base)||self.last_dts.is_some_and(|t|t.checked_add(1)!=Some(dts.ticks()))||b.is_empty()||b.len()>CAP||p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(bad());}
  let positions=vops(b);
  let (payload,pending)=if !self.started{
   if positions.len()!=1||!p.flags().key||!anchor(b)?||b.windows(4).any(|x|x.eq_ignore_ascii_case(b"DivX")){return Err(bad());}
   (p.payload().clone(),None)
  }else if let Some(q)=&self.pending{
   if positions!=[0]||vop(b)?!=(1,false)||p.flags().key{return Err(bad());}
   (q.clone(),None)
  }else{
   if p.flags().key||positions.first()!=Some(&0){return Err(bad());}
   match positions.as_slice(){
    [0]=>{if vop(b)?!=(1,true){return Err(bad());}(p.payload().clone(),None)}
    [0,n]=>{
     if vop(&b[..*n])?!=(1,true)||vop(&b[*n..])?!=(2,true){return Err(bad());}
     if b.windows(4).filter(|x|x.starts_with(&[0,0,1])).count()!=2{return Err(bad());}
     (p.payload().slice(0..*n)?,Some(SharedBytes::copy_from_slice(&self.budget,&b[*n..])?))
    }
    _=>return Err(bad())
   }
  };
  let q=Packet::new(self.stream,self.epoch,payload,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},Default::default())?;
  self.pending=pending;self.started=true;self.last_dts=Some(dts.ticks());Ok(q)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed||!self.started||self.pending.is_some(){return Err(state());}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state());}self.epoch=e;self.closed=false;self.started=false;self.pending=None;self.last_dts=None;Ok(())}
}
pub fn fixture(mut input:&[u8])->Result<Vec<u8>>{
 if input.is_empty()||input.len()>16*1024*1024{return Err(bad());}
 let budget=MemoryBudget::new(16*1024*1024);let s=StreamId(0);let e=Epoch(0);let base=TimeBase::new(1,25)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_mpeg4_unpack("mpeg4_unpack_bframes",budget.clone(),s,e)?;let mut ticks=0;let mut out=vec![];
 while !input.is_empty(){let h=input.get(..4).ok_or_else(bad)?;let n=u32::from_le_bytes(h.try_into().unwrap())as usize;input=&input[4..];let b=input.get(..n).ok_or_else(bad)?;input=&input[n..];let t=Some(Timestamp::new(ticks,base));let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{dts:t,duration:Some(Timestamp::new(1,base)),flags:PacketFlags{key:ticks==0,..Default::default()},..Default::default()},Default::default())?;
 let q=f.transform(&p)?;if q.pts()!=p.pts()||q.dts()!=t||q.duration()!=p.duration(){return Err(bad());}let b=q.payload().as_slice();out.extend_from_slice(&(b.len()as u32).to_le_bytes());out.extend_from_slice(b);ticks+=1;
 }f.finish()?;Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn n_vop_and_prefix(){assert_eq!(vop(&[0,0,1,0xb6,0x50,0x40]).unwrap(),(1,false));assert!(vop(&[0,0,1,0xb6,0x50,0x41]).is_err());assert!(vop(&[0,0,1,0xb6,0x40,0x40]).is_err());assert_eq!(vops(&[0,0,1,0xb6,0x50,0x40,0,0,1,0xb6,0x90]),[0,6]);let mut f=Unpack::new(MemoryBudget::new(128),StreamId(0),Epoch(0));assert!(f.finish().is_err());assert!(f.reset(Epoch(0)).is_err());f.reset(Epoch(1)).unwrap();}}
