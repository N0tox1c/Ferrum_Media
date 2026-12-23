//! E-AC-3 independent substream zero, aligned big-endian A/52 syncframe
//! framing. bsid 16, full-rate 48/44.1/32 kHz, 1/2/3/6 coded audio blocks.
//! No CRC/BAP/entropy validation, dependent substream assembly, Atmos,
//! transport dissection, sync scanning or inferred audible trim.
use crate::parser::Feed;
use fm_core::cancellation::CancellationToken;
use fm_core::codec::PullOutcome;
use fm_core::packet::PacketHeader;
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};

const MAX_FRAME:usize=4096;
const HEADER:usize=6;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn limit(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn overflow(s:&'static str)->MediaError{MediaError::new(ErrorKind::Overflow,s)}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Header {
    pub frame_bytes:usize,pub sample_rate:u32,pub channels:u16,pub acmod:u8,pub lfe:bool,
    pub blocks:u16,pub samples_per_frame:u16,
}
impl Header{
    pub fn parse(b:&[u8])->Result<Self>{
        let h=b.get(..HEADER).ok_or_else(||bad("truncated E-AC-3 sync header"))?;
        if h[..2]!=[0x0b,0x77]{return Err(bad("E-AC-3 sync word"))}
        if h[2]>>3!=0 || h[5]>>3!=16{return Err(unsupported("E-AC-3 requires independent substream 0 and bsid16"))}
        let frame_bytes=2*(1+((usize::from(h[2]&7)<<8)|usize::from(h[3])));
        // Six bytes are required for the fixed header; at least one further
        // word for coded syntax/CRC, without claiming payload validation.
        if !(8..=MAX_FRAME).contains(&frame_bytes){return Err(bad("E-AC-3 frame extent"))}
        let sample_rate=match h[4]>>6{0=>48000,1=>44100,2=>32000,_=>return Err(unsupported("E-AC-3 half-rate outside parser profile"))};
        let blocks=[1u16,2,3,6][usize::from((h[4]>>4)&3)];
        let acmod=(h[4]>>1)&7;let lfe=h[4]&1!=0;
        let channels=[2,1,2,3,3,4,4,5][usize::from(acmod)]+u16::from(lfe);
        Ok(Self{frame_bytes,sample_rate,channels,acmod,lfe,blocks,samples_per_frame:blocks*256})
    }
}
#[derive(Debug)]
pub struct AccessUnit {pub header:Header,pub packet:Packet,pub epoch_byte_offset:u64}
#[derive(Clone,Copy,PartialEq,Eq)]
enum State {Open,Draining,Eof,Failed}
pub struct Parser{
    stream:StreamId,epoch:Epoch,budget:MemoryBudget,anchor:Option<i64>,format:Option<(u32,u8,bool)>,
    header:Option<Header>,bytes:[u8;MAX_FRAME],len:usize,samples:u64,offset:u64,state:State,
}
impl Parser{
    pub fn new(stream:StreamId,epoch:Epoch,anchor:Option<i64>,budget:MemoryBudget)->Self{
        Self{stream,epoch,budget,anchor,format:None,header:None,bytes:[0;MAX_FRAME],len:0,samples:0,offset:0,state:State::Open}
    }
    fn ready(&self)->bool{self.header.is_some_and(|h|h.frame_bytes==self.len)}
    fn fail<T>(&mut self,e:MediaError)->Result<T>{self.state=State::Failed;Err(e)}
    pub fn feed(&mut self,input:&[u8],token:&CancellationToken)->Result<Feed>{
        token.check()?;
        if self.state!=State::Open{return Err(state("E-AC-3 ingress sealed"))}
        if self.ready(){return Ok(Feed{consumed:0,packet_ready:true})}
        if self.header.is_none(){
            if input.len()<HEADER-self.len{
                let end=self.len+input.len();self.bytes[self.len..end].copy_from_slice(input);self.len=end;
                return Ok(Feed{consumed:input.len(),packet_ready:false})
            }
            let mut prefix=[0;HEADER];prefix[..self.len].copy_from_slice(&self.bytes[..self.len]);
            prefix[self.len..].copy_from_slice(&input[..HEADER-self.len]);
            let h=match Header::parse(&prefix){Ok(h)=>h,Err(e)=>return self.fail(e)};
            let format=(h.sample_rate,h.acmod,h.lfe);
            if self.format.is_some_and(|x|x!=format){return self.fail(unsupported("E-AC-3 format change requires reset"))}
            if h.frame_bytes>self.budget.limit(){return self.fail(limit("E-AC-3 packet exceeds budget"))}
            self.format=Some(format);self.header=Some(h);
        }
        let h=self.header.ok_or_else(||state("E-AC-3 missing staging header"))?;
        let n=input.len().min(h.frame_bytes-self.len);self.bytes[self.len..self.len+n].copy_from_slice(&input[..n]);self.len+=n;
        Ok(Feed{consumed:n,packet_ready:self.ready()})
    }
    pub fn pull(&mut self,token:&CancellationToken)->Result<PullOutcome<AccessUnit>>{
        token.check()?;
        match self.state{
            State::Failed=>return Err(state("E-AC-3 epoch failed")),State::Eof=>return Ok(PullOutcome::Eof),
            State::Draining if self.len==0=>{self.state=State::Eof;return Ok(PullOutcome::Eof)}
            _=>{}
        }
        if !self.ready(){return Ok(PullOutcome::NeedInput)}
        let h=self.header.ok_or_else(||state("E-AC-3 missing header"))?;
        let Some(next_samples)=self.samples.checked_add(u64::from(h.samples_per_frame))else{return self.fail(overflow("E-AC-3 sample clock"))};
        let Some(next_offset)=self.offset.checked_add(h.frame_bytes as u64)else{return self.fail(overflow("E-AC-3 offset"))};
        let tb=TimeBase::new(1,h.sample_rate)?;
        let pts=if let Some(origin)=self.anchor{
            if i128::from(origin)+i128::from(next_samples)>i128::from(i64::MAX){return self.fail(overflow("E-AC-3 timestamp"))}
            Some(Timestamp::new((i128::from(origin)+i128::from(self.samples))as i64,tb))
        }else{None};
        let packet=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.bytes[..self.len])?,
            PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(i64::from(h.samples_per_frame),tb)),..Default::default()},Default::default())?;
        let result=AccessUnit{header:h,packet,epoch_byte_offset:self.offset};
        self.samples=next_samples;self.offset=next_offset;self.len=0;self.header=None;
        Ok(PullOutcome::Item(result))
    }
    pub fn finish(&mut self,token:&CancellationToken)->Result<()>{
        token.check()?;if self.state!=State::Open{return Err(state("E-AC-3 ingress already sealed"))}
        if self.len!=0&&!self.ready(){return self.fail(bad("truncated E-AC-3 syncframe at EOF"))}
        self.state=State::Draining;Ok(())
    }
    pub fn reset(&mut self,epoch:Epoch,anchor:Option<i64>)->Result<usize>{
        if epoch<=self.epoch{return Err(state("E-AC-3 reset requires newer epoch"))}
        let n=self.len;self.epoch=epoch;self.anchor=anchor;self.format=None;self.header=None;self.len=0;
        self.samples=0;self.offset=0;self.state=State::Open;Ok(n)
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::cancellation::CancellationSource;
    fn token()->CancellationToken{CancellationSource::new(None).token()}
    fn frame(rate:u8,blocks:u8,mode:u8,lfe:bool,n:usize)->Vec<u8>{
        let words=n/2-1;let mut data=vec![0x13;n];
        data[..6].copy_from_slice(&[0x0b,0x77,(words>>8)as u8,words as u8,(rate<<6)|(blocks<<4)|(mode<<1)|u8::from(lfe),16<<3]);data
    }
    #[test]fn block_clock_and_byte_preservation(){
        let t=token();
        for rate in 0..3{
            let parts=[frame(rate,0,2,false,12),frame(rate,1,2,false,18),frame(rate,2,2,false,30),frame(rate,3,2,false,40)];
            let raw=parts.concat();
            for chunk in [1,2,5,6,9,4096]{
                let mut p=Parser::new(StreamId(3),Epoch(1),Some(-7),MemoryBudget::new(4096));let mut off=0;let mut pts=-7;let mut seen=0;
                for data in raw.chunks(chunk){let mut pos=0;while pos<data.len(){
                    let f=p.feed(&data[pos..],&t).unwrap();assert!(f.consumed>0);pos+=f.consumed;
                    if f.packet_ready{let PullOutcome::Item(a)=p.pull(&t).unwrap()else{panic!("missing frame")};
                        assert_eq!(a.packet.payload().as_slice(),parts[seen]);assert_eq!(a.epoch_byte_offset,off);
                        assert_eq!(a.packet.pts().unwrap().ticks(),pts);assert_eq!(a.packet.pts(),a.packet.dts());
                        assert_eq!(a.header.blocks,[1,2,3,6][seen]);assert_eq!(a.packet.duration().unwrap().ticks(),i64::from(a.header.blocks)*256);
                        pts+=i64::from(a.header.samples_per_frame);off+=a.header.frame_bytes as u64;seen+=1;
                    }
                }}
                p.finish(&t).unwrap();assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));assert_eq!(seen,4);
            }
        }
    }
    #[test]fn header_mode_bounds_and_strict_epoch(){
        let t=token();for mode in 0..8{let h=Header::parse(&frame(0,3,mode,true,4096)).unwrap();
            assert_eq!(h.channels,[2,1,2,3,3,4,4,5][mode as usize]+1);assert_eq!(h.frame_bytes,4096);}
        assert!(Header::parse(&frame(3,3,2,false,12)).is_err());
        let mut dependent=frame(0,3,2,false,12);dependent[2]|=0x40;assert!(Header::parse(&dependent).is_err());
        let mut p=Parser::new(StreamId(1),Epoch(1),None,MemoryBudget::new(4096));
        let f=frame(0,3,2,false,12);p.feed(&f,&t).unwrap();let PullOutcome::Item(a)=p.pull(&t).unwrap()else{panic!("no frame")};assert_eq!(a.packet.pts(),None);
        assert!(p.feed(&frame(1,3,2,false,12),&t).is_err());assert!(p.pull(&t).is_err());assert!(p.reset(Epoch(1),None).is_err());
        p.reset(Epoch(2),Some(9)).unwrap();p.feed(&f[..5],&t).unwrap();assert!(p.finish(&t).is_err());
    }
    #[test]fn pressure_and_cancellation_retain_packet(){
        let t=token();let f=frame(0,3,1,false,32);let budget=MemoryBudget::new(32);
        let mut p=Parser::new(StreamId(1),Epoch(1),Some(7),budget.clone());assert!(p.feed(&f,&t).unwrap().packet_ready);
        let PullOutcome::Item(a)=p.pull(&t).unwrap()else{panic!("no frame")};assert!(p.feed(&f,&t).unwrap().packet_ready);
        assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::ResourceLimit);
        let c=CancellationSource::new(None);c.cancel();assert_eq!(p.pull(&c.token()).unwrap_err().kind,ErrorKind::Cancelled);
        drop(a);p.finish(&t).unwrap();let PullOutcome::Item(a)=p.pull(&t).unwrap()else{panic!("lost packet")};
        assert_eq!(a.packet.pts().unwrap().ticks(),1543);assert_eq!(a.epoch_byte_offset,32);
    }
}
