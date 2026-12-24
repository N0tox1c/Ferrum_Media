//! Aligned DTS core BE16 framing. No LE/14-bit, HD/substreams or IEC carriers.
//! Normal 512-sample frame headers with no CRC or extension audio.
//! No payload syntax/CRC validation or decoder. Preserves exact packet bytes.
use fm_core::cancellation::CancellationToken;
use fm_core::codec::PullOutcome;
use fm_core::packet::PacketHeader;
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes,
              StreamId, TimeBase, Timestamp};
use crate::parser::Feed;

fn invalid(m:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError {MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidState,m)}


pub const MAX_DTS_FRAME_BYTES:usize=16_384;
const HEADER:usize=12;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct DtsHeader{
    pub sample_rate:u32,pub channels:u16,pub samples_per_frame:u16,
    pub frame_bytes:usize,pub mode:u8,pub lfe:u8,
}
impl DtsHeader {
    pub fn parse(prefix:&[u8])->Result<Self>{
        let h=prefix.get(..HEADER).ok_or_else(||invalid("truncated DTS core header"))?;
        if h[..4]!=[0x7f,0xfe,0x80,0x01]{return Err(unsupported("expected aligned BE16 DTS core sync"))}
        let mut p=32usize;
        let mut get=|n:usize| {let mut v=0u32;for _ in 0..n {v=(v<<1)|u32::from((h[p/8]>>(7-p%8))&1);p+=1;}v};
        if get(1)!=1||get(5)!=31||get(1)!=0{return Err(unsupported("DTS requires normal frame, 32-sample deficit field and no CRC"))}
        let samples_per_frame=(get(7)+1)*32;
        if samples_per_frame!=512{return Err(unsupported("DTS normal duration outside profile"))}
        let frame_bytes=get(14) as usize+1;
        if !(96..=MAX_DTS_FRAME_BYTES).contains(&frame_bytes)||frame_bytes%4!=0{return Err(invalid("DTS invalid aligned core frame byte count"))}
        let mode=get(6) as u8;
        let core_channels=match mode{0=>1,2=>2,8=>4,9=>5,_=>return Err(unsupported("DTS channel arrangement outside profile"))};
        let sample_rate=match get(4){1=>8000,2=>16000,3=>32000,6=>11025,7=>22050,8=>44100,11=>12000,12=>24000,13=>48000,_=>return Err(unsupported("DTS core sample rate outside profile"))};
        if get(5)>=29{return Err(unsupported("DTS open/variable/lossless bitrate code outside profile"))}
        let _flags=get(5);
        let _extension_descriptor=get(3);
        if get(1)!=0{return Err(unsupported("DTS extension audio outside core profile"))}
        let _sync_subsubs=get(1);
        let lfe=get(2) as u8;
        if lfe==3||lfe!=0&&mode!=9{return Err(unsupported("DTS LFE mode outside profile"))}
        Ok(Self{sample_rate,channels:core_channels+u16::from(lfe!=0),samples_per_frame:samples_per_frame as u16,frame_bytes,mode,lfe})
    }
}
#[derive(Debug)]
pub struct DtsFrame {
    pub header:DtsHeader,
    pub packet:Packet,
    /// Byte offset in the supplied raw elementary stream since new/reset,
    /// not an absolute file offset or decoder seek point.
    pub epoch_byte_offset:u64,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum State { Open, Draining, Eof, Failed }

pub struct DtsParser {
    stream:StreamId,
    epoch:Epoch,
    anchor:Option<i64>,
    samples:u64,
    bytes:u64,
    format:Option<(u32,u8,u8)>,
    header:Option<DtsHeader>,
    staging:[u8;MAX_DTS_FRAME_BYTES],
    len:usize,
    budget:MemoryBudget,
    state:State,
}
impl DtsParser {
    /// Anchor is the coded PTS of the *first* sample, in ticks of the rate
    /// discovered in this epoch. None leaves the PTS/DTS unknown throughout.
    pub fn new(stream:StreamId,epoch:Epoch,anchor_ticks:Option<i64>,budget:MemoryBudget)->Self{
        Self{stream,epoch,anchor:anchor_ticks,samples:0,bytes:0,format:None,header:None,
            staging:[0;MAX_DTS_FRAME_BYTES],len:0,budget,state:State::Open}
    }
    fn ready(&self)->bool{self.header.is_some_and(|h|self.len==h.frame_bytes)}
    fn fail<T>(&mut self,error:MediaError)->Result<T>{self.state=State::Failed;Err(error)}

    /// At most one packet is retained. Feed returns the exact consumed prefix;
    /// after a ready packet, the caller retains any unconsumed suffix. Invalid
    /// framing fails the epoch *without consuming bytes from the failing call*.
    /// No implicit search for the next sync word inside payload/metadata.
    pub fn feed(&mut self,input:&[u8],token:&CancellationToken)->Result<Feed>{
        token.check()?;
        if self.state!=State::Open{return Err(state("DTS core ingress is sealed"));}
        if self.ready(){return Ok(Feed{consumed:0,packet_ready:true});}
        if self.header.is_none() {
            if input.len()<HEADER-self.len {
                let end=self.len+input.len();self.staging[self.len..end].copy_from_slice(input);self.len=end;
                return Ok(Feed{consumed:input.len(),packet_ready:false});
            }
            let mut prefix=[0;HEADER];prefix[..self.len].copy_from_slice(&self.staging[..self.len]);
            prefix[self.len..].copy_from_slice(&input[..HEADER-self.len]);
            let h=match DtsHeader::parse(&prefix){Ok(h)=>h,Err(e)=>return self.fail(e)};
            let format=(h.sample_rate,h.mode,h.lfe);
            if self.format.is_some_and(|saved|saved!=format){
                return self.fail(unsupported("DTS core version/rate/channel change requires a new epoch"));
            }
            if h.frame_bytes>self.budget.limit(){return self.fail(MediaError::new(ErrorKind::ResourceLimit,"DTS core packet exceeds budget limit"));}
            self.format=Some(format);self.header=Some(h);
        }
        let capacity=self.header.ok_or_else(||state("DTS core staging lacks header"))?.frame_bytes;
        let n=input.len().min(capacity-self.len);
        self.staging[self.len..self.len+n].copy_from_slice(&input[..n]);self.len+=n;
        Ok(Feed{consumed:n,packet_ready:self.len==capacity})
    }
    /// Quota pressure from outstanding packets and cancellation do not consume
    /// a ready packet. Only successful output advances byte and sample clocks.
    pub fn pull(&mut self,token:&CancellationToken)->Result<PullOutcome<DtsFrame>>{
        token.check()?;
        match self.state{
            State::Failed=>return Err(state("DTS core epoch failed")),
            State::Eof=>return Ok(PullOutcome::Eof),
            State::Draining if self.len==0=>{self.state=State::Eof;return Ok(PullOutcome::Eof);}
            _=>(),
        }
        if !self.ready(){return Ok(PullOutcome::NeedInput);}
        let h=self.header.ok_or_else(||state("missing DTS core header"))?;
        let Some(next_samples)=self.samples.checked_add(u64::from(h.samples_per_frame)) else {
            return self.fail(MediaError::new(ErrorKind::Overflow,"DTS core sample count overflow"));
        };
        let Some(next_bytes)=self.bytes.checked_add(h.frame_bytes as u64) else {
            return self.fail(MediaError::new(ErrorKind::Overflow,"DTS core byte count overflow"));
        };
        let base=TimeBase::new(1,h.sample_rate)?;
        let pts=if let Some(origin)=self.anchor{
            let end=i128::from(origin)+i128::from(next_samples);
            if end>i128::from(i64::MAX){return self.fail(MediaError::new(ErrorKind::Overflow,"DTS core PTS overflow"));}
            Some(Timestamp::new((i128::from(origin)+i128::from(self.samples)) as i64,base))
        }else{None};
        let payload=SharedBytes::copy_from_slice(&self.budget,&self.staging[..self.len])?;
        let packet=Packet::new(self.stream,self.epoch,payload,PacketHeader{
            pts,dts:pts,duration:Some(Timestamp::new(i64::from(h.samples_per_frame),base)),
            ..Default::default()
        },Default::default())?;
        let frame=DtsFrame{header:h,packet,epoch_byte_offset:self.bytes};
        self.samples=next_samples;self.bytes=next_bytes;self.len=0;self.header=None;
        Ok(PullOutcome::Item(frame))
    }
    pub fn finish(&mut self,token:&CancellationToken)->Result<()>{
        token.check()?;
        if self.state!=State::Open{return Err(state("DTS core ingress already sealed"));}
        if self.len!=0 && !self.ready(){return self.fail(invalid("truncated DTS core header or frame at EOF"));}
        self.state=State::Draining;Ok(())
    }
    /// Discard the partial/ready packet, change the stream epoch, reset the
    /// byte origin and let the next valid header establish a new sample clock.
    pub fn reset(&mut self,epoch:Epoch,anchor_ticks:Option<i64>)->Result<usize>{
        if epoch<=self.epoch{return Err(state("DTS core reset needs a newer epoch"));}
        let discarded=self.len;
        self.epoch=epoch;self.anchor=anchor_ticks;self.samples=0;self.bytes=0;
        self.format=None;self.header=None;self.len=0;self.state=State::Open;
        Ok(discarded)
    }
}


/// Binary diagnostic records: offset u64, size/rate u32, channels/samples u16,
/// PTS i64, followed by exact packet payload. No CLI container support.
pub fn fixture(input:&[u8],chunk:usize)->Result<Vec<u8>> {
    if input.is_empty()||!(1..=65536).contains(&chunk){return Err(invalid("DTS fixture extent"))}
    let token=fm_core::cancellation::CancellationSource::new(None).token();
    let mut parser=crate::parser::ParserCatalog::new()?.open_dts("dca",StreamId(0),Epoch(0),Some(0),MemoryBudget::new(MAX_DTS_FRAME_BYTES))?;
    let mut out=Vec::new();let mut pos=0;
    while pos<input.len(){
        let end=(pos+chunk).min(input.len());
        let fed=parser.feed(&input[pos..end],&token)?;pos+=fed.consumed;
        match parser.pull(&token)? {
            PullOutcome::Item(frame)=>{
                let h=frame.header;let pkt=frame.packet;
                if pkt.duration()!=Some(Timestamp::new(i64::from(h.samples_per_frame),TimeBase::new(1,h.sample_rate)?)){return Err(state("DTS duration mismatch"))}
                out.extend_from_slice(&frame.epoch_byte_offset.to_be_bytes());
                out.extend_from_slice(&(h.frame_bytes as u32).to_be_bytes());
                out.extend_from_slice(&h.sample_rate.to_be_bytes());
                out.extend_from_slice(&h.channels.to_be_bytes());
                out.extend_from_slice(&h.samples_per_frame.to_be_bytes());
                out.extend_from_slice(&pkt.pts().ok_or_else(||state("DTS missing PTS"))?.ticks().to_be_bytes());
                out.extend_from_slice(pkt.payload().as_slice());
            }
            PullOutcome::NeedInput if fed.consumed>0=>{},
            _=>return Err(state("DTS fixture no progress"))
        }
    }
    parser.finish(&token)?;
    if !matches!(parser.pull(&token)?,PullOutcome::Eof){return Err(state("DTS fixture missing EOF"))}
    Ok(out)
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::cancellation::CancellationSource;
    fn frame()->Vec<u8>{
        let mut b=vec![0;1024];b[..12].copy_from_slice(&[0x7f,0xfe,0x80,0x01,0xfc,0x3c,0x3f,0xf0,0xb5,0xe0,0x01,0x38]);b
    }
    #[test]fn headers_chunks_and_rejections(){
        let b=frame();let h=DtsHeader::parse(&b).unwrap();
        assert_eq!((h.frame_bytes,h.sample_rate,h.samples_per_frame,h.channels),(1024,48000,512,2));
        let input=[b.clone(),b.clone()].concat();let reference=fixture(&input,2048).unwrap();
        for n in [1,2,7,12,17,255,1024]{assert_eq!(fixture(&input,n).unwrap(),reference)}
        for n in [1,11,12,1023]{assert!(fixture(&b[..n],12).is_err())}
        let mut bad=b.clone();bad[0]=0xfe;assert!(fixture(&bad,8).is_err());
        let mut bad=b.clone();bad[10]|=0x10;assert!(fixture(&bad,8).is_err());
    }
    #[test]fn discontinuity_cancel_overflow_and_reset(){
        let t=CancellationSource::new(None).token();let b=frame();
        let mut p=DtsParser::new(StreamId(3),Epoch(4),Some(0),MemoryBudget::new(2048));
        p.feed(&b,&t).unwrap();assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Item(_)));
        let mut other=b.clone();other[8]=(other[8]&0xc3)|0x20; // rate code 8: 44100
        assert!(p.feed(&other[..4],&t).is_ok());
        assert_eq!(p.feed(&other[4..],&t).unwrap_err().kind,ErrorKind::Unsupported);
        assert!(p.pull(&t).is_err());assert_eq!(p.reset(Epoch(5),Some(i64::MAX-100)).unwrap(),4);
        p.feed(&b,&t).unwrap();
        let dead=CancellationSource::new(None);dead.cancel();
        assert_eq!(p.pull(&dead.token()).unwrap_err().kind,ErrorKind::Cancelled);
        assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::Overflow);
        assert!(p.finish(&t).is_err());
    }
    #[test]fn quota_retry_clock_and_epoch(){
        let t=CancellationSource::new(None).token();let b=frame();
        let mut p=DtsParser::new(StreamId(3),Epoch(4),Some(-17),MemoryBudget::new(1024));
        assert!(p.feed(&b,&t).unwrap().packet_ready);
        let PullOutcome::Item(first)=p.pull(&t).unwrap() else{panic!("missing frame")};
        assert_eq!(first.packet.pts().unwrap().ticks(),-17);assert_eq!(first.packet.payload().as_slice(),b);
        assert!(p.feed(&b,&t).unwrap().packet_ready);
        assert_eq!(p.feed(&b,&t).unwrap().consumed,0);
        assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::ResourceLimit);
        drop(first);
        let PullOutcome::Item(second)=p.pull(&t).unwrap() else{panic!("missing frame")};
        assert_eq!(second.packet.pts().unwrap().ticks(),495);assert_eq!(second.epoch_byte_offset,1024);
        drop(second);
        assert_eq!(p.reset(Epoch(5),None).unwrap(),0);
        p.feed(&b,&t).unwrap();p.finish(&t).unwrap();
        let PullOutcome::Item(third)=p.pull(&t).unwrap()else{panic!("missing frame")};
        assert_eq!(third.packet.pts(),None);assert_eq!(third.epoch_byte_offset,0);
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
    }
}
