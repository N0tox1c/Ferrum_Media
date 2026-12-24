//! Byte-aligned H.263 baseline picture framing. No H.263+/PB/optional
//! coding modes, no entropy validation, no damaged-stream resynchronisation.
use crate::parser::Feed;
use fm_core::cancellation::CancellationToken;
use fm_core::codec::PullOutcome;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};

const CAP:usize=1024*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn uns(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn limit(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn psc(b:&[u8])->bool{b.len()==3&&b[0]==0&&b[1]==0&&b[2]&0xfc==0x80}
struct Bits<'a>{d:&'a[u8],i:usize}
impl Bits<'_>{
    fn get(&mut self,n:usize)->Result<u8>{
        if self.i+n>self.d.len()*8{return Err(bad("truncated H263 picture header"));}
        let mut v=0;for _ in 0..n{v=(v<<1)|((self.d[self.i/8]>>(7-self.i%8))&1);self.i+=1;}Ok(v)
    }
}
#[derive(Clone,Copy,Debug)]
struct Parsed{w:u16,h:u16,tr:u8,intra:bool,quant:u8}
fn inspect(d:&[u8])->Result<Parsed>{
    if d.len()<7||!psc(&d[..3]){return Err(bad("missing H263 picture start"));}
    let mut b=Bits{d,i:22};let tr=b.get(8)?;
    if b.get(1)?!=1||b.get(1)?!=0{return Err(bad("H263 PTYPE markers"));}
    if b.get(3)?!=0{return Err(uns("H263 split/document/freeze indicators"));}
    let (w,h)=match b.get(3)?{
        1=>(128,96),2=>(176,144),3=>(352,288),4=>(704,576),5=>(1408,1152),
        _=>return Err(uns("H263 baseline standard source format required")),
    };
    let intra=b.get(1)?==0;
    if b.get(4)?!=0{return Err(uns("H263 optional UMV/SAC/AP/PB coding unsupported"));}
    let quant=b.get(5)?;if quant==0{return Err(bad("H263 zero picture quant"));}
    if b.get(1)?!=0{return Err(uns("H263 continuous presence multipoint"));}
    let mut extra=0;
    while b.get(1)?!=0{
        extra+=1;if extra>128{return Err(limit("H263 extra picture information cap"));}b.get(8)?;
    }
    if b.i>=d.len()*8{return Err(bad("H263 lacks picture payload"));}
    Ok(Parsed{w,h,tr,intra,quant})
}
/// Independent baseline I-picture preflight, without accepting
/// a concatenated PSC as trailing bytes. Entropy is decoder-owned.
pub(crate) fn single_intra_geometry(bytes:&[u8])->Result<(u16,u16)>{
    let p=inspect(bytes)?;
    if !p.intra||bytes[3..].windows(3).any(psc){return Err(uns("requires one H263 I-picture"));}
    Ok((p.w,p.h))
}
#[derive(Debug)]
pub struct AccessUnit{
    pub packet:Packet,pub epoch_byte_offset:u64,
    pub width:u16,pub height:u16,pub temporal_reference:u8,pub intra:bool,pub quantizer:u8,
}
#[derive(Clone,Copy,PartialEq,Eq)]
enum State{Open,Draining,Eof,Failed}
pub struct Parser{
    stream:StreamId,epoch:Epoch,budget:MemoryBudget,bytes:Vec<u8>,ready:Option<(usize,Parsed)>,
    geometry:Option<(u16,u16)>,offset:u64,state:State,
}
impl Parser{
    pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{
        Self{stream,epoch,budget,bytes:Vec::new(),ready:None,geometry:None,offset:0,state:State::Open}
    }
    fn seal(&mut self,n:usize)->Result<()>{
        if n>CAP.min(self.budget.limit()){self.state=State::Failed;return Err(limit("H263 AU exceeds cap"));}
        match inspect(&self.bytes[..n]){
            Ok(p)=>{
                if self.geometry.is_some_and(|g|g!=(p.w,p.h)){self.state=State::Failed;return Err(uns("H263 in-epoch geometry change"));}
                self.ready=Some((n,p));Ok(())
            },
            Err(e)=>{self.state=State::Failed;Err(e)}
        }
    }
    pub fn feed(&mut self,input:&[u8],token:&CancellationToken)->Result<Feed>{
        token.check()?;
        if self.state!=State::Open{return Err(state("H263 parser ingress sealed"));}
        if self.ready.is_some(){return Ok(Feed{consumed:0,packet_ready:true});}
        let cap=CAP.min(self.budget.limit());
        for (i,&v) in input.iter().enumerate(){
            if self.bytes.len()>=cap+3{self.state=State::Failed;return Err(limit("H263 AU staging cap"));}
            if self.bytes.len()==self.bytes.capacity(){
                let next=self.bytes.len().saturating_mul(2).max(64).min(cap+3);
                if self.bytes.try_reserve_exact(next-self.bytes.len()).is_err(){self.state=State::Failed;return Err(limit("H263 staging allocation"));}
            }
            self.bytes.push(v);let n=self.bytes.len();
            if n==3&&!psc(&self.bytes){self.state=State::Failed;return Err(bad("H263 input not aligned"));}
            if n>3&&psc(&self.bytes[n-3..n]){self.seal(n-3)?;return Ok(Feed{consumed:i+1,packet_ready:true});}
        }
        Ok(Feed{consumed:input.len(),packet_ready:false})
    }
    pub fn finish(&mut self,token:&CancellationToken)->Result<()>{
        token.check()?;if self.state!=State::Open{return Err(state("H263 parser already sealed"));}
        self.state=State::Draining;if self.ready.is_none()&&!self.bytes.is_empty(){self.seal(self.bytes.len())?;}Ok(())
    }
    pub fn pull(&mut self,token:&CancellationToken)->Result<PullOutcome<AccessUnit>>{
        token.check()?;
        match self.state{
            State::Failed=>return Err(state("H263 parser failed")),
            State::Eof=>return Ok(PullOutcome::Eof),
            State::Draining if self.ready.is_none()=>{
                if self.bytes.is_empty(){self.state=State::Eof;return Ok(PullOutcome::Eof);}self.seal(self.bytes.len())?;
            }
            _=>{}
        }
        let Some((n,p))=self.ready else{return Ok(PullOutcome::NeedInput)};
        let end=self.offset.checked_add(n as u64).ok_or_else(||MediaError::new(ErrorKind::Overflow,"H263 AU offset"))?;
        let packet=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.bytes[..n])?,PacketHeader{
            flags:PacketFlags{key:p.intra,..Default::default()},..Default::default()},Default::default())?;
        let au=AccessUnit{packet,epoch_byte_offset:self.offset,width:p.w,height:p.h,temporal_reference:p.tr,intra:p.intra,quantizer:p.quant};
        self.bytes.copy_within(n..,0);self.bytes.truncate(self.bytes.len()-n);
        self.ready=None;self.geometry=Some((p.w,p.h));self.offset=end;
        Ok(PullOutcome::Item(au))
    }
    pub fn reset(&mut self,next:Epoch)->Result<usize>{
        if next<=self.epoch{return Err(state("H263 reset requires newer epoch"));}
        let count=self.bytes.len();self.bytes.clear();self.ready=None;self.geometry=None;self.offset=0;self.epoch=next;self.state=State::Open;Ok(count)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::cancellation::CancellationSource;
    fn token()->CancellationToken{CancellationSource::new(None).token()}
    const I:[u8;8]=[0,0,0x80,2,8,4,0x1e,0x73];
    const P:[u8;8]=[0,0,0x80,6,0x0a,2,2,0x9e];
    #[test]fn picture_headers(){
        let p=inspect(&I).unwrap();assert_eq!((p.w,p.h,p.tr,p.intra,p.quant),(176,144,0,true,4));
        let p=inspect(&P).unwrap();assert_eq!((p.tr,p.intra,p.quant),(1,false,2));
    }
    #[test]fn backpressure_reset_and_budget(){
        let mut a=I.to_vec();a.extend(P);let t=token();
        let mut p=Parser::new(StreamId(3),Epoch(4),MemoryBudget::new(8));
        let fed=p.feed(&a,&t).unwrap();assert!(fed.packet_ready);assert_eq!(fed.consumed,11);
        assert_eq!(p.feed(&a[11..],&t).unwrap().consumed,0);
        let PullOutcome::Item(first)=p.pull(&t).unwrap()else{panic!()};
        assert_eq!(first.packet.payload().as_slice(),I);
        p.feed(&a[11..],&t).unwrap();p.finish(&t).unwrap();
        let c=CancellationSource::new(None);c.cancel();assert_eq!(p.pull(&c.token()).unwrap_err().kind,ErrorKind::Cancelled);
        assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::ResourceLimit);
        drop(first);let PullOutcome::Item(second)=p.pull(&t).unwrap()else{panic!()};
        assert_eq!(second.epoch_byte_offset,8);assert_eq!(second.packet.payload().as_slice(),P);
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));assert!(p.reset(Epoch(4)).is_err());
        assert_eq!(p.reset(Epoch(5)).unwrap(),0);
    }
    #[test]fn rejects_optional_modes_and_truncation(){
        let t=token();
        for (i,mask) in [(0,1),(3,2),(4,1),(5,0x20)]{
            let mut a=I;a[i]^=mask;
            let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(100));
            if p.feed(&a,&t).is_ok(){assert!(p.finish(&t).is_err());}assert!(p.pull(&t).is_err());
        }
        let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(100));
        p.feed(&I[..4],&t).unwrap();assert!(p.finish(&t).is_err());
    }
}

pub(crate) fn ip_picture27(d:&[u8])->Result<(u16,u16,bool)>{
    let p=inspect(d)?;
    if d[3..].windows(3).any(psc){return Err(uns("one H263 picture required"));}
    Ok((p.w,p.h,p.intra))
}
