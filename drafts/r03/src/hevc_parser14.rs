//! Aligned Annex-B HEVC base-layer single-slice IDR/TRAIL access-unit framing.
//! Fixed Main (8-bit) or Main10 (10-bit) 4:2:0 configuration, optional AUD/prefix SEI. Only header
//! boundaries and selected configuration/IDs are checked: this is not entropy
//! decode, complete slice/POC conformance, timestamp synthesis, or container I/O.
use crate::parser::Feed;
use fm_core::cancellation::CancellationToken;
use fm_core::codec::PullOutcome;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use rusty_h265::{bits::BitReader,nal::{NalHeader,unescape},ps::{parse_vps,parse_sps,parse_pps,Vps,Sps,Pps}};

const MAX_AU:usize=512*1024;
const MAX_CONFIG:usize=4096;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn limit(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn prefix(data:&[u8])->Option<usize>{
    if data.starts_with(&[0,0,0,1]){Some(4)}else if data.starts_with(&[0,0,1]){Some(3)}else{None}
}
#[derive(Debug)]
struct Config {vps:Vec<u8>,sps:Vec<u8>,pps:Vec<u8>,pps_id:u8}
struct Parsed {config:Option<Config>,key:bool}
fn clone_config(b:&[u8])->Result<Vec<u8>>{
    let mut v=Vec::new();v.try_reserve_exact(b.len()).map_err(|_|limit("HEVC configuration allocation"))?;v.extend_from_slice(b);Ok(v)
}
fn inspect(bytes:&[u8],known:Option<&Config>)->Result<Parsed>{
    let units=crate::hevc_decode10::nals(bytes)?;
    let (mut vps,mut sps,mut pps):(Option<(&[u8],Vps)>,Option<(&[u8],Sps)>,Option<(&[u8],Pps)>)=(None,None,None);
    let mut aud=false;let mut sei=false;let mut key=None;
    for (i,n) in units.into_iter().enumerate(){
        let h=NalHeader::parse(n).ok_or_else(||bad("HEVC NAL header"))?;
        if h.layer_id!=0||h.temporal_id!=0||key.is_some(){return Err(unsupported("HEVC base layer / temporal layer zero, one slice"))}
        let kind=h.nal_type.id();
        match kind{
            35 if i==0&&!aud=>{aud=true;}
            32 if vps.is_none()&&!sei&&n.len()<=MAX_CONFIG=>{
                let v=parse_vps(&unescape(&n[2..]).data).map_err(|_|bad("HEVC VPS syntax"))?;
                if v.max_layers_minus1!=0||v.max_layer_id!=0||v.max_sub_layers_minus1!=0||v.num_layer_sets_minus1!=0||!matches!(v.ptl.profile(),1|2){return Err(unsupported("HEVC Main/Main10 single layer VPS"))}
                vps=Some((n,v));
            }
            33 if vps.is_some()&&sps.is_none()&&!sei&&n.len()<=MAX_CONFIG=>{
                let s=parse_sps(&unescape(&n[2..]).data).map_err(|_|bad("HEVC SPS syntax"))?;
                if Some(s.vps_id)!=vps.as_ref().map(|x|x.1.id)||Some(s.ptl.profile())!=vps.as_ref().map(|x|x.1.ptl.profile())||s.max_sub_layers_minus1!=0||s.chroma_format_idc!=1||!matches!((s.ptl.profile(),s.bit_depth_luma,s.bit_depth_chroma),(1,8,8)|(2,10,10))||s.width==0||s.height==0||s.width>4096||s.height>4096 {
                    return Err(unsupported("HEVC Main/Main10 matching depth 420 SPS"))
                }
                sps=Some((n,s));
            }
            34 if sps.is_some()&&pps.is_none()&&!sei&&n.len()<=MAX_CONFIG=>{
                let p=parse_pps(&unescape(&n[2..]).data).map_err(|_|bad("HEVC PPS syntax"))?;
                if Some(p.sps_id)!=sps.as_ref().map(|x|x.1.id)||p.dependent_slice_segments_enabled||p.tiles_enabled||p.entropy_coding_sync_enabled{
                    return Err(unsupported("HEVC independent single-slice PPS"))
                }
                pps=Some((n,p));
            }
            39=>{sei=true;}
            0|1|19|20=>{
                let decoded=unescape(&n[2..]);let mut b=BitReader::new(&decoded.data);
                if !b.read_bit().map_err(|_|bad("HEVC first slice flag"))?{return Err(unsupported("HEVC noninitial slice"))}
                if matches!(kind,19|20){b.read_bit().map_err(|_|bad("HEVC IDR output flag"))?;}
                let id=b.read_ue().map_err(|_|bad("HEVC slice PPS ID"))?;
                let expected=match (&vps,&sps,&pps){
                    (Some(_),Some(_),Some((_,p)))=>p.id,
                    (None,None,None)=>known.ok_or_else(||bad("HEVC missing first configuration"))?.pps_id,
                    _=>return Err(bad("HEVC incomplete configuration"))
                };
                if id!=u32::from(expected){return Err(unsupported("HEVC PPS ID changed"))}
                let is_key=matches!(kind,19|20);
                if known.is_none()&&!is_key{return Err(unsupported("HEVC starts with non-IDR"))}
                key=Some(is_key);
            }
            _=>return Err(unsupported("HEVC NAL kind/order outside aligned parser profile")),
        }
    }
    let key=key.ok_or_else(||bad("HEVC access unit lacks slice"))?;
    let config=match (vps,sps,pps){
        (Some((v,_)),Some((s,_)),Some((p,id)))=>{
            if !key{return Err(unsupported("HEVC parameter sets require IDR"))}
            if let Some(old)=known{
                if old.vps!=v||old.sps!=s||old.pps!=p||old.pps_id!=id.id{return Err(unsupported("HEVC configuration change requires reset"))}
                None
            }else{Some(Config{vps:clone_config(v)?,sps:clone_config(s)?,pps:clone_config(p)?,pps_id:id.id})}
        }
        (None,None,None)=>None,
        _=>return Err(bad("HEVC incomplete parameter sets"))
    };
    Ok(Parsed{config,key})
}
#[derive(Debug)]
pub struct AccessUnit {pub packet:Packet,pub epoch_byte_offset:u64}
#[derive(PartialEq,Eq)]
enum State {Open,Draining,Eof,Failed}
pub struct Parser{
    stream:StreamId,epoch:Epoch,budget:MemoryBudget,config:Option<Config>,
    bytes:Vec<u8>,ready:Option<(usize,Parsed)>,sliced:bool,offset:u64,state:State,
}
impl Parser{
    pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{
        Self{stream,epoch,budget,config:None,bytes:Vec::new(),ready:None,sliced:false,offset:0,state:State::Open}
    }
    fn fail<T>(&mut self,e:MediaError)->Result<T>{self.state=State::Failed;Err(e)}
    fn seal(&mut self,n:usize)->Result<()>{
        if n>MAX_AU.min(self.budget.limit()){return self.fail(limit("HEVC AU cap"))}
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(||inspect(&self.bytes[..n],self.config.as_ref()))).unwrap_or_else(|_|Err(bad("HEVC parser syntax failure"))){
            Ok(p)=>{self.ready=Some((n,p));Ok(())},Err(e)=>self.fail(e)
        }
    }
    /// At most one AU and five bytes lookahead (start code + NAL first byte).
    pub fn feed(&mut self,input:&[u8],token:&CancellationToken)->Result<Feed>{
        token.check()?;
        if self.state!=State::Open{return Err(state("HEVC ingress sealed"))}
        if self.ready.is_some(){return Ok(Feed{consumed:0,packet_ready:true})}
        let cap=MAX_AU.min(self.budget.limit())+5;
        for (i,&v) in input.iter().enumerate(){
            if self.bytes.len()>=cap{return self.fail(limit("HEVC staging cap"))}
            if self.bytes.len()==self.bytes.capacity(){
                let next=self.bytes.len().saturating_mul(2).max(64).min(cap);
                if self.bytes.try_reserve_exact(next-self.bytes.len()).is_err(){return self.fail(limit("HEVC staging allocation"))}
            }
            self.bytes.push(v);let n=self.bytes.len();
            if n==4&&prefix(&self.bytes).is_none(){return self.fail(bad("HEVC unaligned input"))}
            if n>=4&&self.bytes[n-4..n-1]==[0,0,1]{
                let begin=if n>=5&&self.bytes[n-5]==0{n-5}else{n-4};
                let kind=(v>>1)&63;
                if self.sliced&&begin!=0{
                    self.seal(begin)?;
                    return Ok(Feed{consumed:i+1,packet_ready:true})
                }
                self.sliced|=matches!(kind,0|1|19|20);
            }
        }
        Ok(Feed{consumed:input.len(),packet_ready:false})
    }
    pub fn finish(&mut self,token:&CancellationToken)->Result<()>{
        token.check()?;if self.state!=State::Open{return Err(state("HEVC already sealed"))}
        self.state=State::Draining;if self.ready.is_none()&&!self.bytes.is_empty(){self.seal(self.bytes.len())?}Ok(())
    }
    pub fn pull(&mut self,token:&CancellationToken)->Result<PullOutcome<AccessUnit>>{
        token.check()?;
        match self.state{
            State::Failed=>return Err(state("HEVC parser failed")),State::Eof=>return Ok(PullOutcome::Eof),
            State::Draining if self.ready.is_none()=>{if self.bytes.is_empty(){self.state=State::Eof;return Ok(PullOutcome::Eof)}self.seal(self.bytes.len())?;}
            _=>{}
        }
        let Some((n,parsed))=self.ready.as_ref()else{return Ok(PullOutcome::NeedInput)};
        let n=*n;let key=parsed.key;let next=self.offset.checked_add(n as u64).ok_or_else(||MediaError::new(ErrorKind::Overflow,"HEVC byte offset"))?;
        let packet=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.bytes[..n])?,PacketHeader{flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
        let (_,parsed)=self.ready.take().ok_or_else(||state("HEVC lost ready AU"))?;
        if parsed.config.is_some(){self.config=parsed.config;}
        let result=AccessUnit{packet,epoch_byte_offset:self.offset};self.offset=next;
        self.bytes.copy_within(n..,0);self.bytes.truncate(self.bytes.len()-n);
        self.sliced=prefix(&self.bytes).and_then(|len|self.bytes.get(len)).is_some_and(|h|matches!((h>>1)&63,0|1|19|20));
        Ok(PullOutcome::Item(result))
    }
    pub fn reset(&mut self,epoch:Epoch)->Result<usize>{
        if epoch<=self.epoch{return Err(state("HEVC reset requires newer epoch"))}
        let n=self.bytes.len();self.bytes.clear();self.ready=None;self.config=None;self.sliced=false;
        self.offset=0;self.epoch=epoch;self.state=State::Open;Ok(n)
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::cancellation::CancellationSource;
    fn token()->CancellationToken{CancellationSource::new(None).token()}
    fn idr()->Vec<u8>{
        // Prior qualified 32x32 black HEVC Main IDR; x265 SEI stripped.
        let s="0000000140010c01ffff01600000030090000003000003001e9280900000000142010101600000030090000003000003001ea042085964ab932bc05a020000030002000003003210000000014401c173d0890000012801af1d80ee238fffd899e0";
        s.as_bytes().chunks_exact(2).map(|p|u8::from_str_radix(std::str::from_utf8(p).unwrap(),16).unwrap()).collect()
    }
    #[test]fn arbitrary_chunks_and_retry_preserve_access_units(){
        let data=idr();let raw=[data.as_slice(),data.as_slice()].concat();let t=token();
        for chunk in [1,2,3,4,5,17,257]{
            let budget=MemoryBudget::new(2048);let mut p=Parser::new(StreamId(3),Epoch(1),budget.clone());let mut out=vec![];
            for b in raw.chunks(chunk){let mut pos=0;while pos<b.len(){
                let f=p.feed(&b[pos..],&t).unwrap();assert!(f.consumed>0);pos+=f.consumed;
                if f.packet_ready{let PullOutcome::Item(a)=p.pull(&t).unwrap()else{panic!("missing AU")};out.push(a);}
            }}
            p.finish(&t).unwrap();while let PullOutcome::Item(a)=p.pull(&t).unwrap(){out.push(a)}
            assert_eq!(out.len(),2);
            for (i,a) in out.iter().enumerate(){assert_eq!(a.packet.payload().as_slice(),data);assert_eq!(a.epoch_byte_offset,(i*data.len())as u64);
                assert!(a.packet.flags().key);assert_eq!((a.packet.pts(),a.packet.dts(),a.packet.duration()),(None,None,None));}
            drop(out);assert_eq!(budget.used(),0);p.reset(Epoch(2)).unwrap();
        }
    }
    #[test]fn truncated_alignment_and_stale_epoch(){
        let t=token();assert!(inspect(&[0,0,1,2,1,0xc0],None).is_err());
        let mut p=Parser::new(StreamId(1),Epoch(0),MemoryBudget::new(1024));p.feed(&[0,0,1],&t).unwrap();assert!(p.finish(&t).is_err());assert!(p.pull(&t).is_err());
        assert!(p.reset(Epoch(0)).is_err());assert_eq!(p.reset(Epoch(1)).unwrap(),3);
        let c=CancellationSource::new(None);c.cancel();assert!(p.feed(&idr(),&c.token()).is_err());
    }
}
