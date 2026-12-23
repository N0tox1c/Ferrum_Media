//! Bounded Annex-B AU framing for constrained Baseline CAVLC and Main/High CABAC, one I(IDR)/P slice
//! per access unit. Parameter-set IDs and identical in-epoch configuration,
//! optional AUD and prefix SEI, 3/4-byte start codes. Framing only, not entropy,
//! SPS picture geometry, full POC or normative slice-header validation.
//! No timestamps inferred: caller/container owns PTS/DTS/duration.
use crate::parser::Feed;
use fm_core::cancellation::CancellationToken;
use fm_core::codec::PullOutcome;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};

const MAX_AU:usize=1024*1024;
const MAX_CONFIG:usize=4096;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn limit(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}

struct Bits<'a>{bytes:&'a[u8],i:usize,remaining:u8,value:u8,zeros:u8}
impl<'a> Bits<'a>{
    fn new(bytes:&'a[u8])->Self{Self{bytes,i:0,remaining:0,value:0,zeros:0}}
    fn bit(&mut self)->Result<u32>{
        if self.remaining==0 {
            let mut v=*self.bytes.get(self.i).ok_or_else(||bad("truncated AVC header"))?;
            self.i+=1;
            if self.zeros==2&&v==3{
                v=*self.bytes.get(self.i).ok_or_else(||bad("truncated AVC emulation prevention"))?;
                if v>3{return Err(bad("invalid AVC emulation prevention"))}
                self.i+=1;self.zeros=0;
            }else if self.zeros==2&&v<3{return Err(bad("unescaped AVC RBSP prefix"))}
            self.zeros=if v==0 {self.zeros+1}else{0};
            self.remaining=8;self.value=v;
        }
        self.remaining-=1;Ok(u32::from((self.value>>self.remaining)&1))
    }
    fn read(&mut self,n:u8)->Result<u32>{
        let mut v=0;for _ in 0..n{v=(v<<1)|self.bit()?}Ok(v)
    }
    fn ue(&mut self)->Result<u32>{
        let mut n=0;while self.bit()?==0{n+=1;if n>16{return Err(unsupported("AVC Exp-Golomb prefix exceeds bound"))}}
        Ok((1u32<<n)-1+self.read(n)?)
    }
}
#[derive(Clone,Debug,Eq,PartialEq)]
struct Config {sps:Vec<u8>,pps:Vec<u8>,sps_id:u32,pps_id:u32}
fn sps_id(body:&[u8])->Result<(u32,bool)>{
    if body.len()<4||body.len()>MAX_CONFIG{return Err(limit("AVC SPS extent"))}
    let cabac=match body[0]{66 if body[1]&0x40!=0=>false,77|100=>true,_=>return Err(unsupported("AVC SPS profile outside Baseline/Main/High"))};
    if body[1]&3!=0{return Err(bad("AVC SPS reserved constraint flags"))}
    let mut b=Bits::new(&body[3..]);let id=b.ue()?;
    if id>31{return Err(bad("AVC SPS ID"))}
    if body[0]==100&&(b.ue()?!=1||b.ue()?!=0||b.ue()?!=0){
        return Err(unsupported("AVC High SPS requires native 8-bit 420"));
    }
    Ok((id,cabac))
}
fn pps_ids(body:&[u8],cabac:bool)->Result<(u32,u32)>{
    if body.is_empty()||body.len()>MAX_CONFIG{return Err(limit("AVC PPS extent"))}
    let mut b=Bits::new(body);let (p,s)=(b.ue()?,b.ue()?);
    if p>255||s>31{return Err(bad("AVC PPS/SPS ID"))}
    if (b.bit()?!=0)!=cabac{return Err(unsupported("AVC entropy mode differs from supported SPS profile"))}Ok((p,s))
}
fn copy_config(src:&[u8])->Result<Vec<u8>>{
    let mut v=Vec::new();v.try_reserve_exact(src.len()).map_err(|_|limit("AVC configuration allocation"))?;v.extend_from_slice(src);Ok(v)
}
fn prefix(data:&[u8])->Option<usize>{
    if data.starts_with(&[0,0,0,1]){Some(4)}else if data.starts_with(&[0,0,1]){Some(3)}else{None}
}
#[derive(Debug)]
struct Parsed{config:Option<Config>,key:bool}
fn inspect(bytes:&[u8],known:Option<&Config>)->Result<Parsed>{
    let mut at=0;let mut aud=false;let mut sei=false;let mut sps=None;let mut pps=None;let mut key=None;let mut count=0;
    while at<bytes.len(){
        count+=1;if count>16{return Err(limit("AVC NAL count"))}
        let n=prefix(&bytes[at..]).ok_or_else(||bad("AVC input must be start-code aligned"))?;
        let off=at+n;let header=*bytes.get(off).ok_or_else(||bad("AVC missing NAL header"))?;
        let next=bytes[off+1..].windows(3).position(|w|w==[0,0,1]).map(|i|off+1+i);
        let end=match next{Some(i) if i>off+1&&bytes[i-1]==0=>i-1,Some(i)=>i,None=>bytes.len()};
        let body=bytes.get(off+1..end).ok_or_else(||bad("AVC missing NAL body"))?;
        if body.is_empty()||header&0x80!=0||key.is_some(){return Err(bad("AVC NAL header/body/order"))}
        match header&31{
            9 if !aud&&at==0=>{if header&0x60!=0{return Err(bad("AVC AUD ref flag"))}aud=true;}
            7 if sps.is_none()&&pps.is_none()&&!sei&&header&0x60!=0=>{sps=Some((body,sps_id(body)?));}
            8 if sps.is_some()&&pps.is_none()&&!sei&&header&0x60!=0=>{
                let (si,cabac)=sps.ok_or_else(||bad("AVC missing SPS"))?.1;
                let (p,s)=pps_ids(body,cabac)?;
                if si!=s{return Err(bad("AVC PPS references wrong SPS"))}
                pps=Some((body,p));
            }
            6 if header&0x60==0=>{sei=true;}
            kind @ (1|5)=>{
                let mut b=Bits::new(body);
                if b.ue()?!=0{return Err(unsupported("AVC one slice beginning at macroblock zero required"))}
                let typ=b.ue()?;
                if (kind==5&&(!matches!(typ,2|7)||header&0x60==0))||(kind==1&&!matches!(typ,0|5)){
                    return Err(unsupported("AVC IDR/I and non-IDR/P slices only"))
                }
                let id=b.ue()?;
                let expected=match (sps,pps){(Some(_),Some((_,p)))=>p,(None,None)=>known.ok_or_else(||bad("AVC missing initial parameter sets"))?.pps_id,_=>return Err(bad("AVC incomplete parameter sets"))};
                if id!=expected{return Err(unsupported("AVC slice PPS differs from selected configuration"))}
                if known.is_none()&&kind!=5{return Err(unsupported("AVC first picture must be IDR"))}
                key=Some(kind==5);
            }
            _=>return Err(unsupported("AVC unsupported NAL or prefix order"))
        }
        at=end;
    }
    let key=key.ok_or_else(||bad("AVC missing slice"))?;
    let config=match (sps,pps){
        (Some((s,(si,_))),Some((p,pi)))=>{
            if !key{return Err(unsupported("AVC parameter sets allowed on IDR only"))}
            if let Some(old)=known{
                if old.sps.as_slice()!=s||old.pps.as_slice()!=p||old.sps_id!=si||old.pps_id!=pi{
                    return Err(unsupported("AVC configuration changes require reset"))
                }
                None
            }else{Some(Config{sps:copy_config(s)?,pps:copy_config(p)?,sps_id:si,pps_id:pi})}
        }
        (None,None)=>None,
        _=>return Err(bad("AVC incomplete configuration"))
    };
    Ok(Parsed{config,key})
}
#[derive(Debug)]
pub struct AccessUnit {pub packet:Packet,pub epoch_byte_offset:u64}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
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
        if n>MAX_AU.min(self.budget.limit()){return self.fail(limit("AVC AU cap"))}
        match inspect(&self.bytes[..n],self.config.as_ref()){
            Ok(p)=>{self.ready=Some((n,p));Ok(())},Err(e)=>self.fail(e)
        }
    }
    // One AU + at most five lookahead bytes, including the next NAL header.
    pub fn feed(&mut self,input:&[u8],token:&CancellationToken)->Result<Feed>{
        token.check()?;
        if self.state!=State::Open{return Err(state("AVC parser ingress sealed"))}
        if self.ready.is_some(){return Ok(Feed{consumed:0,packet_ready:true})}
        let cap=MAX_AU.min(self.budget.limit())+5;
        for (i,&v) in input.iter().enumerate(){
            if self.bytes.len()>=cap{return self.fail(limit("AVC staging cap"))}
            if self.bytes.len()==self.bytes.capacity(){
                let next=(self.bytes.len().saturating_mul(2)).max(64).min(cap);
                if self.bytes.try_reserve_exact(next-self.bytes.len()).is_err(){return self.fail(limit("AVC staging allocation"))}
            }
            self.bytes.push(v);let n=self.bytes.len();
            if n==4&&prefix(&self.bytes).is_none(){return self.fail(bad("AVC unaligned input"))}
            if n>=4&&self.bytes[n-4..n-1]==[0,0,1]{
                let begin=if n>=5&&self.bytes[n-5]==0{n-5}else{n-4};
                let kind=v&31;
                if self.sliced&&begin!=0{
                    self.seal(begin)?;
                    return Ok(Feed{consumed:i+1,packet_ready:true})
                }
                self.sliced|=matches!(kind,1|5);
            }
        }
        Ok(Feed{consumed:input.len(),packet_ready:false})
    }
    pub fn finish(&mut self,token:&CancellationToken)->Result<()>{
        token.check()?;if self.state!=State::Open{return Err(state("AVC parser already sealed"))}
        self.state=State::Draining;
        if self.ready.is_none()&&!self.bytes.is_empty(){self.seal(self.bytes.len())?}Ok(())
    }
    pub fn pull(&mut self,token:&CancellationToken)->Result<PullOutcome<AccessUnit>>{
        token.check()?;
        match self.state{
            State::Failed=>return Err(state("AVC parser failed")),
            State::Eof=>return Ok(PullOutcome::Eof),
            State::Draining if self.ready.is_none()=>{
                if self.bytes.is_empty(){self.state=State::Eof;return Ok(PullOutcome::Eof)}
                self.seal(self.bytes.len())?;
            }
            _=>{}
        }
        let Some((n,parsed))=self.ready.as_ref()else{return Ok(PullOutcome::NeedInput)};
        let n=*n;let key=parsed.key;
        let next=self.offset.checked_add(n as u64).ok_or_else(||MediaError::new(ErrorKind::Overflow,"AVC byte offset"))?;
        let packet=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.bytes[..n])?,
            PacketHeader{flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
        let (_,parsed)=self.ready.take().ok_or_else(||state("AVC missing ready AU"))?;
        if parsed.config.is_some(){self.config=parsed.config;}
        let result=AccessUnit{packet,epoch_byte_offset:self.offset};self.offset=next;
        self.bytes.copy_within(n..,0);self.bytes.truncate(self.bytes.len()-n);
        self.sliced=prefix(&self.bytes).and_then(|len|self.bytes.get(len)).is_some_and(|h|matches!(h&31,1|5));
        Ok(PullOutcome::Item(result))
    }
    pub fn reset(&mut self,epoch:Epoch)->Result<usize>{
        if epoch<=self.epoch{return Err(state("AVC reset requires newer epoch"))}
        let n=self.bytes.len();self.bytes.clear();self.ready=None;self.config=None;self.sliced=false;
        self.offset=0;self.epoch=epoch;self.state=State::Open;Ok(n)
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::cancellation::CancellationSource;
    fn token()->CancellationToken{CancellationSource::new(None).token()}
    // Header-only fixtures for parser invariants, not compressed-picture claims.
    // SPS id=0; PPS id=0/SPS id=0/CAVLC; IDR first_mb=0,I slice,pps=0.
    const IDR:&[u8]=&[0,0,0,1,0x67,66,0x40,30,0x80,0,0,1,0x68,0xc0,0x80,0,0,1,0x65,0xb8,0x80];
    const P:&[u8]=&[0,0,0,1,0x41,0xe0,0x80];
    #[test]fn matching_sps_entropy_mode_and_high_depth(){
        // Header-prefix fixtures only; full picture checks are differential.
        assert_eq!(sps_id(&[77,0,30,0x80]).unwrap(),(0,true));
        assert_eq!(sps_id(&[100,0,30,0xac]).unwrap(),(0,true)); // id0/chroma1/depth8/8
        assert!(sps_id(&[100,0,30,0xa0]).is_err()); // missing/truncated depth fields
        assert!(sps_id(&[110,0,30,0xac]).is_err()); // High10 profile
        assert!(sps_id(&[77,1,30,0x80]).is_err()); // reserved constraint bits
        assert_eq!(pps_ids(&[0xe0],true).unwrap(),(0,0));
        assert!(pps_ids(&[0xe0],false).is_err());
        assert!(pps_ids(&[0xc0],true).is_err());
    }
    #[test]fn arbitrary_chunks_and_quota_preserve_whole_aus(){
        let raw=[IDR,P,P,IDR,P].concat();let t=token();
        for step in [1,2,3,4,5,13,4096]{
            let budget=MemoryBudget::new(2048);let mut p=Parser::new(StreamId(8),Epoch(1),budget.clone());let mut out=vec![];
            for chunk in raw.chunks(step){let mut i=0;while i<chunk.len(){
                let f=p.feed(&chunk[i..],&t).unwrap();i+=f.consumed;assert!(f.consumed>0);
                if f.packet_ready{let PullOutcome::Item(a)=p.pull(&t).unwrap()else{panic!("missing AU")};out.push(a);}
            }}
            p.finish(&t).unwrap();while let PullOutcome::Item(a)=p.pull(&t).unwrap(){out.push(a)}
            assert_eq!(out.len(),5);
            let mut offset=0;
            for (i,(a,expected)) in out.iter().zip([IDR,P,P,IDR,P]).enumerate(){
                assert_eq!(a.packet.payload().as_slice(),expected);assert_eq!(a.epoch_byte_offset,offset);
                assert_eq!((a.packet.pts(),a.packet.dts(),a.packet.duration()),(None,None,None));
                assert_eq!(a.packet.flags().key,i==0||i==3);offset+=expected.len()as u64;
            }
            drop(out);assert_eq!(budget.used(),0);p.reset(Epoch(2)).unwrap();
        }
    }
    #[test]fn rejects_incomplete_start_and_changes(){
        let t=token();assert!(inspect(P,None).is_err());assert!(inspect(&IDR[..IDR.len()-2],None).is_err());
        let first=inspect(IDR,None).unwrap().config.unwrap();let mut changed=IDR.to_vec();changed[7]=31;
        assert!(inspect(&changed,Some(&first)).is_err());
        let mut p=Parser::new(StreamId(1),Epoch(0),MemoryBudget::new(1024));p.feed(&[0,0,1],&t).unwrap();assert!(p.finish(&t).is_err());assert!(p.pull(&t).is_err());
        assert!(p.reset(Epoch(0)).is_err());assert_eq!(p.reset(Epoch(1)).unwrap(),3);
        let c=CancellationSource::new(None);c.cancel();assert!(p.feed(IDR,&c.token()).is_err());
    }
    #[test]fn pressure_and_cancellation_retain_ready_access_unit(){
        let t=token();let raw=[IDR,P].concat();let budget=MemoryBudget::new(IDR.len());
        let mut p=Parser::new(StreamId(1),Epoch(1),budget.clone());
        let first_feed=p.feed(&raw,&t).unwrap();assert!(first_feed.packet_ready);
        let PullOutcome::Item(first)=p.pull(&t).unwrap()else{panic!("missing first AU")};
        let rest=&raw[first_feed.consumed..];
        assert_eq!(p.feed(rest,&t).unwrap().consumed,rest.len());p.finish(&t).unwrap();
        assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::ResourceLimit);
        let c=CancellationSource::new(None);c.cancel();assert_eq!(p.pull(&c.token()).unwrap_err().kind,ErrorKind::Cancelled);
        drop(first);let PullOutcome::Item(next)=p.pull(&t).unwrap()else{panic!("lost AU under quota pressure")};
        assert_eq!(next.epoch_byte_offset,IDR.len()as u64);assert_eq!(next.packet.payload().as_slice(),P);
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));drop(next);assert_eq!(budget.used(),0);
    }

}
