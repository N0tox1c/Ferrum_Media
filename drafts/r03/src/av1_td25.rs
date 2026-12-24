//! AV1 low-overhead OBU temporal delimiter metadata BSF. Bounded canonical
//! one-frame self-contained temporal unit: optional initial delimiter,
//! one sequence header and one frame OBU. No coded-picture inspection,
//! metadata editing, scalability, extension, annex-B or multi-frame TU.
use fm_core::{BufferPool, Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, StreamId};
use fm_core::packet::{PacketAnnotations, PacketHeader, SideDataKind};
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Mode{Pass,Insert,Remove}
pub struct TemporalDelimiter{mode:Mode,budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid canonical single-frame AV1 OBU packet")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AV1 OBU packet extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed AV1 metadata BSF or stale stream/epoch")}
fn unsupported()->MediaError{MediaError::new(ErrorKind::Unsupported,"AV1 metadata BSF cannot certify changed side data")}
const TD:[u8;2]=[0x12,0];
fn validate(b:&[u8])->Result<bool>{
    if b.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(limit());}
    let mut pos=0;let mut td=false;let mut seq=false;let mut frame=false;
    while pos<b.len(){
        let start=pos;let h=b[pos];pos+=1;
        if h&0x87!=2||frame{return Err(bad());}
        let mut size=0usize;let mut done=false;
        for i in 0..4{
            let x=*b.get(pos).ok_or_else(bad)?;pos+=1;
            size|=usize::from(x&127)<<(7*i);
            if x&128==0{if i!=0&&x==0{return Err(bad());}done=true;break;}
        }
        if !done{return Err(bad());}
        let end=pos.checked_add(size).filter(|&n|n<=b.len()).ok_or_else(bad)?;
        match h>>3 {
            2 if start==0&&size==0=>td=true,
            1 if !seq&&size>0=>seq=true,
            6 if seq&&size>0=>frame=true,
            _=>return Err(bad())
        }
        pos=end;
    }
    if !seq||!frame{return Err(bad());}
    Ok(td)
}
impl TemporalDelimiter{
    pub fn new(mode:Mode,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{mode,budget,stream,epoch,closed:false}}
    pub fn transform(&mut self,input:&Packet)->Result<Packet>{
        if self.closed||input.stream()!=self.stream||input.epoch()!=self.epoch{return Err(state());}
        if input.flags().corrupt||input.flags().discard{return Err(bad());}
        let raw=input.payload().as_slice();let td=validate(raw)?;
        let insert=self.mode==Mode::Insert&&!td;let remove=self.mode==Mode::Remove&&td;
        let mut a=PacketAnnotations::default();
        for entry in input.side_data(){
            if (insert||remove)&&!matches!(entry.kind,SideDataKind::DisplayMatrix|SideDataKind::MasteringDisplay|SideDataKind::ContentLight){return Err(unsupported());}
            a.push_side(entry.clone())?;
        }
        for tag in input.metadata(){a.push_tag(tag.clone())?;}
        let data=if insert{
            let n=raw.len().checked_add(2).filter(|&n|n<=crate::MAX_CODED_VIDEO_BYTES).ok_or_else(limit)?;
            let pool=BufferPool::new(&self.budget,n,1)?;let mut writer=pool.acquire(n)?;
            let (prefix,body)=writer.as_mut_slice().split_at_mut(2);prefix.copy_from_slice(&TD);body.copy_from_slice(raw);writer.freeze()
        }else if remove {input.payload().slice(2..raw.len())?}else{input.payload().clone()};
        let header=PacketHeader{pts:input.pts(),dts:input.dts(),duration:input.duration(),position:input.position(),flags:input.flags()};
        Packet::new(self.stream,self.epoch,data,header,a)
    }
    pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state());}self.closed=true;Ok(())}
    pub fn reset(&mut self,epoch:Epoch)->Result<()>{if epoch.0<=self.epoch.0{return Err(state());}self.epoch=epoch;self.closed=false;Ok(())}
}
#[cfg(test)]
mod tests{
use super::*;use fm_core::SharedBytes;
fn packet(b:&[u8])->Packet{Packet::new(StreamId(0),Epoch(1),SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()),b).unwrap(),Default::default(),Default::default()).unwrap()}
#[test]fn idempotent_insert_and_zero_copy_remove(){
let b=[0x0a,1,1,0x32,2,2,3];let p=packet(&b);let mut f=TemporalDelimiter::new(Mode::Insert,MemoryBudget::new(9),StreamId(0),Epoch(1));let q=f.transform(&p).unwrap();assert_eq!(q.payload().as_slice(),&[0x12,0,0x0a,1,1,0x32,2,2,3]);assert_eq!(f.transform(&q).unwrap().payload().as_slice().as_ptr(),q.payload().as_slice().as_ptr());let mut d=TemporalDelimiter::new(Mode::Remove,MemoryBudget::new(0),StreamId(0),Epoch(1));assert_eq!(d.transform(&q).unwrap().payload().as_slice().as_ptr(),q.payload().as_slice()[2..].as_ptr());assert_eq!(d.transform(&q).unwrap().payload().as_slice(),b);assert!(TemporalDelimiter::new(Mode::Insert,MemoryBudget::new(8),StreamId(0),Epoch(1)).transform(&p).is_err());}
#[test]fn rejects_bad_lengths_and_multi_units(){for b in [&[][..],&[0x12,1,0],&[0xa,0x81,0,0,0x32,1,1],&[0xa,1,1,0x32,2,1],&[0xa,1,1,0x32,1,1,0x12,0],&[0x80|0x0a,1,1,0x32,1,1],&[0xa,1,1,0x12,0,0x32,1,1],&[0xa,0x80,0x80,0x80,0x80,0]]{assert!(validate(b).is_err());}}
}
