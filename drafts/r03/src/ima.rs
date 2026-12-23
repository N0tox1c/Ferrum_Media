//! Native 4-bit IMA ADPCM in Microsoft WAV block layout only. Each packet
//! contains exactly one complete, self-contained block. No encoder, padding
//! trim, short terminal groups, or other ADPCM packet layouts are inferred.
use crate::MAX_PACKET_BYTES;
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase};

const CODEC: &str = "adpcm_ima_wav";
const MAX_PCM_BYTES: usize = 16 * 1024;
static ZERO_PCM: [u8; MAX_PCM_BYTES] = [0; MAX_PCM_BYTES];
// Step-size quantizer and magnitude-dependent index adjustments from the
// IMA/DVI 4-bit format. These format constants are not generated from input.
pub(super) const STEP: [i32; 89] = [
    7,8,9,10,11,12,13,14,16,17,19,21,23,25,28,31,34,37,41,45,50,55,60,66,73,80,
    88,97,107,118,130,143,157,173,190,209,230,253,279,307,337,371,408,449,494,544,
    598,658,724,796,876,963,1060,1166,1282,1411,1552,1707,1878,2066,2272,2499,2749,
    3024,3327,3660,4026,4428,4871,5358,5894,6484,7132,7845,8630,9493,10442,11487,
    12635,13899,15289,16818,18500,20350,22385,24623,27086,29794,32767
];
const INDEX_DELTA: [i32;8] = [-1,-1,-1,-1,2,4,6,8];
fn invalid(s: &'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,s) }
fn unsupported(s: &'static str)->MediaError { MediaError::new(ErrorKind::Unsupported,s) }
fn limit(s: &'static str)->MediaError { MediaError::new(ErrorKind::ResourceLimit,s) }

#[derive(Clone, Copy, Default)]
struct State { sample:i16, index:usize }
impl State {
    fn next(&mut self, code:u8)->i16 {
        let magnitude = usize::from(code & 7);
        // IMA's reconstructed magnitude is the sum of quantized binary
        // terms. Truncate each weight separately; combining the terms
        // before division changes low-step output and predictor history.
        let step = STEP[self.index];
        let mut delta = step >> 3;
        if magnitude & 1 != 0 { delta += step >> 2; }
        if magnitude & 2 != 0 { delta += step >> 1; }
        if magnitude & 4 != 0 { delta += step; }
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
        if !(1..=2).contains(&channels) {return Err(unsupported("IMA WAV supports only mono/stereo"));}
        if input.len()>MAX_PACKET_BYTES {return Err(limit("IMA WAV block exceeds input limit"));}
        let ch=usize::from(channels);
        let width=4*ch;
        if input.len()<width {return Err(invalid("incomplete IMA WAV channel header"));}
        let (headers,groups)=input.split_at(width);
        if groups.len()%width!=0 {return Err(invalid("partial IMA WAV channel group"));}
        let frames=(groups.len()/width).checked_mul(8).and_then(|v|v.checked_add(1))
            .ok_or_else(||limit("IMA WAV frame count overflow"))?;
        let bytes=frames.checked_mul(ch*2).filter(|n|*n<=MAX_PCM_BYTES)
            .ok_or_else(||limit("IMA WAV decoded payload limit"))?;
        let mut states=[State::default();2];
        for (c,h) in headers.chunks_exact(4).enumerate() {
            if h[2]>88 || h[3]!=0 {return Err(invalid("invalid IMA WAV initial index or reserved byte"));}
            states[c]=State {sample:i16::from_le_bytes([h[0],h[1]]),index:usize::from(h[2])};
        }
        Ok(Self {ch,states,groups,frames,bytes})
    }
    fn visit(&self, mut emit:impl FnMut(i16)) {
        let mut states=self.states;
        for s in &states[..self.ch] { emit(s.sample); }
        for g in self.groups.chunks_exact(4*self.ch) {
            for t in 0..8 {
                for (lane,s) in states[..self.ch].iter_mut().enumerate() {
                    let byte=g[lane*4+t/2];
                    emit(s.next(if t%2==0 {byte&15} else {byte>>4}));
                }
            }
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
            || cfg.options().is_some() || cfg.threads()!=1 || s.codec_tag().is_some_and(|t|t!=0x11)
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
                if groups%8!=0 || (1+groups/8)*4*usize::from(channels)>MAX_PACKET_BYTES {return None;}
                Some(frames)
            }
        };
        Some(Self {rate,channels,clock,samples_per_block})
    }
    fn decode(self,p:&Packet,budget:&MemoryBudget)->Result<Frame> {
        if !p.metadata().is_empty() || !p.side_data().is_empty() || p.flags().corrupt || p.flags().discard {
            return Err(unsupported("IMA WAV decoder does not project tags, side data or damaged blocks"));
        }
        let block=Block::parse(p.payload().as_slice(),self.channels)?;
        if self.samples_per_block.is_some_and(|n|n!=block.frames) {
            return Err(invalid("IMA WAV block disagrees with wSamplesPerBlock"));
        }
        let pts=p.pts().ok_or_else(||unsupported("IMA WAV requires explicit PTS"))?;
        let dur=p.duration().ok_or_else(||unsupported("IMA WAV requires explicit duration"))?;
        if pts.base()!=self.clock || dur.base()!=self.clock || dur.ticks()!=block.frames as i64 {
            return Err(invalid("IMA timestamps do not match sample clock or block frame count"));
        }
        if p.dts().is_some_and(|v|v!=pts) {return Err(unsupported("IMA WAV requires coincident DTS and PTS"));}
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
        Ok(Box::new(Session {format:Format::probe(cfg).ok_or_else(||unsupported("unsupported IMA WAV configuration"))?,
            budget:self.0.clone(),pending:None,draining:false}))
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()> {
    b.register(Capability::new("native.adpcm_ima_wav.decode".into(),CODEC.into(),vec![],
        MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),
        0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(ImaFactory(budget.clone()))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::codec::{Decoder,PushOutcome};
    use fm_core::params::{AudioParams,CodecParams};
    use fm_core::packet::{PacketHeader,PacketAnnotations,MetadataEntry};
    use fm_core::provider::{BackendPolicy,Instance};
    use fm_core::stream::StreamOptions;
    use fm_core::{StreamDesc,StreamId,Timestamp};
    const MONO:[u8;8]=[0,0,0,0,0x33,0x43,0x87,0x01];
    fn bytes(b:&[u8])->SharedBytes {SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()),b).unwrap()}
    fn clock()->TimeBase {TimeBase::new(1,8000).unwrap()}
    fn ts(v:i64)->Timestamp {Timestamp::new(v,clock())}
    fn opts(ch:u16)->StreamOptions {
        StreamOptions {params:Some(CodecParams {media:MediaParams::Audio(AudioParams {sample_rate_hz:Some(8000),
            channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),
            time_base:Some(clock()),codec_tag:Some(0x11),..Default::default()}
    }
    fn cfg(codec:&str,dir:Direction,options:StreamOptions)->OpenConfig {
        OpenConfig::new(StreamDesc::new(StreamId(3),Epoch(1),MediaKind::Audio,codec,options).unwrap(),
                        dir,BackendPolicy::Exact(Provider::NativeRust),1).unwrap()
    }
    fn pkt(epoch:u64,n:i64,annotations:PacketAnnotations)->Packet {
        Packet::new(StreamId(3),Epoch(epoch),bytes(&MONO),PacketHeader {pts:Some(ts(-13)),duration:Some(ts(n)),
            ..Default::default()},annotations).unwrap()
    }
    #[test]
    fn mono_nibble_order_rounding_and_predicted_first_frame() {
        assert_eq!(decode_block(&MONO,1).unwrap(), [0,4,8,12,19,35,33,39,41]);
        assert_eq!(decode_block(&[0x34,0x80,88,0],1).unwrap(), [i16::from_le_bytes([0x34,0x80])]);
    }
    #[test]
    fn stereo_channel_groups_are_not_interleaved_nibbles() {
        let block=[100,0,0,0, 0x9c,0xff,0,0, 0x11,0x11,0x11,0x11, 0x99,0x99,0x99,0x99,
            0x99,0x99,0x99,0x99, 0x11,0x11,0x11,0x11];
        let expected=(0..=8).chain((0..8).rev()).flat_map(|i|[100+i,-100-i]).collect::<Vec<_>>();
        assert_eq!(decode_block(&block,2).unwrap(),expected);
    }
    #[test]
    fn saturation_and_step_index_limits_hold_on_both_channels() {
        let block=[0xf8,0x7f,88,0,0x05,0x80,88,0,0x77,0x77,0x77,0x77,0xff,0xff,0xff,0xff];
        let out=decode_block(&block,2).unwrap();
        assert_eq!(&out[..2],&[32760,-32763]);
        for pair in out[2..].chunks_exact(2) {assert_eq!(pair,[i16::MAX,i16::MIN]);}
        assert_eq!(decode_block(&[0xff,0xff,0,0,0,0,0,0],1).unwrap(),[-1;9]);
    }
    #[test]
    fn invalid_headers_partial_groups_and_packet_limit() {
        for c in [0,3] {assert_eq!(decode_block(&MONO,c).unwrap_err().kind,ErrorKind::Unsupported);}
        for (c,b) in [(1,&[][..]),(1,&[0,0,89,0][..]),(2,&[0,0,0,0,0,0,0,1][..]),(2,&MONO[..6])] {
            assert_eq!(decode_block(b,c).unwrap_err().kind,ErrorKind::InvalidData);
        }
        for ch in [1_u16,2] {
            for n in 1..4*usize::from(ch) {
                let b=vec![0;4*usize::from(ch)+n];
                assert_eq!(decode_block(&b,ch).unwrap_err().kind,ErrorKind::InvalidData);
            }
            assert_eq!(decode_block(&vec![0;MAX_PACKET_BYTES+8],ch).unwrap_err().kind,ErrorKind::ResourceLimit);
            let max=decode_block(&vec![0;MAX_PACKET_BYTES],ch).unwrap();
            assert!(max.len()*2<=MAX_PCM_BYTES);
        }
    }
    #[test]
    fn registry_decode_only_explicit_format_and_fixed_block_validation() {
        let mut b=CatalogBuilder::new(); register(&mut b,&MemoryBudget::new(18)).unwrap(); let cat=b.freeze();
        assert_eq!(cat.descriptors().len(),1);
        for bad in [cfg(CODEC,Direction::Encode,opts(1)),cfg("adpcm_ima_qt",Direction::Decode,opts(1)),
            cfg(CODEC,Direction::Decode,StreamOptions {codec_tag:Some(2),..opts(1)}),
            cfg(CODEC,Direction::Decode,StreamOptions {extradata:Some(bytes(&[2,0])),..opts(1)})] {
            assert!(cat.select(&bad).is_err());
        }
        let fixed=cfg(CODEC,Direction::Decode,StreamOptions {extradata:Some(bytes(&[17,0])),..opts(1)});
        let Instance::Decode(mut d)=cat.select(&fixed).unwrap().open().unwrap().instance else {panic!()};
        assert_eq!(d.push(pkt(1,9,Default::default())).unwrap_err().error.kind,ErrorKind::InvalidData);
    }
    #[test]
    fn provider_returns_timed_budgeted_frame_backpressure_drain_reset() {
        let budget=MemoryBudget::new(18);
        let mut b=CatalogBuilder::new(); register(&mut b,&budget).unwrap(); let cat=b.freeze();
        let fixed=cfg(CODEC,Direction::Decode,StreamOptions {extradata:Some(bytes(&[9,0])),..opts(1)});
        let Instance::Decode(mut d)=cat.select(&fixed).unwrap().open().unwrap().instance else {panic!()};
        assert!(matches!(d.push(pkt(1,9,Default::default())),Ok(PushOutcome::Accepted)));
        assert_eq!(budget.used(),18);
        let Ok(PushOutcome::NeedOutput(waiting))=d.push(pkt(1,9,Default::default())) else {panic!()};
        let PullOutcome::Item(frame)=d.pull().unwrap() else {panic!()};
        assert_eq!((frame.pts(),frame.duration(),frame.stream(),frame.epoch()),(Some(ts(-13)),Some(ts(9)),StreamId(3),Epoch(1)));
        let Frame::Audio(ref a)=frame else {panic!()};
        assert_eq!((a.desc().rate,a.desc().channels,a.format(),a.desc().packing),(8000,ChannelLayout::Mono,SampleId::S16Le,PcmLayout::Interleaved));
        assert_eq!(a.bytes(), &[0,0,4,0,8,0,12,0,19,0,35,0,33,0,39,0,41,0]);
        // A live returned frame still owns the entire exact output charge.
        assert_eq!(d.push(waiting).unwrap_err().error.kind,ErrorKind::ResourceLimit);
        drop(frame); assert_eq!(budget.used(),0); d.reset(Epoch(2)).unwrap();
        assert!(matches!(d.push(pkt(2,9,Default::default())),Ok(PushOutcome::Accepted)));
        d.finish().unwrap();
        assert!(matches!(d.pull().unwrap(),PullOutcome::Item(_)));
        assert!(matches!(d.pull().unwrap(),PullOutcome::Eof));
    }
    #[test]
    fn metadata_timestamps_and_count_never_silently_disappear() {
        let fixed=cfg(CODEC,Direction::Decode,opts(1)); let fmt=Format::probe(&fixed).unwrap();
        let budget=MemoryBudget::new(18); let mut tag=PacketAnnotations::default();
        tag.push_tag(MetadataEntry {namespace:*b"test",key:bytes(b"x"),value:bytes(b"y")}).unwrap();
        assert_eq!(fmt.decode(&pkt(1,9,tag),&budget).unwrap_err().kind,ErrorKind::Unsupported);
        assert_eq!(fmt.decode(&pkt(1,8,Default::default()),&budget).unwrap_err().kind,ErrorKind::InvalidData);
        for h in [PacketHeader {pts:None,duration:Some(ts(9)),..Default::default()},
                  PacketHeader {pts:Some(ts(0)),dts:Some(ts(-1)),duration:Some(ts(9)),..Default::default()}] {
            let p=Packet::new(StreamId(3),Epoch(1),bytes(&MONO),h,Default::default()).unwrap();
            assert_eq!(fmt.decode(&p,&budget).unwrap_err().kind,ErrorKind::Unsupported);
        }
        assert_eq!(budget.used(),0);
    }
}
