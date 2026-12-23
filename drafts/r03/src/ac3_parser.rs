//! Byte-preserving framing of aligned, big-endian A/52 AC-3 elementary streams.
//! Full-rate bsid 8 profile only. No enhanced AC-3, decoder, CRC validation,
//! sync scanning, IEC 61937 depacketization, or inference of audible duration.
use fm_core::cancellation::CancellationToken;
use fm_core::codec::PullOutcome;
use fm_core::packet::PacketHeader;
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes,
              StreamId, TimeBase, Timestamp};
use crate::parser::Feed;

fn invalid(m:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError {MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidState,m)}


pub const MAX_AC3_FRAME_BYTES:usize=3840;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Ac3Header{
    pub sample_rate:u32,pub channels:u16,pub bitrate_kbps:u16,
    pub samples_per_frame:u16,pub frame_bytes:usize,pub acmod:u8,
    pub lfe:bool,pub bsid:u8,pub bsmod:u8,
}
impl Ac3Header {
    pub fn parse(prefix:&[u8])->Result<Self>{
        let h=prefix.get(..7).ok_or_else(||invalid("truncated AC-3 sync header"))?;
        if h[..2]!=[0x0b,0x77]{return Err(invalid("missing AC-3 sync word"));}
        let bsid=h[5]>>3;
        if bsid!=8{return Err(unsupported("only full-rate AC-3 bsid 8 is supported"));}
        let code=h[4]&63;
        let rates=[32u16,40,48,56,64,80,96,112,128,160,192,224,256,320,384,448,512,576,640];
        let bitrate_kbps=*rates.get(usize::from(code/2)).ok_or_else(||invalid("reserved AC-3 frame size code"))?;
        let k=usize::from(bitrate_kbps);
        // 1536 samples in 16-bit words: fractional 44.1 kHz sizes are
        // rounded down or up according to the low bit, never inferred.
        let (sample_rate,frame_bytes)=match h[4]>>6{
            0=>(48000,k*4),1=>(44100,2*(320*k/147+usize::from(code&1))),2=>(32000,k*6),
            _=>return Err(invalid("reserved AC-3 sample rate"))
        };
        let acmod=h[6]>>5;
        let extra=2*u8::from(acmod&1!=0 && acmod!=1)+2*u8::from(acmod&4!=0)+2*u8::from(acmod==2);
        let lfe=h[6]&(0x10>>extra)!=0;
        let channels=[2,1,2,3,3,4,4,5][usize::from(acmod)]+u16::from(lfe);
        Ok(Self{sample_rate,frame_bytes,bitrate_kbps,acmod,channels,lfe,bsid,bsmod:h[5]&7,samples_per_frame:1536})
    }
}
#[derive(Debug)]
pub struct Ac3Frame {
    pub header:Ac3Header,
    pub packet:Packet,
    /// Byte offset in the supplied raw elementary stream since new/reset,
    /// not an absolute file offset or decoder seek point.
    pub epoch_byte_offset:u64,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum State { Open, Draining, Eof, Failed }

pub struct Ac3Parser {
    stream:StreamId,
    epoch:Epoch,
    anchor:Option<i64>,
    samples:u64,
    bytes:u64,
    format:Option<(u8,u32,u8,bool)>,
    header:Option<Ac3Header>,
    staging:[u8;MAX_AC3_FRAME_BYTES],
    len:usize,
    budget:MemoryBudget,
    state:State,
}
impl Ac3Parser {
    /// Anchor is the coded PTS of the *first* sample, in ticks of the rate
    /// discovered in this epoch. None leaves the PTS/DTS unknown throughout.
    pub fn new(stream:StreamId,epoch:Epoch,anchor_ticks:Option<i64>,budget:MemoryBudget)->Self{
        Self{stream,epoch,anchor:anchor_ticks,samples:0,bytes:0,format:None,header:None,
            staging:[0;MAX_AC3_FRAME_BYTES],len:0,budget,state:State::Open}
    }
    fn ready(&self)->bool{self.header.is_some_and(|h|self.len==h.frame_bytes)}
    fn fail<T>(&mut self,error:MediaError)->Result<T>{self.state=State::Failed;Err(error)}

    /// At most one packet is retained. Feed returns the exact consumed prefix;
    /// after a ready packet, the caller retains any unconsumed suffix. Invalid
    /// framing fails the epoch *without consuming bytes from the failing call*.
    /// No implicit search for the next sync word inside payload/metadata.
    pub fn feed(&mut self,input:&[u8],token:&CancellationToken)->Result<Feed>{
        token.check()?;
        if self.state!=State::Open{return Err(state("AC-3 ingress is sealed"));}
        if self.ready(){return Ok(Feed{consumed:0,packet_ready:true});}
        if self.header.is_none() {
            if input.len()<7-self.len {
                let end=self.len+input.len();self.staging[self.len..end].copy_from_slice(input);self.len=end;
                return Ok(Feed{consumed:input.len(),packet_ready:false});
            }
            let mut prefix=[0;7];prefix[..self.len].copy_from_slice(&self.staging[..self.len]);
            prefix[self.len..].copy_from_slice(&input[..7-self.len]);
            let h=match Ac3Header::parse(&prefix){Ok(h)=>h,Err(e)=>return self.fail(e)};
            let format=(h.bsid,h.sample_rate,h.acmod,h.lfe);
            if self.format.is_some_and(|saved|saved!=format){
                return self.fail(unsupported("AC-3 version/rate/channel change requires a new epoch"));
            }
            if h.frame_bytes>self.budget.limit(){return self.fail(MediaError::new(ErrorKind::ResourceLimit,"AC-3 packet exceeds budget limit"));}
            self.format=Some(format);self.header=Some(h);
        }
        let capacity=self.header.ok_or_else(||state("AC-3 staging lacks header"))?.frame_bytes;
        let n=input.len().min(capacity-self.len);
        self.staging[self.len..self.len+n].copy_from_slice(&input[..n]);self.len+=n;
        Ok(Feed{consumed:n,packet_ready:self.len==capacity})
    }
    /// Quota pressure from outstanding packets and cancellation do not consume
    /// a ready packet. Only successful output advances byte and sample clocks.
    pub fn pull(&mut self,token:&CancellationToken)->Result<PullOutcome<Ac3Frame>>{
        token.check()?;
        match self.state{
            State::Failed=>return Err(state("AC-3 epoch failed")),
            State::Eof=>return Ok(PullOutcome::Eof),
            State::Draining if self.len==0=>{self.state=State::Eof;return Ok(PullOutcome::Eof);}
            _=>(),
        }
        if !self.ready(){return Ok(PullOutcome::NeedInput);}
        let h=self.header.ok_or_else(||state("missing AC-3 header"))?;
        let Some(next_samples)=self.samples.checked_add(u64::from(h.samples_per_frame)) else {
            return self.fail(MediaError::new(ErrorKind::Overflow,"AC-3 sample count overflow"));
        };
        let Some(next_bytes)=self.bytes.checked_add(h.frame_bytes as u64) else {
            return self.fail(MediaError::new(ErrorKind::Overflow,"AC-3 byte count overflow"));
        };
        let base=TimeBase::new(1,h.sample_rate)?;
        let pts=if let Some(origin)=self.anchor{
            let end=i128::from(origin)+i128::from(next_samples);
            if end>i128::from(i64::MAX){return self.fail(MediaError::new(ErrorKind::Overflow,"AC-3 PTS overflow"));}
            Some(Timestamp::new((i128::from(origin)+i128::from(self.samples)) as i64,base))
        }else{None};
        let payload=SharedBytes::copy_from_slice(&self.budget,&self.staging[..self.len])?;
        let packet=Packet::new(self.stream,self.epoch,payload,PacketHeader{
            pts,dts:pts,duration:Some(Timestamp::new(i64::from(h.samples_per_frame),base)),
            ..Default::default()
        },Default::default())?;
        let frame=Ac3Frame{header:h,packet,epoch_byte_offset:self.bytes};
        self.samples=next_samples;self.bytes=next_bytes;self.len=0;self.header=None;
        Ok(PullOutcome::Item(frame))
    }
    pub fn finish(&mut self,token:&CancellationToken)->Result<()>{
        token.check()?;
        if self.state!=State::Open{return Err(state("AC-3 ingress already sealed"));}
        if self.len!=0 && !self.ready(){return self.fail(invalid("truncated AC-3 header or frame at EOF"));}
        self.state=State::Draining;Ok(())
    }
    /// Discard the partial/ready packet, change the stream epoch, reset the
    /// byte origin and let the next valid header establish a new sample clock.
    pub fn reset(&mut self,epoch:Epoch,anchor_ticks:Option<i64>)->Result<usize>{
        if epoch<=self.epoch{return Err(state("AC-3 reset needs a newer epoch"));}
        let discarded=self.len;
        self.epoch=epoch;self.anchor=anchor_ticks;self.samples=0;self.bytes=0;
        self.format=None;self.header=None;self.len=0;self.state=State::Open;
        Ok(discarded)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::cancellation::CancellationSource;
    fn token()->CancellationToken {CancellationSource::new(None).token()}
    fn parser(origin:Option<i64>,budget:usize)->Ac3Parser{
        Ac3Parser::new(StreamId(3),Epoch(4),origin,MemoryBudget::new(budget))
    }
    fn frame(header:[u8;7],fill:u8)->Vec<u8>{
        let mut v=vec![fill;Ac3Header::parse(&header).unwrap().frame_bytes];
        v[..7].copy_from_slice(&header);v
    }
    fn take(p:&mut Ac3Parser,t:&CancellationToken)->Ac3Frame{
        let PullOutcome::Item(f)=p.pull(t).unwrap() else {panic!("expected complete AC-3 frame")};f
    }

    #[test]fn frame_table_layout_and_reserved_cases(){
        // A/52 table 5.18, 44.1 kHz even codes in 16-bit words.
        let words=[69,87,104,121,139,174,208,243,278,348,417,487,557,696,835,975,1114,1253,1393];
        for (i,w) in words.iter().enumerate(){for low in 0..=1{
            let h=Ac3Header::parse(&[11,119,0,0,64+2*i as u8+low,64,0]).unwrap();
            assert_eq!(h.frame_bytes,(w+usize::from(low))*2);
        }}
        for (mode,channels,mask) in [(0,2,16),(1,1,16),(2,2,4),(3,3,4),(4,3,4),(5,4,1),(6,4,4),(7,5,1)]{
            for lfe in [false,true]{
                let h=Ac3Header::parse(&[11,119,0,0,0,64,(mode<<5)|if lfe{mask}else{0}]).unwrap();
                assert_eq!((h.acmod,h.channels,h.lfe),(mode,channels+u16::from(lfe),lfe));
            }
        }
        for (code,bsid) in [(192,8),(38,8),(0,16),(0,10)]{
            assert!(Ac3Header::parse(&[11,119,0,0,code,bsid<<3,0]).is_err());
        }
    }
    #[test]fn arbitrary_chunks_and_vbr_preserve_exact_payloads_positions_and_sample_times(){
        let t=token();
        let data=[frame([11,119,0,0,64+20,64,64],0xff),frame([11,119,0,0,64+21,64,64],0x11),
                  frame([11,119,0,0,64+24,64,64],0x55)];
        let bytes=data.concat();
        for step in [1,2,3,4,5,17,100,417,1000,4096]{
            let mut p=parser(Some(-8),65536);let mut outs=Vec::new();
            for chunk in bytes.chunks(step){
                let mut x=chunk;
                while !x.is_empty(){
                    let fed=p.feed(x,&t).unwrap();assert!(fed.consumed>0);x=&x[fed.consumed..];
                    if fed.packet_ready {outs.push(take(&mut p,&t));}
                }
            }
            p.finish(&t).unwrap();assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
            assert_eq!(outs.len(),3);
            let mut offset=0;
            for (i,(f,expected)) in outs.iter().zip(&data).enumerate(){
                assert_eq!(f.packet.payload().as_slice(),expected);assert_eq!(f.epoch_byte_offset,offset);
                assert_eq!(f.packet.pts().unwrap().ticks(),-8+1536*i as i64);
                assert_eq!(f.packet.duration().unwrap().ticks(),1536);
                assert_eq!(f.packet.pts(),f.packet.dts());assert!(!f.packet.flags().key);
                offset+=expected.len() as u64;
            }
        }
    }
    #[test]fn eof_reset_format_change_and_corrupt_prefix_fail_closed(){
        let t=token();let x=frame([11,119,0,0,16,64,64],0);
        let y=frame([11,119,0,0,128+16,64,32],0xc1);
        for n in [1,2,3,4,6,200,x.len()-1] {
            let mut p=parser(None,4096);assert_eq!(p.feed(&x[..n],&t).unwrap().consumed,n);assert!(p.finish(&t).is_err());
            assert!(p.pull(&t).is_err());assert_eq!(p.reset(Epoch(5),None).unwrap(),n);
        }
        let mut p=parser(None,4096);
        assert!(p.feed(&x,&t).unwrap().packet_ready);let first=take(&mut p,&t);
        assert!(first.packet.pts().is_none());assert!(first.packet.dts().is_none());
        assert_eq!(p.feed(&y[..2],&t).unwrap().consumed,2);
        assert_eq!(p.feed(&y[2..],&t).unwrap_err().kind,ErrorKind::Unsupported);
        assert_eq!(p.reset(Epoch(4),Some(8)).unwrap_err().kind,ErrorKind::InvalidState);
        assert_eq!(p.reset(Epoch(5),Some(8)).unwrap(),2);assert!(p.feed(&y,&t).unwrap().packet_ready);p.finish(&t).unwrap();
        let next=take(&mut p,&t);assert_eq!(next.epoch_byte_offset,0);assert_eq!(next.packet.epoch(),Epoch(5));
        assert_eq!(next.packet.pts().unwrap(),Timestamp::new(8,TimeBase::new(1,32000).unwrap()));
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
    }
    #[test]fn backpressure_cancellation_budget_retry_and_timeline_overflow(){
        let t=token();let x=frame([11,119,0,0,36,64,64],0x33);let len=x.len();
        let mut p=parser(Some(0),len);
        assert!(p.feed(&x,&t).unwrap().packet_ready);let held=take(&mut p,&t);assert!(p.feed(&x,&t).unwrap().packet_ready);
        let blocked=p.feed(&x,&t).unwrap();assert_eq!((blocked.consumed,blocked.packet_ready),(0,true));
        assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::ResourceLimit);
        let src=CancellationSource::new(None);src.cancel();assert_eq!(p.pull(&src.token()).unwrap_err().kind,ErrorKind::Cancelled);
        drop(held);let next=take(&mut p,&t);assert_eq!(next.epoch_byte_offset,len as u64);
        assert_eq!(next.packet.pts().unwrap().ticks(),1536);drop(next);
        let mut p=parser(Some(i64::MAX-100),len);assert!(p.feed(&x,&t).unwrap().packet_ready);
        assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::Overflow);assert!(p.finish(&t).is_err());
        let mut small=parser(None,len-1);assert_eq!(small.feed(&x,&t).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
}
