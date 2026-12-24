//! Byte-preserving, byte-aligned MPEG-4 Part 2 elementary stream framing.
//! Rectangular progressive VOL and I/P/B VOP headers only; no entropy,
//! resynchronisation, GMC/S-VOP decoding or container/timestamp inference.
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
struct Bits<'a>{d:&'a[u8],i:usize}
impl Bits<'_>{
    fn get(&mut self,n:usize)->Result<u32>{
        if self.i+n>self.d.len()*8{return Err(bad("truncated MPEG4 header"));}
        let mut v=0;for _ in 0..n{v=(v<<1)|u32::from((self.d[self.i/8]>>(7-self.i%8))&1);self.i+=1;}Ok(v)
    }
    fn marker(&mut self)->Result<()>{if self.get(1)?!=1{return Err(bad("MPEG4 marker bit"));}Ok(())}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Vol{w:u16,h:u16,res:u16,fixed:Option<u16>,id:u8,object_type:u8,ver:u8,raw:[u8;256],raw_len:u16}
fn increment_bits(res:u32)->usize{(32-(res-1).leading_zeros()).max(1) as usize}
fn vol(d:&[u8],id:u8)->Result<Vol>{
    if d.len()>256{return Err(limit("MPEG4 VOL header cap"));}
    let mut raw=[0;256];raw[..d.len()].copy_from_slice(d);
    let mut b=Bits{d,i:0};
    b.get(1)?;let object_type=b.get(8)? as u8;
    if !matches!(object_type,1|17){return Err(uns("MPEG4 object type"));}
    let ver=if b.get(1)?!=0{let v=b.get(4)?;b.get(3)?;v}else{1};
    if !matches!(ver,1|2|5){return Err(uns("MPEG4 VOL verid"));}
    let aspect=b.get(4)?;
    if aspect==15 {if b.get(8)?==0 || b.get(8)?==0{return Err(bad("MPEG4 extended PAR"));}}
    else if !(1..=5).contains(&aspect){return Err(uns("MPEG4 aspect code"));}
    if b.get(1)?!=0{
        if b.get(2)?!=1{return Err(uns("MPEG4 non-420 VOL"));}
        b.get(1)?; // low_delay
        if b.get(1)?!=0{ // vbv_parameters
            b.get(15)?;b.marker()?;b.get(15)?;b.marker()?;
            b.get(15)?;b.marker()?;b.get(3)?;b.get(11)?;b.marker()?;b.get(15)?;b.marker()?;
        }
    }
    if b.get(2)?!=0{return Err(uns("MPEG4 nonrectangular VOL"));}
    b.marker()?;let res=b.get(16)?;
    if res==0{return Err(bad("MPEG4 zero resolution"));}
    b.marker()?;
    let fixed=if b.get(1)?!=0{
        let t=b.get(increment_bits(res))?;
        if t==0||t>=res{return Err(bad("MPEG4 fixed VOP increment"));}
        Some(t as u16)
    }else{None};
    b.marker()?;let w=b.get(13)? as u16;b.marker()?;let h=b.get(13)? as u16;b.marker()?;
    if !(1..=4096).contains(&w)||!(1..=4096).contains(&h){return Err(uns("MPEG4 dimensions outside parser bound"));}
    if b.get(1)?!=0{return Err(uns("MPEG4 interlaced VOL"));}
    if b.get(1)?!=1{return Err(uns("MPEG4 OBMC"));}
    // sprite_enable (one bit in version 1, two otherwise).
    if b.get(if ver==1{1}else{2})?!=0{return Err(uns("MPEG4 sprite/GMC"));}
    Ok(Vol{w,h,res:res as u16,fixed,id,object_type,ver:ver as u8,raw,raw_len:d.len() as u16})
}
#[derive(Clone,Copy,Debug)]
struct Parsed{vol:Vol,kind:u8,base:u16,increment:u16,coded:bool}
fn vop(d:&[u8],vol:Vol)->Result<Parsed>{
    let mut b=Bits{d,i:0};let kind=b.get(2)? as u8;
    if kind>2{return Err(uns("MPEG4 S-VOP"));}
    let mut base=0u16;
    while b.get(1)?!=0{base=base.checked_add(1).ok_or_else(||limit("MPEG4 modulo time"))?;if base>1024{return Err(limit("MPEG4 modulo time bound"));}}
    b.marker()?;let increment=b.get(increment_bits(u32::from(vol.res)))? as u16;
    if increment>=vol.res{return Err(bad("MPEG4 VOP increment"));}
    b.marker()?;let coded=b.get(1)?!=0;
    if coded&&b.i>=d.len()*8{return Err(bad("MPEG4 VOP lacks payload"));}
    Ok(Parsed{vol,kind,base,increment,coded})
}
fn prefix(code:u8)->bool{matches!(code,0x00..=0x2f|0xb0|0xb2|0xb3|0xb5|0xb6)}
fn inspect(bytes:&[u8],known:Option<Vol>)->Result<Parsed>{
    let mut config=known;let mut parsed=None;let mut seen_vol=false;let mut end_seq=false;let mut units=0;
    let mut at=0;
    while at<bytes.len(){
        units+=1;if units>1024{return Err(limit("MPEG4 unit count"));}
        let code=bytes.get(at..at+4).ok_or_else(||bad("MPEG4 truncated prefix"))?;
        if code[..3]!=[0,0,1]||end_seq{return Err(bad("MPEG4 prefix alignment/order"));}
        let start=at+4;let end=bytes[start..].windows(3).position(|w|w==[0,0,1]).map_or(bytes.len(),|i|start+i);
        let d=&bytes[start..end];
        match code[3]{
            k @ 0x20..=0x2f if parsed.is_none()&&!seen_vol=>{
                let v=vol(d,k&15)?;
                if known.is_some_and(|x|x!=v){return Err(uns("MPEG4 in-epoch VOL change"));}
                config=Some(v);seen_vol=true;
            }
            0xb6 if parsed.is_none()=>{parsed=Some(vop(d,config.ok_or_else(||bad("missing MPEG4 VOL"))?)?);}
            // VOS profile byte can be followed by the byte-aligned
            // next_start_code() stuffing pattern 0 followed by seven 1s.
            0xb0 if parsed.is_none()&&(d.len()==1||(d.len()==2&&d[1]==0x7f))=>{}
            0x00..=0x1f if parsed.is_none()&&d.is_empty()=>{}
            0xb5 if parsed.is_none()&&!d.is_empty()=>{}
            0xb2 if parsed.is_none()=>{}
            0xb3 if parsed.is_none()&&d.len()>=3=>{}
            0xb1 if parsed.is_some()&&d.is_empty()=>{end_seq=true;}
            _=>return Err(uns("MPEG4 unsupported start code or ordering")),
        }
        at=end;
    }
    parsed.ok_or_else(||bad("missing MPEG4 VOP"))
}
/// Independent coded intra picture preflight: one in-band VOL and
/// one coded I-VOP, no concatenated access units. Entropy is decoder-owned.
pub(crate) fn single_intra_geometry(bytes:&[u8])->Result<(u16,u16)>{
    let p=inspect(bytes,None)?;
    if p.kind!=0||!p.coded{return Err(uns("requires a coded MPEG4 I-VOP"));}
    Ok((p.vol.w,p.vol.h))
}
/// Retain immutable VOL for the restricted I/P decoder. A VOP without
/// in-band VOL is accepted only after the first validated I-VOP.
#[derive(Clone,Copy,Default)]
pub(crate) struct IpHeader(Option<Vol>);
impl IpHeader {
    pub(crate) fn picture(&mut self,bytes:&[u8])->Result<(u16,u16,bool)> {
        let p=inspect(bytes,self.0)?;
        if p.kind>1||!p.coded||p.vol.res!=25||p.vol.fixed.is_some_and(|v|v!=1)||
           p.vol.object_type!=1||p.vol.ver!=1||self.0.is_none()&&p.kind!=0{
            return Err(uns("requires progressive simple MPEG4 I/P, 25Hz"));
        }
        self.0=Some(p.vol);
        Ok((p.vol.w,p.vol.h,p.kind==0))
    }
}
#[derive(Debug)]
pub struct AccessUnit{
    pub packet:Packet,pub epoch_byte_offset:u64,
    pub width:u16,pub height:u16,pub time_increment_resolution:u16,
    /// 0=I, 1=P, 2=B. Coded order, not presentation order.
    pub picture_type:u8,pub modulo_time_base:u16,pub vop_time_increment:u16,pub vop_coded:bool,
}
#[derive(Clone,Copy,PartialEq,Eq)]
enum State{Open,Draining,Eof,Failed}
pub struct Parser{
    stream:StreamId,epoch:Epoch,budget:MemoryBudget,bytes:Vec<u8>,ready:Option<(usize,Parsed)>,
    config:Option<Vol>,seen_vop:bool,offset:u64,state:State,
}
impl Parser{
    pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{
        Self{stream,epoch,budget,bytes:Vec::new(),ready:None,config:None,seen_vop:false,offset:0,state:State::Open}
    }
    fn seal(&mut self,n:usize)->Result<()>{
        if n>CAP.min(self.budget.limit()){self.state=State::Failed;return Err(limit("MPEG4 AU exceeds cap"));}
        match inspect(&self.bytes[..n],self.config){
            Ok(p)=>{self.ready=Some((n,p));Ok(())},Err(e)=>{self.state=State::Failed;Err(e)}
        }
    }
    pub fn feed(&mut self,input:&[u8],token:&CancellationToken)->Result<Feed>{
        token.check()?;
        if self.state!=State::Open{return Err(state("MPEG4 parser ingress sealed"));}
        if self.ready.is_some(){return Ok(Feed{consumed:0,packet_ready:true});}
        let cap=CAP.min(self.budget.limit());
        for (i,&v) in input.iter().enumerate(){
            if self.bytes.len()>=cap+4{self.state=State::Failed;return Err(limit("MPEG4 AU staging cap"));}
            if self.bytes.len()==self.bytes.capacity(){
                let next=self.bytes.len().saturating_mul(2).max(64).min(cap+4);
                if self.bytes.try_reserve_exact(next-self.bytes.len()).is_err(){self.state=State::Failed;return Err(limit("MPEG4 staging allocation"));}
            }
            self.bytes.push(v);let n=self.bytes.len();
            if n==4&&self.bytes[..3]!=[0,0,1]{self.state=State::Failed;return Err(bad("MPEG4 input not aligned"));}
            if n>=4&&self.bytes[n-4..n-1]==[0,0,1]{
                if self.seen_vop&&prefix(v){self.seal(n-4)?;return Ok(Feed{consumed:i+1,packet_ready:true});}
                self.seen_vop|=v==0xb6;
            }
        }
        Ok(Feed{consumed:input.len(),packet_ready:false})
    }
    pub fn finish(&mut self,token:&CancellationToken)->Result<()>{
        token.check()?;if self.state!=State::Open{return Err(state("MPEG4 parser already sealed"));}
        self.state=State::Draining;if self.ready.is_none()&&!self.bytes.is_empty(){self.seal(self.bytes.len())?;}Ok(())
    }
    pub fn pull(&mut self,token:&CancellationToken)->Result<PullOutcome<AccessUnit>>{
        token.check()?;
        match self.state{
            State::Failed=>return Err(state("MPEG4 parser failed")),
            State::Eof=>return Ok(PullOutcome::Eof),
            State::Draining if self.ready.is_none()=>{
                if self.bytes.is_empty(){self.state=State::Eof;return Ok(PullOutcome::Eof);}self.seal(self.bytes.len())?;
            }
            _=>{}
        }
        let Some((n,p))=self.ready else{return Ok(PullOutcome::NeedInput)};
        let end=self.offset.checked_add(n as u64).ok_or_else(||MediaError::new(ErrorKind::Overflow,"MPEG4 AU offset"))?;
        let packet=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.bytes[..n])?,PacketHeader{
            flags:PacketFlags{key:p.kind==0&&p.coded,..Default::default()},..Default::default()},Default::default())?;
        let au=AccessUnit{packet,epoch_byte_offset:self.offset,width:p.vol.w,height:p.vol.h,time_increment_resolution:p.vol.res,
            picture_type:p.kind,modulo_time_base:p.base,vop_time_increment:p.increment,vop_coded:p.coded};
        self.bytes.copy_within(n..,0);self.bytes.truncate(self.bytes.len()-n);
        self.seen_vop=self.bytes.get(..4)==Some(&[0,0,1,0xb6]);
        self.ready=None;self.config=Some(p.vol);self.offset=end;
        Ok(PullOutcome::Item(au))
    }
    pub fn reset(&mut self,next:Epoch)->Result<usize>{
        if next<=self.epoch{return Err(state("MPEG4 reset requires newer epoch"));}
        let count=self.bytes.len();self.bytes.clear();self.ready=None;self.config=None;self.seen_vop=false;self.offset=0;self.epoch=next;self.state=State::Open;Ok(count)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::cancellation::CancellationSource;
    fn token()->CancellationToken{CancellationSource::new(None).token()}
    fn anchor()->Vec<u8>{
        // Header excerpt, not a decodable picture: framing parser intentionally
        // does not inspect entropy after validated VOP header.
        vec![0,0,1,0x20,0x08,0xd4,0x8d,0x08,0x00,0xcd,0x02,0x04,0x06,0x14,0x10,0x3f,
            0,0,1,0xb6,0x10,0x60,0x4d,0x82]
    }
    #[test]fn vos_next_start_code_stuffing_is_exact(){
        let a=anchor();let mut d=vec![0,0,1,0xb0,0x03,0x7f];d.extend(a);
        assert!(inspect(&d,None).is_ok());
        d[5]=0xff;assert!(inspect(&d,None).is_err());
    }
    #[test]fn rectangular_vol_and_coded_order_headers(){
        let a=anchor();let p=inspect(&a,None).unwrap();
        assert_eq!((p.vol.w,p.vol.h,p.vol.res,p.kind,p.coded),(64,48,25,0,true));
        let p2=inspect(&[0,0,1,0xb6,0x51,0xf0,0x22],Some(p.vol)).unwrap();
        assert_eq!((p2.kind,p2.increment,p2.coded),(1,3,true));
        assert!(inspect(&[0,0,1,0xb6,0x51,0xf0,0x22],None).is_err());
    }
    #[test]fn backpressure_budget_cancel_eof_and_reset(){
        let mut a=anchor();let n=a.len();let next=[0,0,1,0xb6,0x51,0xf0,0x22];a.extend(next);
        let t=token();let mut p=Parser::new(StreamId(3),Epoch(4),MemoryBudget::new(n));
        let r=p.feed(&a,&t).unwrap();assert_eq!(r.consumed,n+4);assert!(r.packet_ready);
        assert_eq!(p.feed(&a[r.consumed..],&t).unwrap().consumed,0);
        let PullOutcome::Item(first)=p.pull(&t).unwrap()else{panic!()};
        assert_eq!(first.packet.payload().as_slice(),&a[..n]);assert!(first.packet.flags().key);
        p.feed(&a[r.consumed..],&t).unwrap();p.finish(&t).unwrap();
        let c=CancellationSource::new(None);c.cancel();assert_eq!(p.pull(&c.token()).unwrap_err().kind,ErrorKind::Cancelled);
        assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::ResourceLimit);
        drop(first);let PullOutcome::Item(second)=p.pull(&t).unwrap()else{panic!()};
        assert_eq!(second.epoch_byte_offset,n as u64);assert_eq!(second.packet.payload().as_slice(),next);
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));assert!(p.reset(Epoch(4)).is_err());
        assert_eq!(p.reset(Epoch(5)).unwrap(),0);assert!(matches!(p.pull(&t).unwrap(),PullOutcome::NeedInput));
    }
    #[test]fn malformed_or_oversized_is_terminal(){
        let t=token();for data in [vec![0,1,1,0xb6],vec![0,0,1,0xb6,0x10],anchor()[..17].to_vec()]{
            let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(1024));
            if p.feed(&data,&t).is_ok(){assert!(p.finish(&t).is_err());}assert!(p.pull(&t).is_err());
        }
        let mut p=Parser::new(StreamId(0),Epoch(0),MemoryBudget::new(8));
        assert_eq!(p.feed(&anchor(),&t).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
}
