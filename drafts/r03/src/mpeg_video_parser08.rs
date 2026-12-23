//! Byte-preserving framing of an aligned MPEG-2 video elementary stream.
//! H.262 §§6.2.2–6.2.4: progressive Main@Main, 4:2:0, fixed sequence,
//! I/P/B frame pictures, no repeats, one slice per macroblock row. No
//! entropy/macroblock validation, decoding, timestamp synthesis, resync,
//! container, user data or MPEG-1 fallback. A slice without its end cannot
//! always be distinguished from a complete slice by a framing-only parser.
use crate::parser::Feed;
use fm_core::cancellation::CancellationToken;
use fm_core::codec::PullOutcome;
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes,
              StreamId, TimeBase, Timestamp};

pub const MAX_AU_BYTES: usize = 1024 * 1024;
fn bad(s:&'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,s) }
fn unsupported(s:&'static str)->MediaError { MediaError::new(ErrorKind::Unsupported,s) }
fn limit(s:&'static str)->MediaError { MediaError::new(ErrorKind::ResourceLimit,s) }
fn state(s:&'static str)->MediaError { MediaError::new(ErrorKind::InvalidState,s) }

#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Sequence { base:[u8;8], ext:[u8;6], width:u16, height:u16, period:TimeBase }
impl Sequence {
    fn parse(base:[u8;8],ext:[u8;6])->Result<Self> {
        let w=(u16::from(base[0])<<4)|u16::from(base[1]>>4);
        let h=(u16::from(base[1]&15)<<8)|u16::from(base[2]);
        if w==0 || h==0 || !(1..=4).contains(&(base[3]>>4)) || base[6]&32==0 || ext[3]&1==0 {
            return Err(bad("MPEG-2 sequence dimensions/aspect/marker"));
        }
        let rate=base[3]&15;
        let (num,den)=match rate {1=>(1001,24000),2=>(1,24),3=>(1,25),4=>(1001,30000),5=>(1,30),
            6..=8=>return Err(unsupported("MPEG-2 high frame rate not admitted")),
            _=>return Err(bad("MPEG-2 reserved frame rate"))};
        // Prefix 1: profile_and_level_indication 0x48; progressive_sequence,
        // chroma_format=1 and zero size extensions. No frame-rate extensions.
        if ext[0]!=0x14 || ext[1]!=0x8a || ext[2]&0xe0!=0 || ext[5]!=0 || base[7]&7!=0 ||
            w>720 || h>576 {
            return Err(unsupported("requires progressive MPEG-2 Main@Main 4:2:0, no custom matrices"));
        }
        if (base[4]==0 && base[5]==0 && base[6]>>6==0 && ext[2]&31==0 && ext[3]>>1==0)
            || (base[6]&31==0 && base[7]>>3==0 && ext[4]==0) {
            return Err(bad("MPEG-2 zero rate or VBV size"));
        }
        Ok(Self{base,ext,width:w,height:h,period:TimeBase::new(num,den)?})
    }
}
#[derive(Clone,Copy,Debug)]
struct Parsed { seq:Sequence, temporal:u16, kind:u8 }
fn bits(b:&[u8],start:usize,n:usize)->Result<u32>{
    if start+n>b.len()*8 {return Err(bad("truncated MPEG-2 syntax"));}
    Ok((start..start+n).fold(0,|v,i| (v<<1)|u32::from((b[i/8]>>(7-i%8))&1)))
}
fn picture_header(b:&[u8])->Result<(u16,u8)>{
    let tr=bits(b,0,10)? as u16;
    let kind=bits(b,10,3)? as u8;
    if !(1..=3).contains(&kind){return Err(unsupported("non-I/P/B MPEG-2 picture"));}
    let mut at=29;
    for _ in 1..kind {
        if bits(b,at,4)?!=7 {return Err(unsupported("MPEG-2 legacy motion-vector syntax"));}
        at+=4;
    }
    if bits(b,at,1)?!=0{return Err(unsupported("MPEG-2 extra picture information"));}
    at+=1;
    if b.len()!=at.div_ceil(8) || bits(b,at,(8-at%8)%8)?!=0{return Err(bad("MPEG-2 picture padding"));}
    Ok((tr,kind))
}
// Only parse at a proven AU boundary, not on every partial feed.
fn inspect(bytes:&[u8],known:Option<Sequence>)->Result<Parsed> {
    let (mut seq,mut base,mut gop,mut pic,mut coding,mut row)=(known,None,false,None,false,0u16);
    let mut at=0;
    while at<bytes.len(){
        let h=bytes.get(at..at+4).ok_or(bad("truncated MPEG-2 start code"))?;
        if h[..3]!=[0,0,1]{return Err(bad("MPEG-2 input must be start-code aligned"));}
        let data=at+4;
        let end=bytes[data..].windows(3).position(|w|w==[0,0,1]).map_or(bytes.len(),|i|data+i);
        let b=&bytes[data..end];
        match h[3]{
            0xb3 if at==0 => {
                if b.len()!=8 {return Err(unsupported("noncanonical or matrix-bearing MPEG-2 sequence"));}
                base=Some(<[u8;8]>::try_from(b).map_err(|_|bad("MPEG-2 sequence length"))?);
            }
            0xb5 if base.is_some() => {
                let ext=<[u8;6]>::try_from(b).map_err(|_|bad("MPEG-2 sequence extension length"))?;
                let s=Sequence::parse(base.take().ok_or(bad("missing MPEG-2 sequence"))?,ext)?;
                if known.is_some_and(|k|k!=s){return Err(unsupported("MPEG-2 in-epoch sequence change"));}
                seq=Some(s);
            }
            0xb8 if !gop && pic.is_none() && base.is_none() && seq.is_some()=>{
                if b.len()!=4 || b[1]&8==0 || b[3]&31!=0{return Err(bad("invalid MPEG-2 GOP header"));}
                gop=true;
            }
            0x00 if pic.is_none() && base.is_none() && seq.is_some()=>{pic=Some(picture_header(b)?);}
            0xb5 if pic.is_some() && !coding=>{
                if b.len()!=5 || bits(b,0,4)?!=8 {return Err(unsupported("requires one frame picture coding extension"));}
                for i in [4,8,12,16]{if bits(b,i,4)?==0{return Err(bad("zero MPEG-2 f_code"));}}
                if bits(b,22,2)?!=3 || bits(b,24,1)?!=0 || bits(b,25,1)?!=1 ||
                    bits(b,30,1)?!=0 || bits(b,31,1)?!=1 || bits(b,32,1)?!=1 ||
                    bits(b,33,1)?!=0 || bits(b,34,6)?!=0 {
                    return Err(unsupported("requires progressive frame pictures without repeats or composite display"));
                }
                coding=true;
            }
            s @ 1..=0xaf if coding=>{
                if u16::from(s)!=row+1{return Err(unsupported("requires one slice per macroblock row"));}
                if b.len()<2 || b[0]>>3==0{return Err(bad("truncated MPEG-2 slice or zero quantiser scale"));}
                row+=1;
            }
            _=>return Err(unsupported("unsupported MPEG-2 unit or start-code order")),
        }
        at=end;
    }
    let seq=seq.ok_or(bad("missing MPEG-2 sequence extension"))?;
    let (temporal,kind)=pic.ok_or(bad("missing MPEG-2 picture"))?;
    if !coding || row!=seq.height.div_ceil(16){return Err(bad("missing MPEG-2 frame extension or slice rows"));}
    Ok(Parsed{seq,temporal,kind})
}
#[derive(Debug)]
pub struct Mpeg2AccessUnit {
    pub packet:Packet,
    pub epoch_byte_offset:u64,
    pub temporal_reference:u16,
    /// 1=I, 2=P, 3=B (coded stream order, not presentation order).
    pub picture_type:u8,
    pub width:u16,
    pub height:u16,
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
enum State { Open, Draining, Eof, Failed }
pub struct Mpeg2VideoParser{
    stream:StreamId, epoch:Epoch,budget:MemoryBudget,seq:Option<Sequence>,
    bytes:Vec<u8>, ready:Option<(usize,Parsed)>,sliced:bool,offset:u64,state:State,
}
impl Mpeg2VideoParser{
    pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{
        Self{stream,epoch,budget,seq:None,bytes:Vec::new(),ready:None,sliced:false,offset:0,state:State::Open}
    }
    fn seal(&mut self,n:usize)->Result<()>{
        match inspect(&self.bytes[..n],self.seq){
            Ok(p)=>{self.ready=Some((n,p));Ok(())}
            Err(e)=>{self.state=State::Failed;Err(e)}
        }
    }
    /// Consumes at most one AU plus four bytes of lookahead. The caller retains
    /// the unconsumed suffix. A malformed input seals the epoch until reset.
    pub fn feed(&mut self,input:&[u8],token:&CancellationToken)->Result<Feed>{
        token.check()?;
        if self.state!=State::Open{return Err(state("MPEG-2 parser ingress sealed"));}
        if self.ready.is_some(){return Ok(Feed{consumed:0,packet_ready:true});}
        let cap=MAX_AU_BYTES.min(self.budget.limit());
        for (i,&v) in input.iter().enumerate(){
            if self.bytes.len()>=cap+4{self.state=State::Failed;return Err(limit("MPEG-2 access unit exceeds cap"));}
            if self.bytes.len()==self.bytes.capacity(){
                let next=self.bytes.len().saturating_mul(2).max(64).min(cap+4);
                if self.bytes.try_reserve_exact(next-self.bytes.len()).is_err(){
                    self.state=State::Failed;return Err(limit("MPEG-2 staging allocation"));
                }
            }
            self.bytes.push(v);
            let n=self.bytes.len();
            if n==4 && self.bytes[..3]!=[0,0,1]{self.state=State::Failed;return Err(bad("MPEG-2 stream must be aligned"));}
            if n>=4 && self.bytes[n-4..n-1]==[0,0,1]{
                if self.sliced && matches!(v,0x00|0xb3|0xb8){
                    self.seal(n-4)?;
                    return Ok(Feed{consumed:i+1,packet_ready:true});
                }
                self.sliced|=(1..=0xaf).contains(&v);
            }
        }
        Ok(Feed{consumed:input.len(),packet_ready:false})
    }
    pub fn finish(&mut self,token:&CancellationToken)->Result<()>{
        token.check()?;
        if self.state!=State::Open{return Err(state("MPEG-2 parser already sealed"));}
        self.state=State::Draining;
        if !self.bytes.is_empty() && self.ready.is_none(){self.seal_tail()?;}
        Ok(())
    }
    fn seal_tail(&mut self)->Result<()>{
        if self.bytes.len()>MAX_AU_BYTES.min(self.budget.limit()){
            self.state=State::Failed;return Err(limit("MPEG-2 final access unit exceeds cap"));
        }
        self.seal(self.bytes.len())
    }
    pub fn pull(&mut self,token:&CancellationToken)->Result<PullOutcome<Mpeg2AccessUnit>>{
        token.check()?;
        match self.state{
            State::Failed=>return Err(state("MPEG-2 parser failed")),
            State::Eof=>return Ok(PullOutcome::Eof),
            State::Draining if self.ready.is_none() =>{
                if self.bytes.is_empty(){self.state=State::Eof;return Ok(PullOutcome::Eof);}
                self.seal_tail()?;
            }
            _=>{}
        }
        let Some((n,p))=self.ready else{return Ok(PullOutcome::NeedInput)};
        let Some(end)=self.offset.checked_add(n as u64) else{
            self.state=State::Failed;return Err(MediaError::new(ErrorKind::Overflow,"MPEG-2 byte offset"));
        };
        let header=PacketHeader{flags:PacketFlags{key:p.kind==1,..Default::default()},
            duration:Some(Timestamp::new(1,p.seq.period)),..Default::default()};
        let packet=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.bytes[..n])?,header,Default::default())?;
        let au=Mpeg2AccessUnit{packet,epoch_byte_offset:self.offset,temporal_reference:p.temporal,
            picture_type:p.kind,width:p.seq.width,height:p.seq.height};
        self.bytes.copy_within(n..,0);self.bytes.truncate(self.bytes.len()-n);
        self.ready=None;self.sliced=false;self.seq=Some(p.seq);self.offset=end;
        Ok(PullOutcome::Item(au))
    }
    pub fn reset(&mut self,epoch:Epoch)->Result<usize>{
        if epoch<=self.epoch{return Err(state("MPEG-2 reset needs a newer epoch"));}
        let n=self.bytes.len();self.bytes.clear();self.ready=None;self.sliced=false;self.seq=None;
        self.offset=0;self.epoch=epoch;self.state=State::Open;Ok(n)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::cancellation::CancellationSource;
    fn token()->CancellationToken{CancellationSource::new(None).token()}
    fn parser(cap:usize)->Mpeg2VideoParser{Mpeg2VideoParser::new(StreamId(3),Epoch(4),MemoryBudget::new(cap))}
    // Three 16x16 black progressive frames, encoded by the pinned FFmpeg 9.1
    // test oracle, in coded order I/P/B. No media or external runtime needed.
    fn sample()->Vec<u8>{
        let s="000001b301001013ffffe018000001b5148a00010000000001b80008004000000100000ffff8000001b58ffff341800000010113f87d294888000001000097fffb80000001b5811ff3418000000101127000000100005ffffbb8000001b58111134180000001011a58";
        s.as_bytes().chunks_exact(2).map(|p|u8::from_str_radix(std::str::from_utf8(p).unwrap(),16).unwrap()).collect()
    }
    fn take(p:&mut Mpeg2VideoParser,t:&CancellationToken)->Mpeg2AccessUnit{
        match p.pull(t).unwrap(){PullOutcome::Item(a)=>a,_=>panic!("expected AU")}
    }
    #[test]fn arbitrary_chunks_and_lookahead_preserve_ipb_stream_without_invented_timestamps(){
        let data=sample();let t=token();
        for step in [1,2,3,4,5,9,16,63,128]{
            let mut parser=parser(1024);
            let mut out=vec![];
            for chunk in data.chunks(step){let mut pos=0;while pos<chunk.len(){
                let f=parser.feed(&chunk[pos..],&t).unwrap();assert!(f.consumed>0);pos+=f.consumed;
                if f.packet_ready{out.push(take(&mut parser,&t));}
            }}
            parser.finish(&t).unwrap();out.push(take(&mut parser,&t));
            assert!(matches!(parser.pull(&t).unwrap(),PullOutcome::Eof));
            assert!(matches!(parser.pull(&t).unwrap(),PullOutcome::Eof));
            let mut n=0;assert_eq!(out.len(),3);
            for (i,frame) in out.into_iter().enumerate(){
                assert_eq!((frame.width,frame.height,frame.picture_type,frame.temporal_reference),(16,16,[1,2,3][i],[0,2,1][i]));
                let sz=frame.packet.payload().len();assert_eq!(frame.epoch_byte_offset,n as u64);
                assert_eq!(frame.packet.payload().as_slice(),&data[n..n+sz]);n+=sz;
                assert_eq!(frame.packet.flags().key,i==0);
                assert_eq!(frame.packet.duration().unwrap(),Timestamp::new(1,TimeBase::new(1,25).unwrap()));
                assert!(frame.packet.pts().is_none() && frame.packet.dts().is_none());
            }
            assert_eq!(n,data.len());
        }
    }
    #[test]fn ready_au_survives_backpressure_cancellation_and_budget_retry(){
        let data=sample();let t=token();let mut p=parser(64);
        let n=p.feed(&data,&t).unwrap().consumed;
        assert_eq!(p.feed(&data[n..],&t).unwrap().consumed,0);
        let first=take(&mut p,&t);
        let e=p.feed(&data[n..],&t).unwrap();assert!(e.packet_ready);
        let c=CancellationSource::new(None);c.cancel();assert_eq!(p.pull(&c.token()).unwrap_err().kind,ErrorKind::Cancelled);
        assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::ResourceLimit);
        drop(first);let second=take(&mut p,&t);assert_eq!(second.temporal_reference,2);
        assert!(p.reset(Epoch(4)).is_err());assert_eq!(p.reset(Epoch(5)).unwrap(),4);
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::NeedInput));
        let f=p.feed(&data,&t).unwrap();assert!(f.packet_ready);drop(second);
        assert_eq!(take(&mut p,&t).packet.epoch(),Epoch(5));
    }
    #[test]fn nonprogressive_repeat_bad_start_and_incomplete_picture_fail_closed(){
        let t=token();let original=sample();
        for (index,mask) in [(0,1),(17,8),(45,2),(46,128),(46,64),(50,1)]{
            let mut data=original.clone();data[index]^=mask;
            let mut p=parser(1024);let r=p.feed(&data,&t);
            assert!(r.is_err(),"{index}");assert!(p.pull(&t).is_err());
        }
        let mut p=parser(1024);assert_eq!(p.feed(&original[..47],&t).unwrap().consumed,47);assert!(p.finish(&t).is_err());
        let mut p=parser(16);assert_eq!(p.feed(&original,&t).unwrap_err().kind,ErrorKind::ResourceLimit);
        let mut empty=parser(0);empty.finish(&t).unwrap();assert!(matches!(empty.pull(&t).unwrap(),PullOutcome::Eof));
    }
    #[test]fn last_packet_exact_budget_and_truncated_lookahead_at_eof(){
        let data=sample();let t=token();let one=&data[..57];assert!(one.ends_with(&[0x88]));
        let mut p=parser(one.len());assert_eq!(p.feed(one,&t).unwrap().consumed,one.len());p.finish(&t).unwrap();
        assert_eq!(take(&mut p,&t).packet.payload().as_slice(),one);
        let mut p=parser(one.len());assert!(p.feed(&data[..one.len()+4],&t).unwrap().packet_ready);
        p.finish(&t).unwrap();assert_eq!(take(&mut p,&t).packet.payload().as_slice(),one);
        assert!(p.pull(&t).is_err());assert_eq!(p.reset(Epoch(5)).unwrap(),4);
    }
}
