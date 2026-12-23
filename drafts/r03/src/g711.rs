//! Native scalar G.711 octets ↔ interleaved signed 16-bit little-endian lanes.
//! Independent piecewise-segment implementation; no linked codec or lookup
//! table from a reference implementation. The wire code does not contain a
//! rate or layout: the caller selects this mono/front-LR draft profile.
//! Two explicit PCM16 quantization policies: direct segment conversion
//! (`encode_mulaw` / `encode_alaw`), and the signed 14-bit grid plus nearest
//! reconstruction level (`*_reference_pcm16`). The factories for pcm_mulaw
//! and pcm_alaw select the latter. Only independently exercised profile and
//! sample ranges have compatibility evidence; the decoder is shared.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes,
              TimeBase, Timestamp};
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::packet::{PacketFlags, PacketHeader};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, EncodeFactory, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend, EncodeBackend};
use crate::MAX_PACKET_BYTES;

/// The two mu-law zeros (0xff and 0x7f) both expand to PCM zero.
pub fn decode_mulaw(code: u8) -> i16 {
    let v = !code;
    let group = (v >> 4) & 7;
    let level = ((132 + 8 * i32::from(v & 15)) << group) - 132;
    (if v & 128 == 0 { level } else { -level }) as i16
}

/// Quantize the magnitude symmetrically, adding the 132 bias, clipping at
/// the highest segment, and truncating its four-bit field. Emit +0 for PCM 0.
pub fn encode_mulaw(sample: i16) -> u8 {
    let biased = (132 + u32::from(sample.unsigned_abs())).min(32767);
    let group = biased.ilog2() - 7;
    let mantissa = (biased >> (group + 3)) & 15;
    let magnitude = ((group << 4) | mantissa) as u8;
    (if sample < 0 { 0x7f } else { 0xff }) ^ magnitude
}

/// A-law's smallest positive/negative reconstruction magnitudes are +/-8.
pub fn decode_alaw(code: u8) -> i16 {
    let v = code ^ 0x55;
    let group = (v >> 4) & 7;
    let midpoint = 8 + 16 * i32::from(v & 15);
    let level = if group == 0 { midpoint } else { (256 + midpoint) << (group-1) };
    (if v & 128 != 0 { level } else { -level }) as i16
}

/// Quantize using the one's-complement magnitude for the negative half
/// (the two central bins are [0,15] and [-16,-1]). Alternate wire bits invert.
pub fn encode_alaw(sample: i16) -> u8 {
    let magnitude = (if sample < 0 { !sample } else { sample }) as u32;
    let group = if magnitude < 256 { 0 } else { magnitude.ilog2() - 7 };
    let mantissa = (magnitude >> (group + 3).max(4)) & 15;
    (if sample < 0 { 0x55 } else { 0xd5 }) ^ ((group << 4) | mantissa) as u8
}

#[derive(Clone, Copy)]
enum Law { Mu, A }
impl Law {
    fn name(self) -> &'static str { match self { Self::Mu => "pcm_mulaw", Self::A => "pcm_alaw" } }
    fn decode(self, x: u8) -> i16 { match self { Self::Mu => decode_mulaw(x), Self::A => decode_alaw(x) } }
    fn code(self, rank: u8, negative: bool) -> u8 {
        match (self,negative) {
            (Self::Mu,false) => 0xff ^ rank, (Self::Mu,true) => 0x7f ^ rank,
            (Self::A,false) => 0xd5 ^ rank, (Self::A,true) => 0x55 ^ rank,
        }
    }

    fn reference_pcm16(self, sample: i16) -> u8 {
        // Floor on the SIGNED axis before taking magnitude. E.g. -1 maps
        // to -4, not 0. Keep the wide type so -32768 is representable.
        let aligned = i32::from(sample & !3);
        let twice = 2 * aligned.abs();
        // Both expansion laws are strictly increasing in positive rank.
        // At an exact midpoint the larger magnitude wins. Thus there are
        // at most seven decisions; no borrowed encoder tables or floats.
        let (mut lo,mut hi)=(0u8,127u8);
        while lo < hi {
            let mid = lo + (hi-lo)/2;
            let a = i32::from(self.decode(self.code(mid,false)));
            let b = i32::from(self.decode(self.code(mid+1,false)));
            if twice < a+b { hi = mid; } else { lo = mid+1; }
        }
        self.code(lo, aligned < 0)
    }
}

/// PCM16 reference quantization: floor to a signed four-count grid, then
/// choose the nearest mu-law reconstruction level, ties away from zero.
/// Unlike direct segment conversion, -1 encodes to decoded -8.
pub fn encode_mulaw_reference_pcm16(sample:i16) -> u8 { Law::Mu.reference_pcm16(sample) }

/// PCM16 reference quantization, as above for A-law; the sign of a
/// nonnegative grid value selects the positive half of the codebook.
pub fn encode_alaw_reference_pcm16(sample:i16) -> u8 { Law::A.reference_pcm16(sample) }

fn unsupported(text: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, text) }
fn invalid(text: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, text) }

#[derive(Clone, Copy)]
struct Format { rate: u32, layout: ChannelLayout, clock: TimeBase }

struct Native { law: Law, budget: MemoryBudget }
impl Native {
    fn format(&self, cfg: &OpenConfig) -> Option<Format> {
        let s = cfg.stream();
        if s.kind() != MediaKind::Audio || s.codec_name() != self.law.name() || cfg.threads() != 1
            || cfg.options().is_some() || s.codec_tag().is_some() || s.extradata().is_some()
            || !s.side_data().is_empty() || !s.metadata().is_empty() { return None; }
        let params = s.params()?;
        let MediaParams::Audio(a) = &params.media else { return None; };
        let rate = a.sample_rate_hz.filter(|v| (1..=384_000).contains(v))?;
        let channels = a.channels?;
        let layout = match channels { 1 => ChannelLayout::Mono, 2 => ChannelLayout::Stereo, _ => return None };
        let clock = TimeBase::new(1, rate).ok()?;
        if a.sample_id != Some(SampleId::S16Le) || a.packing != Some(SamplePacking::Interleaved)
            || s.time_base() != Some(clock)
            || params.coding.profile.is_some() || params.coding.level.is_some()
            || params.coding.bitrate_bps.is_some_and(|b| b != 8 * u64::from(rate) * u64::from(channels)) {
            return None;
        }
        Some(Format { rate, layout, clock })
    }
    fn support(&self, cfg: &OpenConfig) -> Result<Support> {
        Ok(if self.format(cfg).is_some() { Support::Supported } else { Support::Unsupported })
    }
    fn backend<T>(&self, cfg: &OpenConfig) -> Result<Slot<T>> {
        Ok(Slot { law: self.law, format: self.format(cfg).ok_or_else(|| unsupported("G.711 profile"))?,
            budget: self.budget.clone(), pending: None, ended: false })
    }
}
impl DecodeFactory for Native {
    fn probe(&self, cfg: &OpenConfig) -> Result<Support> { self.support(cfg) }
    fn open(&self, cfg: &OpenConfig) -> Result<Box<DecodeBackend>> { Ok(Box::new(self.backend::<Frame>(cfg)?)) }
}
impl EncodeFactory for Native {
    fn probe(&self, cfg: &OpenConfig) -> Result<Support> { self.support(cfg) }
    fn open(&self, cfg: &OpenConfig) -> Result<Box<EncodeBackend>> { Ok(Box::new(self.backend::<Packet>(cfg)?)) }
}

pub fn register(b: &mut CatalogBuilder, budget: &MemoryBudget) -> Result<()> {
    for law in [Law::Mu, Law::A] {
        for (op, suffix) in [(Operation::Decode,"decode"), (Operation::Encode,"encode")] {
            let native = Native { law, budget: budget.clone() };
            let factory = if op == Operation::Decode { Factory::Decode(Box::new(native)) }
                else { Factory::Encode(Box::new(native)) };
            let cap = Capability::new(format!("native.{}.{}", law.name(), suffix), law.name().into(),
                Vec::new(), MediaKind::Audio, op, Provider::NativeRust, "r03-draft1".into(), 0,
                Availability::DeclaredAvailable)?;
            b.register(cap, factory)?;
        }
    }
    Ok(())
}

struct Slot<T> { law: Law, format: Format, budget: MemoryBudget, pending: Option<T>, ended: bool }
impl<T> Slot<T> {
    fn poll(&mut self) -> PullOutcome<T> {
        match self.pending.take() { Some(x) => PullOutcome::Item(x), None if self.ended => PullOutcome::Eof,
                                    None => PullOutcome::NeedInput }
    }
    fn reset(&mut self) { self.pending = None; self.ended = false; }
    fn duration(&self, samples: usize, pts: Option<Timestamp>, duration: Option<Timestamp>) -> Result<Timestamp> {
        let d = Timestamp::new(samples as i64, self.format.clock); // <= MAX_PACKET_BYTES
        let pts = pts.ok_or_else(|| unsupported("G.711 requires explicit PTS"))?;
        let duration = duration.ok_or_else(|| unsupported("G.711 requires explicit duration"))?;
        if pts.base() != self.format.clock || duration != d {
            return Err(invalid("G.711 requires sample-clock timing consistent with access unit length"));
        }
        Ok(d)
    }
}
impl CodecBackend<Packet,Frame> for Slot<Frame> {
    fn submit(&mut self, p: &Packet) -> Result<SubmitStatus> {
        if self.pending.is_some() { return Ok(SubmitStatus::NeedOutput); }
        let src = p.payload().as_slice();
        let channels = self.format.layout.channels();
        if src.len() > MAX_PACKET_BYTES/2 {
            return Err(MediaError::new(ErrorKind::ResourceLimit,"G.711 decoded access unit exceeds 4096 bytes"));
        }
        if src.is_empty() || src.len()%channels != 0 { return Err(invalid("empty or incomplete G.711 sample frame")); }
        if p.flags().discard || p.flags().corrupt || !p.side_data().is_empty() || !p.metadata().is_empty()
            || p.position().is_some() || p.dts().is_some_and(|d| Some(d) != p.pts()) {
            return Err(unsupported("G.711 packet metadata/flags not representable by draft"));
        }
        let n = src.len()/channels;
        let d = self.duration(n,p.pts(),p.duration())?;
        let mut scratch = [0; MAX_PACKET_BYTES];
        for (&code, out) in src.iter().zip(scratch.chunks_exact_mut(2)) {
            out.copy_from_slice(&self.law.decode(code).to_le_bytes());
        }
        let bytes = SharedBytes::copy_from_slice(&self.budget, &scratch[..2*src.len()])?;
        let desc = AudioDesc { rate: self.format.rate, channels: self.format.layout, samples_per_channel: n,
            packing: PcmLayout::Interleaved };
        let frame = AudioFrame::with_annotations(p.stream(),p.epoch(),p.pts(),desc,bytes,
                                                FrameAnnotations::new(Some(d),Default::default())?)?;
        self.pending = Some(Frame::Audio(frame));
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Frame>> { Ok(self.poll()) }
    fn finish(&mut self) -> Result<()> { self.ended=true; Ok(()) }
    fn discard(&mut self, _:Epoch) -> Result<()> { self.reset(); Ok(()) }
}
impl CodecBackend<Frame,Packet> for Slot<Packet> {
    fn submit(&mut self, f: &Frame) -> Result<SubmitStatus> {
        if self.pending.is_some() { return Ok(SubmitStatus::NeedOutput); }
        let Frame::Audio(a) = f else { return Err(unsupported("G.711 expected audio frame")); };
        if a.bytes().len() > MAX_PACKET_BYTES {
            return Err(MediaError::new(ErrorKind::ResourceLimit,"G.711 raw access unit exceeds 4096 bytes"));
        }
        if a.format() != SampleId::S16Le || a.desc().rate != self.format.rate ||
            a.desc().channels.positions() != self.format.layout.positions() || a.desc().packing != PcmLayout::Interleaved
            || !f.annotations().metadata().is_empty() || !f.annotations().side_data().is_empty() {
            return Err(unsupported("G.711 input format/layout or frame annotations unsupported"));
        }
        let d = self.duration(a.desc().samples_per_channel,f.pts(),f.duration())?;
        let mut scratch = [0; MAX_PACKET_BYTES/2];
        for (out, x) in scratch.iter_mut().zip(a.bytes().chunks_exact(2)) {
            *out = self.law.reference_pcm16(i16::from_le_bytes([x[0],x[1]]));
        }
        let bytes = SharedBytes::copy_from_slice(&self.budget,&scratch[..a.bytes().len()/2])?;
        let h = PacketHeader { pts:f.pts(), dts:f.pts(), duration:Some(d), position:None,
                               flags: PacketFlags { key:true, ..Default::default() } };
        self.pending = Some(Packet::new(f.stream(),f.epoch(),bytes,h,Default::default())?);
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Packet>> { Ok(self.poll()) }
    fn finish(&mut self) -> Result<()> { self.ended=true; Ok(()) }
    fn discard(&mut self, _:Epoch) -> Result<()> { self.reset(); Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::{StreamDesc,StreamId};
    use fm_core::codec::{Decoder,Encoder,PushOutcome};
    use fm_core::packet::{PacketAnnotations,SideData,SideDataKind};
    use fm_core::params::{AudioParams,CodecParams};
    use fm_core::provider::{BackendPolicy,Direction,Instance};
    use fm_core::stream::StreamOptions;

    #[test]
    fn published_wire_layout_extrema_silences_and_segments() {
        for (c,x) in [(0xff,0),(0x7f,0),(0xfe,8),(0x7e,-8),(0xf0,120),
            (0xef,132),(0xcf,924),(0x80,32124),(0,-32124)] {
            assert_eq!(decode_mulaw(c),x);
            assert_eq!(encode_mulaw(x),if c == 0x7f { 0xff } else { c });
        }
        for (c,x) in [(0xd5,8),(0x55,-8),(0xd4,24),(0xc5,264),(0xfa,1008),
            (0xaa,32256),(0x2a,-32256)] {
            assert_eq!(decode_alaw(c),x);
            assert_eq!(encode_alaw(x),c);
        }
        for (x,a,m) in [(i16::MIN,0x2a,0),(i16::MAX,0xaa,0x80),(0,0xd5,0xff),
                         (-1,0x55,0x7f),(15,0xd5,0xfd),(-16,0x55,0x7d)] {
            assert_eq!((encode_alaw(x),encode_mulaw(x)),(a,m));
        }
    }

    #[test]
    fn exhaustive_codewords_and_monotonic_pcm16_quantization() {
        for code in u8::MIN..=u8::MAX {
            assert_eq!(encode_alaw(decode_alaw(code)), code);
            assert_eq!(encode_mulaw(decode_mulaw(code)), if code==0x7f {0xff} else {code});
        }
        let mut last = (i16::MIN,i16::MIN);
        for x in i16::MIN..=i16::MAX {
            let a=decode_alaw(encode_alaw(x)); let m=decode_mulaw(encode_mulaw(x));
            assert!(a>=last.0 && m>=last.1);
            // Outer bins saturate at +/-32256 and +/-32124, respectively.
            assert!(x.abs_diff(a)<=512 && x.abs_diff(m)<=644);
            last=(a,m);
        }
    }

    #[test]
    fn reference_policy_matches_exhaustive_nearest_decoder_oracle() {
        // Independent, deliberately slow exhaustive search over all decoded
        // levels, unlike the monotonic binary search in the production path.
        for law in [Law::A,Law::Mu] {
            let levels:Vec<_>=(0..=u8::MAX).map(|c| (c,i32::from(law.decode(c)))).collect();
            for x in i16::MIN..=i16::MAX {
                let v=i32::from(x).div_euclid(4)*4;
                let expected=levels.iter().filter(|(c,_)| (*c & 128 == 0) == (v<0))
                    .min_by_key(|(_,y)|((v-y).abs(),-y.abs())).unwrap().0;
                let actual = match law { Law::A=>encode_alaw_reference_pcm16(x), Law::Mu=>encode_mulaw_reference_pcm16(x) };
                assert_eq!(actual,expected);
            }
        }
        assert_eq!((encode_mulaw(-1),encode_mulaw_reference_pcm16(-1)),(0x7f,0x7e));
        assert_eq!((encode_alaw(-31744),encode_alaw_reference_pcm16(-31744)),(0x2b,0x2a));
    }

    fn cfg(law:Law,d:Direction) -> OpenConfig {
        let c=TimeBase::new(1,8000).unwrap();
        let s=StreamDesc::new(StreamId(3),Epoch(5),MediaKind::Audio,law.name(),StreamOptions{
            time_base:Some(c),
            params:Some(CodecParams{media:MediaParams::Audio(AudioParams{channels:Some(2),
                sample_rate_hz:Some(8000),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),
                ..CodecParams::unspecified(MediaKind::Audio)}),
            ..Default::default()
        }).unwrap();
        OpenConfig::new(s,d,BackendPolicy::Exact(Provider::NativeRust),1).unwrap()
    }
    fn packet(src:&[u8], annotations:PacketAnnotations) -> Packet {
        let base=TimeBase::new(1,8000).unwrap();
        Packet::new(StreamId(3),Epoch(5),SharedBytes::copy_from_slice(&MemoryBudget::new(src.len()),src).unwrap(),
            PacketHeader{pts:Some(Timestamp::new(-8,base)),duration:Some(Timestamp::new((src.len()/2) as i64,base)),
                         ..Default::default()},annotations).unwrap()
    }

    #[test]
    fn catalog_exercises_native_backpressure_timing_and_both_laws() {
        let mut b=CatalogBuilder::new(); register(&mut b,&MemoryBudget::new(4096)).unwrap();
        let cat=b.freeze(); assert_eq!(cat.descriptors().len(),4);
        for law in [Law::A,Law::Mu] {
            let dc=cfg(law,Direction::Decode); let ec=cfg(law,Direction::Encode);
            let d=cat.select(&dc).unwrap().open().unwrap();
            assert_eq!(d.capability.provider(),Provider::NativeRust);
            let Instance::Decode(mut dec)=d.instance else { panic!() };
            let Instance::Encode(mut enc)=cat.select(&ec).unwrap().open().unwrap().instance else { panic!() };
            let src: Vec<_>=(0..=u8::MAX).collect();
            let p=packet(&src,Default::default());
            assert!(matches!(dec.push(p.clone()).unwrap(),PushOutcome::Accepted));
            assert!(matches!(dec.push(p.clone()).unwrap(),PushOutcome::NeedOutput(_)));
            let PullOutcome::Item(frame)=dec.pull().unwrap() else { panic!() };
            assert_eq!((frame.epoch(),frame.stream(),frame.pts(),frame.duration()),
                       (p.epoch(),p.stream(),p.pts(),p.duration()));
            let Frame::Audio(a)=&frame else { panic!() };
            assert_eq!(a.desc().channels,ChannelLayout::Stereo);
            for (i,&code) in src.iter().enumerate(){assert_eq!(a.sample(i%2,i/2).unwrap(),law.decode(code));}
            assert!(matches!(enc.push(frame).unwrap(),PushOutcome::Accepted));
            enc.finish().unwrap();
            let PullOutcome::Item(q)=enc.pull().unwrap() else {panic!()};
            assert_eq!((q.pts(),q.dts(),q.duration()),(p.pts(),p.pts(),p.duration()));
            for (i,&x) in q.payload().as_slice().iter().enumerate() {
                let expected=if matches!(law,Law::Mu)&&i==0x7f {0xff} else {i as u8};
                assert_eq!(x,expected);
            }
            assert!(matches!(enc.pull().unwrap(),PullOutcome::Eof));
            dec.finish().unwrap(); assert!(matches!(dec.pull().unwrap(),PullOutcome::Eof));
        }
    }

    #[test]
    fn rejects_missing_or_inconsistent_timing_without_retaining_samples() {
        let c=cfg(Law::Mu,Direction::Decode);
        let b=MemoryBudget::new(8);
        let clock=TimeBase::new(1,8000).unwrap();
        let other=TimeBase::new(1,48000).unwrap();
        let pts=Some(Timestamp::new(-8,clock)); let dur=Some(Timestamp::new(1,clock));
        for (pt,d,expected) in [(None,dur,ErrorKind::Unsupported),(pts,None,ErrorKind::Unsupported),
            (pts,Some(Timestamp::new(2,clock)),ErrorKind::InvalidData),
            (Some(Timestamp::new(-48,other)),dur,ErrorKind::InvalidData)] {
            let mut builder=CatalogBuilder::new(); register(&mut builder,&b).unwrap();
            let cat=builder.freeze();
            let Instance::Decode(mut dec)=cat.select(&c).unwrap().open().unwrap().instance else {panic!()};
            let p=Packet::new(c.stream().id(),c.stream().epoch(),
                SharedBytes::copy_from_slice(&MemoryBudget::new(2),&[0xff,0x7f]).unwrap(),
                PacketHeader{pts:pt,duration:d,..Default::default()},Default::default()).unwrap();
            assert_eq!(dec.push(p).unwrap_err().error.kind,expected);
            assert_eq!(b.used(),0);
        }
    }

    #[test]
    fn invalid_or_unbudgeted_packet_returns_original_input() {
        for (size,available,tagged,expected) in [
            (3,4096,false,ErrorKind::InvalidData), (2050,8192,false,ErrorKind::ResourceLimit),
            (4,7,false,ErrorKind::ResourceLimit), (4,4096,true,ErrorKind::Unsupported)] {
            let mut b=CatalogBuilder::new(); let budget=MemoryBudget::new(available);
            register(&mut b,&budget).unwrap();
            let cat=b.freeze(); let c=cfg(Law::A,Direction::Decode);
            let Instance::Decode(mut dec)=cat.select(&c).unwrap().open().unwrap().instance else {panic!()};
            let mut tags=PacketAnnotations::default();
            if tagged {tags.push_side(SideData{kind:SideDataKind::SkipSamples,
                data:SharedBytes::copy_from_slice(&MemoryBudget::new(1),&[1]).unwrap()}).unwrap();}
            let p=packet(&vec![0;size],tags); let addr=p.payload().as_slice().as_ptr();
            let e=dec.push(p).unwrap_err();
            assert_eq!(e.error.kind,expected); assert_eq!(e.input.payload().as_slice().as_ptr(),addr);
            assert_eq!(budget.used(),0);
        }
    }
}
