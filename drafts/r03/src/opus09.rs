//! Raw single-frame CELT fullband Opus packets (RFC 6716), mapping family 0,
//! 48 kHz mono (2.5/5/10/20 ms) or stereo (2.5/5 ms); output F32LE interleaved.
//! No container gain, pre-skip, end-trimming, DTX, PLC or FEC.
//! The admitted opus-rs backend maintains overlap; this adapter supplies
//! strict structural/timestamp admission and a bounded immutable frame.
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::{Epoch,ErrorKind,Frame,MediaError,MemoryBudget,Packet,Result,SharedBytes,TimeBase,Timestamp};
use opus_rs::OpusDecoder;

const RATE:u32=48000;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
fn probe(c:&OpenConfig)->Option<usize>{
    let s=c.stream();
    if c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||
        s.kind()!=MediaKind::Audio||s.codec_name()!="opus"||s.extradata().is_some()||
        s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty()||
        s.time_base()!=Some(TimeBase::new(1,RATE).ok()?){return None}
    let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
    let ch=usize::from(a.channels?);
    if p.coding!=Default::default()||a.sample_rate_hz!=Some(RATE)||!matches!(ch,1|2)||
        a.sample_id.is_some_and(|s|s!=SampleId::F32Le)||a.packing.is_some_and(|s|s!=SamplePacking::Interleaved){return None}
    Some(ch)
}
fn packet_frames(bytes:&[u8],ch:usize)->Result<usize>{
    if !(2..=1276).contains(&bytes.len()){return Err(bad("Opus absent/DTX or oversized packet"))}
    let toc=bytes[0];
    if !(1..=2).contains(&ch) || toc&3!=0 || toc>>3<28 || usize::from((toc>>2)&1)+1!=ch{
        return Err(unsupported("Opus requires channel-matched fullband CELT code 0"))
    }
    if ch==2 && toc>>3>29{return Err(unsupported("Opus stereo 10/20 ms outside verified decoder profile"))}
    Ok(120usize << ((toc>>3)&3))
}
fn decoder(ch:usize)->Result<OpusDecoder>{OpusDecoder::new(RATE as i32,ch).map_err(|_|unsupported("Opus decoder initialization"))}
struct Session{d:OpusDecoder,ch:usize,out:Option<Frame>,end:bool,failed:bool,next:Option<i64>,budget:MemoryBudget}
impl CodecBackend<Packet,Frame> for Session{
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
        if self.end||self.failed{return Err(MediaError::new(ErrorKind::InvalidState,"Opus session closed; requires reset"))}
        if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
        if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){
            return Err(unsupported("Opus marked/annotated/trimmed packet"))
        }
        let bytes=p.payload().as_slice();let n=packet_frames(bytes,self.ch)?;
        let base=TimeBase::new(1,RATE)?;let duration=Timestamp::new(n as i64,base);
        if p.duration()!=Some(duration)||p.pts().is_some_and(|t|t.base()!=base)||p.dts().is_some()&&p.dts()!=p.pts(){
            return Err(bad("Opus requires explicit TOC duration and sample clock"))
        }
        let pts=p.pts().map(|t|t.ticks());
        if self.next.zip(pts).is_some_and(|(a,b)|a!=b){return Err(bad("Opus timestamp discontinuity requires reset"))}
        let next=pts.or(self.next).map(|t|t.checked_add(n as i64).ok_or_else(||MediaError::new(ErrorKind::Overflow,"Opus sample clock overflow"))).transpose()?;
        let extent=n*self.ch;
        if extent*4>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit("Opus PCM budget"))}
        let mut pcm=[0f32;1920];
        let mut raw=Vec::new();raw.try_reserve_exact(extent*4).map_err(|_|limit("Opus PCM allocation"))?;
        // Backend is stateful; poison until epoch reset if it fails after admission.
        self.failed=true;
        let got=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.d.decode(bytes,n,&mut pcm[..extent])))
            .map_err(|_|bad("Opus backend failure"))?
            .map_err(|_|bad("invalid coded Opus frame"))?;
        if got!=n{return Err(bad("Opus backend frame extent mismatch"))}
        for &v in &pcm[..extent]{if !v.is_finite(){return Err(bad("non-finite Opus output"))}raw.extend_from_slice(&v.to_le_bytes());}
        let desc=AudioDesc{rate:RATE,channels:if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved};
        self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),p.pts(),desc,SampleId::F32Le,
            SharedBytes::copy_from_slice(&self.budget,&raw)?,FrameAnnotations::new(Some(duration),Default::default())?)?));
        self.failed=false;self.next=next;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{if self.failed{return Err(MediaError::new(ErrorKind::InvalidState,"Opus failed; requires reset"))}Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{if self.failed{return Err(MediaError::new(ErrorKind::InvalidState,"Opus failed; requires reset"))}self.end=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.d=decoder(self.ch)?;self.end=false;self.failed=false;self.out=None;self.next=None;Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{
        let ch=probe(c).ok_or_else(||unsupported("unsupported raw Opus configuration"))?;
        Ok(Box::new(Session{d:decoder(ch)?,ch,out:None,end:false,failed:false,next:None,budget:self.0.clone()}))
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new("rust.opus-rs.opus.decode".into(),"opus".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,"0.1.42".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;
    Ok(())
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn toc_only_fullband_single_frame_profile(){
        for n in 0..4{
            let toc=((28+n)<<3) as u8;
            assert_eq!(packet_frames(&[toc,1],1).unwrap(),120<<n);
            assert!(packet_frames(&[toc|1,1],1).is_err());
            assert!(packet_frames(&[toc],1).is_err());
            assert!(packet_frames(&[toc,1],2).is_err());
            assert!(packet_frames(&[toc|4,1],1).is_err());
            if n<2 {assert_eq!(packet_frames(&[toc|4,1],2).unwrap(),120<<n)}
            else {assert!(packet_frames(&[toc|4,1],2).is_err())}
        }
        assert!(packet_frames(&[0x78,1],1).is_err());
        assert!(packet_frames(&[0xd8,1],1).is_err());
        assert!(packet_frames(&[0xff;1277],2).is_err());
    }
    #[test]fn rejects_clock_before_backend(){
        let mut s=Session{d:decoder(1).unwrap(),ch:1,out:None,end:false,failed:false,next:None,budget:MemoryBudget::new(65536)};
        let base=TimeBase::new(1,RATE).unwrap();
        let p=Packet::new(fm_core::StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&s.budget,&[0xf8,1]).unwrap(),
            fm_core::packet::PacketHeader{pts:Some(Timestamp::new(0,base)),duration:Some(Timestamp::new(120,base)),..Default::default()},Default::default()).unwrap();
        assert!(s.submit(&p).is_err());assert!(s.next.is_none());assert!(!s.failed);
        s.finish().unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));
        assert!(s.submit(&p).is_err());s.discard(Epoch(1)).unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::NeedInput));
    }
    #[test]fn real_celt_packet_state_and_reset(){
        // Authored PCM two tones, 2.5 ms 48k mono, system libopus encoder lowdelay.
        let b=[224,100,4,151,85,180,174,6,106,166,25,78,110,110,30,216,219,23,48,170,244,90,151,126,209,13,70,66,45,49,183,102,71,184,172,1,176,185,198,149];
        let b2=[224,201,160,114,215,49,84,236,43,58,2,2,224,53,103,176,228,93,50,54,211,140,18,111,11,227,201,180,100,53,19,229,224,0,0,179,161,251,86,17];
        let mut s=Session{d:decoder(1).unwrap(),ch:1,out:None,end:false,failed:false,next:None,budget:MemoryBudget::new(65536)};
        let base=TimeBase::new(1,RATE).unwrap();
        let p=|b:&[u8],tick:i64|Packet::new(fm_core::StreamId(0),Epoch(0),
            SharedBytes::copy_from_slice(&MemoryBudget::new(1024),b).unwrap(),
            fm_core::packet::PacketHeader{pts:Some(Timestamp::new(tick,base)),duration:Some(Timestamp::new(120,base)),..Default::default()},Default::default()).unwrap();
        let first=p(&b,-120);let second=p(&b2,0);
        assert!(matches!(s.submit(&first).unwrap(),SubmitStatus::Accepted));
        assert!(matches!(s.submit(&second).unwrap(),SubmitStatus::NeedOutput));
        let PullOutcome::Item(Frame::Audio(a))=s.receive().unwrap() else{panic!("missing output")};
        assert_eq!(a.bytes().len(),480);assert_eq!(s.next,Some(0));
        assert!(s.submit(&first).is_err());assert!(matches!(s.submit(&second).unwrap(),SubmitStatus::Accepted));
        let PullOutcome::Item(Frame::Audio(b))=s.receive().unwrap() else{panic!("missing output")};
        assert_ne!(a.bytes(),b.bytes());assert_eq!(s.next,Some(120));
        s.finish().unwrap();assert!(matches!(s.receive().unwrap(),PullOutcome::Eof));s.discard(Epoch(1)).unwrap();
        assert!(matches!(s.submit(&first).unwrap(),SubmitStatus::Accepted));
        let PullOutcome::Item(Frame::Audio(repeat))=s.receive().unwrap() else{panic!("missing reset output")};
        assert_eq!(a.bytes(),repeat.bytes());
    }

}
