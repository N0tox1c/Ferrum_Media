//! Low-overhead, sized, base-layer AV1 OBUs, one visible frame OBU per
//! temporal delimiter. Sequence and frame prefix classification only: not
//! entropy decoding, full AV1 header conformance, Annex B or tile-group assembly.
//! Bounded staging and configuration are separate from detached-packet quota.
use crate::parser::Feed;
use fm_core::cancellation::CancellationToken;
use fm_core::codec::PullOutcome;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};

const MAX_AU:usize=512*1024;
const MAX_CONFIG:usize=1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn limit(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
#[derive(Clone,Copy)]
enum Phase {Header, Length{kind:u8,size:usize,shift:u32}, Payload{kind:u8,start:usize,left:usize}}
#[derive(Clone,Copy,PartialEq,Eq)]
enum State {Open,Draining,Eof,Failed}
#[derive(Debug)]
pub struct AccessUnit { pub packet:Packet, pub epoch_byte_offset:u64 }
struct Ready {key:bool, config:Option<Vec<u8>>}
pub struct Parser {
    stream:StreamId, epoch:Epoch, budget:MemoryBudget, state:State, phase:Phase,
    bytes:Vec<u8>, delimiter:bool, seq:Option<(usize,usize)>, config:Option<Vec<u8>>,
    ready:Option<Ready>, offset:u64,
}
/// Parse only the prefix needed to know whether frame_type is explicitly present.
/// The entire sequence OBU must be present, but not all fields are interpreted.
fn reduced(seq:&[u8])->Result<bool>{
    let Some(&v)=seq.first()else{return Err(bad("AV1 empty sequence header"))};
    if seq.len()<4{return Err(bad("AV1 short sequence header"))}
    if v>>5>2{return Err(unsupported("AV1 reserved sequence profile"))}
    let still=v&0x10!=0;
    let reduced=v&0x08!=0;
    if still!=reduced{return Err(unsupported("AV1 only reduced still or regular sequence"))}
    Ok(reduced)
}
impl Parser {
    pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self {
        Self{stream,epoch,budget,state:State::Open,phase:Phase::Header,bytes:Vec::new(),
            delimiter:false,seq:None,config:None,ready:None,offset:0}
    }
    fn complete(&mut self,kind:u8,start:usize)->Result<()> {
        let end=self.bytes.len();
        let data=&self.bytes[start..end];
        match kind {
            2=>{
                if !data.is_empty(){return Err(bad("AV1 nonempty temporal delimiter"))}
                self.delimiter=true;
            }
            1=>{
                reduced(data)?;
                if data.len()>MAX_CONFIG{return Err(limit("AV1 sequence header cap"))}
                if self.config.as_ref().is_some_and(|c|c!=data){return Err(unsupported("AV1 sequence change requires reset"))}
                self.seq=Some((start,end));
            }
            6=>{
                let seq=self.seq.map(|(a,b)|&self.bytes[a..b]).or(self.config.as_deref())
                    .ok_or_else(||bad("AV1 initial sequence header required"))?;
                let is_reduced=reduced(seq)?;
                let &prefix=data.first().ok_or_else(||bad("AV1 empty frame OBU"))?;
                let key=if is_reduced{
                    if self.seq.is_none(){return Err(unsupported("AV1 reduced still requires sequence header"))}
                    true
                }else{
                    if prefix&0x80!=0{return Err(unsupported("AV1 show-existing frame unsupported"))}
                    let ft=(prefix>>5)&3;
                    if ft>1||prefix&0x10==0{return Err(unsupported("AV1 visible I/P frame required"))}
                    ft==0
                };
                if self.config.is_none()&&!key{return Err(unsupported("AV1 stream must start with key frame"))}
                if self.seq.is_some()&&!key{return Err(unsupported("AV1 sequence header must accompany key frame"))}
                let config=if self.config.is_none(){
                    let mut cfg=Vec::new();cfg.try_reserve_exact(seq.len()).map_err(|_|limit("AV1 config allocation"))?;
                    cfg.extend_from_slice(seq);Some(cfg)
                }else{None};
                self.ready=Some(Ready{key,config});
            }
            _=>return Err(state("AV1 internal OBU kind")),
        }
        self.phase=Phase::Header;Ok(())
    }
    fn byte(&mut self,b:u8)->Result<()>{
        let cap=MAX_AU.min(self.budget.limit());
        if self.bytes.len()>=cap{return Err(limit("AV1 access-unit staging cap"))}
        if self.bytes.len()==self.bytes.capacity(){
            let next=self.bytes.len().saturating_mul(2).max(64).min(cap);
            self.bytes.try_reserve_exact(next-self.bytes.len()).map_err(|_|limit("AV1 staging allocation"))?;
        }
        let prior=self.bytes.len();
        self.bytes.push(b);
        match self.phase{
            Phase::Header=>{
                if b&0x87!=2{return Err(unsupported("AV1 requires sized base-layer low-overhead OBU"))}
                let kind=(b>>3)&15;
                match kind{
                    2 if prior==0&&!self.delimiter=>{},
                    1 if self.delimiter&&self.seq.is_none()=>{},
                    6 if self.delimiter=>{},
                    _=>return Err(unsupported("AV1 one frame OBU following temporal delimiter and optional sequence header")),
                }
                self.phase=Phase::Length{kind,size:0,shift:0};
            }
            Phase::Length{kind,size,shift}=>{
                let size=size|(usize::from(b&127)<<shift);
                if b&128!=0{
                    if shift==21{return Err(limit("AV1 OBU length field cap"))}
                    self.phase=Phase::Length{kind,size,shift:shift+7};
                }else{
                    if shift!=0&&b==0{return Err(bad("AV1 noncanonical OBU length"))}
                    if size>cap-self.bytes.len(){return Err(limit("AV1 OBU extent exceeds access-unit cap"))}
                    if kind==2&&size!=0{return Err(bad("AV1 nonempty temporal delimiter"))}
                    if kind==1&&size>MAX_CONFIG{return Err(limit("AV1 sequence header cap"))}
                    let start=self.bytes.len();
                    if size==0{self.complete(kind,start)?}
                    else{self.phase=Phase::Payload{kind,start,left:size};}
                }
            }
            Phase::Payload{kind,start,left}=>{
                if left==1{self.complete(kind,start)?}
                else{self.phase=Phase::Payload{kind,start,left:left-1};}
            }
        }
        Ok(())
    }
    /// Stop at one completed temporal unit. Errors fail this epoch; reset is
    /// required. Prior output packets retain ownership of their immutable bytes.
    pub fn feed(&mut self,input:&[u8],token:&CancellationToken)->Result<Feed>{
        token.check()?;
        if self.state!=State::Open{return Err(state("AV1 parser ingress sealed"))}
        if self.ready.is_some(){return Ok(Feed{consumed:0,packet_ready:true})}
        for (i,&b) in input.iter().enumerate(){
            if let Err(e)=self.byte(b){self.state=State::Failed;return Err(e)}
            if self.ready.is_some(){return Ok(Feed{consumed:i+1,packet_ready:true})}
        }
        Ok(Feed{consumed:input.len(),packet_ready:false})
    }
    pub fn finish(&mut self,token:&CancellationToken)->Result<()>{
        token.check()?;
        if self.state!=State::Open{return Err(state("AV1 parser already sealed"))}
        if self.ready.is_none()&&!self.bytes.is_empty(){self.state=State::Failed;return Err(bad("AV1 incomplete temporal unit at EOF"))}
        self.state=State::Draining;Ok(())
    }
    pub fn pull(&mut self,token:&CancellationToken)->Result<PullOutcome<AccessUnit>>{
        token.check()?;
        match self.state{
            State::Failed=>return Err(state("AV1 parser epoch failed")),
            State::Eof=>return Ok(PullOutcome::Eof),
            State::Draining if self.ready.is_none()=>{self.state=State::Eof;return Ok(PullOutcome::Eof)},
            _=>{}
        }
        let Some(ready)=self.ready.as_ref()else{return Ok(PullOutcome::NeedInput)};
        let next=self.offset.checked_add(self.bytes.len() as u64)
            .ok_or_else(||MediaError::new(ErrorKind::Overflow,"AV1 epoch byte offset"))?;
        let packet=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.bytes)?,
            PacketHeader{position:Some(self.offset),flags:PacketFlags{key:ready.key,..Default::default()},..Default::default()},Default::default())?;
        let ready=self.ready.take().ok_or_else(||state("AV1 lost ready temporal unit"))?;
        if ready.config.is_some(){self.config=ready.config;}
        let result=AccessUnit{packet,epoch_byte_offset:self.offset};self.offset=next;
        self.bytes.clear();self.delimiter=false;self.seq=None;self.phase=Phase::Header;
        Ok(PullOutcome::Item(result))
    }
    pub fn reset(&mut self,epoch:Epoch)->Result<usize>{
        if epoch<=self.epoch{return Err(state("AV1 parser reset requires newer epoch"))}
        let n=self.bytes.len();self.bytes.clear();self.state=State::Open;self.phase=Phase::Header;
        self.delimiter=false;self.seq=None;self.ready=None;self.config=None;self.offset=0;self.epoch=epoch;Ok(n)
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::cancellation::CancellationSource;
    fn token()->CancellationToken{CancellationSource::new(None).token()}
    // Structural prefix fixtures, not independently decodable pictures.
    const KEY:&[u8]=&[0x12,0,0x0a,4,0,0,0,1,0x32,2,0x10,0x33];
    const INTER:&[u8]=&[0x12,0,0x32,2,0x30,0x22];
    #[test]fn arbitrary_chunks_and_quota_retry_exact_offsets(){
        let raw=[KEY,INTER,KEY].concat();let t=token();
        for chunk in [1,2,3,7,17,257]{
            let budget=MemoryBudget::new(KEY.len()+INTER.len());let mut p=Parser::new(StreamId(3),Epoch(1),budget.clone());
            let mut off=0;let mut packets=vec![];
            while off<raw.len(){
                let f=p.feed(&raw[off..(off+chunk).min(raw.len())],&t).unwrap();off+=f.consumed;
                if f.packet_ready{
                    assert_eq!(p.feed(&[0],&t).unwrap().consumed,0);
                    if packets.len()==2{assert!(p.pull(&t).is_err());packets.clear()}
                    let PullOutcome::Item(a)=p.pull(&t).unwrap()else{panic!("missing AV1 packet")};
                    let (expect,pos,key)=if off==KEY.len(){(KEY,0,true)}else if off==KEY.len()+INTER.len(){(INTER,KEY.len() as u64,false)}else{(KEY,(KEY.len()+INTER.len()) as u64,true)};
                    assert_eq!(a.packet.payload().as_slice(),expect);assert_eq!(a.epoch_byte_offset,pos);assert_eq!(a.packet.position(),Some(pos));assert_eq!(a.packet.flags().key,key);
                    assert_eq!((a.packet.pts(),a.packet.dts(),a.packet.duration()),(None,None,None));packets.push(a);
                }
            }
            p.finish(&t).unwrap();assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
            drop(packets);assert_eq!(budget.used(),0);assert!(p.reset(Epoch(1)).is_err());assert_eq!(p.reset(Epoch(2)).unwrap(),0);
        }
    }
    #[test]fn rejects_incomplete_and_hidden_frames_and_handles_reset(){
        let t=token();let mut p=Parser::new(StreamId(1),Epoch(0),MemoryBudget::new(1024));
        assert!(!p.feed(&KEY[..KEY.len()-1],&t).unwrap().packet_ready);assert!(p.finish(&t).is_err());assert!(p.pull(&t).is_err());
        assert_eq!(p.reset(Epoch(1)).unwrap(),KEY.len()-1);
        assert!(p.feed(INTER,&t).is_err());p.reset(Epoch(2)).unwrap();
        assert!(p.feed(KEY,&t).unwrap().packet_ready);let PullOutcome::Item(_)=p.pull(&t).unwrap()else{panic!()};
        for (i,prefix) in [0x80,0x20,0x50].into_iter().enumerate(){
            let mut inter=INTER.to_vec();inter[4]=prefix;assert!(p.feed(&inter,&t).is_err());
            p.reset(Epoch(3+i as u64)).unwrap();assert!(p.feed(KEY,&t).unwrap().packet_ready);let PullOutcome::Item(_)=p.pull(&t).unwrap()else{panic!()};
        }
        let c=CancellationSource::new(None);c.cancel();assert!(p.feed(INTER,&c.token()).is_err());
    }
}
