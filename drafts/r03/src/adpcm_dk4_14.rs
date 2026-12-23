//! Native IMA DK4 independent mono/stereo blocks, MS-style header, MSB-first nibbles.
use crate::MAX_PACKET_BYTES;
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase};

const CODEC: &str = "adpcm_ima_dk4";
const MAX_PCM_BYTES: usize = 16 * 1024;
static ZERO_PCM: [u8; MAX_PCM_BYTES] = [0; MAX_PCM_BYTES];
use crate::ima::STEP;
const INDEX_DELTA: [i32;8] = [-1,-1,-1,-1,2,4,6,8];
fn invalid(s: &'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,s) }
fn unsupported(s: &'static str)->MediaError { MediaError::new(ErrorKind::Unsupported,s) }
fn limit(s: &'static str)->MediaError { MediaError::new(ErrorKind::ResourceLimit,s) }

#[derive(Clone, Copy, Default)]
struct State { sample:i16, index:usize }
impl State {
    fn next(&mut self, code:u8)->i16 {
        let magnitude = usize::from(code & 7);
        // DK4 uses a single integer product before truncating.
        let step = STEP[self.index];
        let delta = ((2*magnitude as i32+1)*step)>>3;
        let next = i32::from(self.sample) + if code & 8 == 0 {delta} else {-delta};
        self.sample = next.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        self.index = (self.index as i32 + INDEX_DELTA[magnitude]).clamp(0,88) as usize;
        self.sample
    }
}
struct Block<'a> {
    ch:usize, states:[State;2], groups:&'a [u8], frames:usize, bytes:usize
}
impl<'a> Block<'a> {
    fn parse(input:&'a [u8], channels:u16)->Result<Self> {
        if !(1..=2).contains(&channels) {return Err(unsupported("IMA DK4 supports only mono/stereo"));}
        if input.len()>MAX_PACKET_BYTES {return Err(limit("IMA DK4 block exceeds input limit"));}
        let ch=usize::from(channels);
        let width=4*ch;
        if input.len()<width {return Err(invalid("incomplete IMA DK4 channel header"));}
        let (headers,groups)=input.split_at(width);
        if groups.is_empty() || groups.len()%ch!=0 {return Err(invalid("partial or empty DK4 payload"));}
        let frames=1+2*groups.len()/ch;
        let bytes=frames.checked_mul(ch*2).filter(|n|*n<=MAX_PCM_BYTES)
            .ok_or_else(||limit("IMA DK4 decoded payload limit"))?;
        let mut states=[State::default();2];
        for (c,h) in headers.chunks_exact(4).enumerate() {
            if h[2]>88 || h[3]!=0 {return Err(invalid("invalid IMA DK4 initial index or reserved byte"));}
            states[c]=State {sample:i16::from_le_bytes([h[0],h[1]]),index:usize::from(h[2])};
        }
        Ok(Self {ch,states,groups,frames,bytes})
    }
    fn visit(&self, mut emit:impl FnMut(i16)) {
        let mut states=self.states;
        for s in &states[..self.ch] { emit(s.sample); }
        for &g in self.groups {
            emit(states[0].next(g>>4));
            if self.ch==1 {emit(states[0].next(g&15));}
            else {emit(states[1].next(g&15));}
        }
    }
}

/// Decode one block into channel-interleaved PCM samples (not native-endian
/// bytes). The first sample frame is supplied by the block header itself.
pub fn decode_block(input:&[u8],channels:u16)->Result<Vec<i16>> {
    let block=Block::parse(input,channels)?;
    let mut out=Vec::new();
    out.try_reserve_exact(block.bytes/2).map_err(|_|limit("IMA sample allocation"))?;
    block.visit(|sample|out.push(sample));
    Ok(out)
}

#[derive(Clone, Copy)]
struct Format { rate:u32, channels:u16, clock:TimeBase, samples_per_block:Option<usize> }
impl Format {
    fn probe(cfg:&OpenConfig)->Option<Self> {
        let s=cfg.stream();
        if cfg.direction()!=Direction::Decode || s.codec_name()!=CODEC || s.kind()!=MediaKind::Audio
            || cfg.options().is_some() || cfg.threads()!=1 || s.codec_tag().is_some_and(|t|t!=0x61)
            || !s.metadata().is_empty() || !s.side_data().is_empty() {return None;}
        let params=s.params()?;
        let MediaParams::Audio(a)=&params.media else {return None};
        let rate=a.sample_rate_hz.filter(|r|(1..=384_000).contains(r))?;
        let channels=a.channels.filter(|c|(1..=2).contains(c))?;
        let clock=s.time_base()?;
        if clock!=TimeBase::new(1,rate).ok()? || a.sample_id.is_some_and(|f|f!=SampleId::S16Le)
            || a.packing.is_some_and(|p|p!=SamplePacking::Interleaved)
            || params.coding.profile.is_some() || params.coding.level.is_some() {return None;}
        // Optional WAVFORMATEX extension (wSamplesPerBlock) has exactly
        // two bytes. It describes full blocks, never implicit valid-tail trim.
        let samples_per_block=match s.extradata() {
            None=>None,
            Some(extra)=>{
                let b:[u8;2]=extra.as_slice().try_into().ok()?;
                let frames=usize::from(u16::from_le_bytes(b));
                let groups=frames.checked_sub(1)?;
                if groups==0 || groups%2!=0 || (4+groups/2)*usize::from(channels)>MAX_PACKET_BYTES {return None;}
                Some(frames)
            }
        };
        Some(Self {rate,channels,clock,samples_per_block})
    }
    fn decode(self,p:&Packet,budget:&MemoryBudget)->Result<Frame> {
        if !p.metadata().is_empty() || !p.side_data().is_empty() || p.flags().corrupt || p.flags().discard {
            return Err(unsupported("IMA DK4 decoder does not project tags, side data or damaged blocks"));
        }
        let block=Block::parse(p.payload().as_slice(),self.channels)?;
        if self.samples_per_block.is_some_and(|n|n!=block.frames) {
            return Err(invalid("IMA DK4 block disagrees with wSamplesPerBlock"));
        }
        let pts=p.pts().ok_or_else(||unsupported("IMA DK4 requires explicit PTS"))?;
        let dur=p.duration().ok_or_else(||unsupported("IMA DK4 requires explicit duration"))?;
        if pts.base()!=self.clock || dur.base()!=self.clock || dur.ticks()!=block.frames as i64 {
            return Err(invalid("IMA timestamps do not match sample clock or block frame count"));
        }
        if p.dts().is_some_and(|v|v!=pts) {return Err(unsupported("IMA DK4 requires coincident DTS and PTS"));}
        // Charge before decoding. No intermediate heap PCM scratch and no
        // unbudgeted fallback on exhaustion. Only the exact used span is copied.
        let mut data=SharedBytes::copy_from_slice(budget,&ZERO_PCM[..block.bytes])?;
        let mut pairs=data.make_mut_in(budget)?.chunks_exact_mut(2);
        // Input shape proves exactly one pair per emitted sample; avoid
        // silently dropping output if a future internal implementation diverges.
        let mut surplus=false;
        block.visit(|sample|match pairs.next() {
            Some(pair)=>pair.copy_from_slice(&sample.to_le_bytes()), None=>surplus=true,
        });
        if surplus || pairs.len()!=0 {return Err(MediaError::new(ErrorKind::Internal,"IMA decoded count mismatch"));}
        let desc=AudioDesc {rate:self.rate,channels:if self.channels==1 {ChannelLayout::Mono} else {ChannelLayout::Stereo},
            samples_per_channel:block.frames,packing:PcmLayout::Interleaved};
        let anns=FrameAnnotations::new(Some(dur),Default::default())?;
        Ok(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),desc,SampleId::S16Le,data,anns)?))
    }
}
struct ImaFactory(MemoryBudget);
struct Session {format:Format,budget:MemoryBudget,pending:Option<Frame>,draining:bool}
impl CodecBackend<Packet,Frame> for Session {
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus> {
        if self.draining {return Err(MediaError::new(ErrorKind::InvalidState,"IMA decoder is draining"));}
        if self.pending.is_some() {return Ok(SubmitStatus::NeedOutput);}
        self.pending=Some(self.format.decode(p,&self.budget)?);
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>> {
        Ok(match self.pending.take() {
            Some(frame)=>PullOutcome::Item(frame),None if self.draining=>PullOutcome::Eof,None=>PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self)->Result<()> {self.draining=true; Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()> {self.pending=None; self.draining=false; Ok(())}
}
impl DecodeFactory for ImaFactory {
    fn probe(&self,cfg:&OpenConfig)->Result<Support> {
        Ok(if Format::probe(cfg).is_some(){Support::Supported}else{Support::Unsupported})
    }
    fn open(&self,cfg:&OpenConfig)->Result<Box<DecodeBackend>> {
        Ok(Box::new(Session {format:Format::probe(cfg).ok_or_else(||unsupported("unsupported IMA DK4 configuration"))?,
            budget:self.0.clone(),pending:None,draining:false}))
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()> {
    b.register(Capability::new("native.adpcm_ima_dk4.decode".into(),CODEC.into(),vec![],
        MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),
        0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(ImaFactory(budget.clone()))))
}


#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn sample_order(){
        let mono=[0,0,0,0,0x12,0x34,0x56,0x78];
        assert_eq!(decode_block(&mono,1).unwrap(),[0,2,6,12,19,31,52,95,89]);
        let stereo=[0,0,0,0,100,0,0,0,0x12,0x34,0x56,0x78,0x12,0x34,0x56,0x78];
        assert_eq!(decode_block(&stereo,2).unwrap(),[0,100,2,104,8,111,17,125,37,123,45,131,63,145,89,171,141,168]);
    }
    #[test]fn bad_blocks(){
        assert!(decode_block(&[0,0,89,0,0],1).is_err());
        assert!(decode_block(&[0,0,0,1,0],1).is_err());
        assert!(decode_block(&[0,0,0,0],1).is_err());
        assert!(decode_block(&[0;9],2).is_err());
        assert!(decode_block(&[0;9],3).is_err());
        assert!(decode_block(&[0;16384],1).is_err());
    }
    #[test]fn registry_session_matches_clock_and_budget(){
        use fm_core::{StreamDesc,StreamId,Timestamp};
        use fm_core::params::{CodecParams,AudioParams};
        use fm_core::stream::StreamOptions;
        use fm_core::provider::{BackendPolicy,Instance};
        use fm_core::packet::PacketHeader;
        use fm_core::codec::{Decoder,PushOutcome};
        let budget=MemoryBudget::new(1024);
        let mut b=CatalogBuilder::new();register(&mut b,&budget).unwrap();
        let base=TimeBase::new(1,8000).unwrap();
        let cfg=OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(1),MediaKind::Audio,CODEC,StreamOptions{
            time_base:Some(base),codec_tag:Some(0x61),
            params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(8000),channels:Some(1),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()
        }).unwrap(),Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
        let cat=b.freeze();let Instance::Decode(mut decoder)=cat.select(&cfg).unwrap().open().unwrap().instance else {panic!()};
        let raw=[0,0,0,0,0x12,0x34,0x56,0x78];
        let packet=Packet::new(StreamId(0),Epoch(1),SharedBytes::copy_from_slice(&MemoryBudget::new(32),&raw).unwrap(),
            PacketHeader{pts:Some(Timestamp::new(-8,base)),duration:Some(Timestamp::new(9,base)),..Default::default()},Default::default()).unwrap();
        assert!(matches!(decoder.push(packet),Ok(PushOutcome::Accepted)));
        decoder.finish().unwrap();
        let PullOutcome::Item(Frame::Audio(a))=decoder.pull().unwrap()else{panic!()};
        assert_eq!(a.desc().samples_per_channel,9);
        assert_eq!(a.bytes(),decode_block(&raw,1).unwrap().iter().flat_map(|x|x.to_le_bytes()).collect::<Vec<_>>().as_slice());
        drop(a);assert!(matches!(decoder.pull().unwrap(),PullOutcome::Eof));assert_eq!(budget.used(),0);
    }

}
