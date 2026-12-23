//! Native packed PCM16LE for the isolated classic-WAV mono/stereo profile.
//! Each submission is exactly one bounded block with explicit sample-clock PTS
//! and duration. No buffering across packets, conversion, side-data guessing,
//! or fallback. Decode borrows the packet backing via SharedBytes; encode makes
//! an explicitly budgeted copy of the exact little-endian lanes.
use crate::wav::MAX_PCM_BLOCK_BYTES;
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::MediaParams;
use fm_core::provider::{
    Catalog, CatalogBuilder, DecodeFactory, Direction, EncodeFactory, Factory, OpenConfig, Support,
};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend, EncodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase, Timestamp};

const CODEC: &str = "pcm_s16le";

fn invalid(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, msg) }
fn unsupported(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, msg) }

#[derive(Clone, Copy)]
struct Format { rate: u32, layout: ChannelLayout, clock: TimeBase }

impl Format {
    fn probe(cfg: &OpenConfig, direction: Direction) -> Option<Self> {
        let s = cfg.stream();
        if cfg.direction() != direction || cfg.threads() != 1 || cfg.options().is_some()
            || s.kind() != MediaKind::Audio || s.codec_name() != CODEC
            || s.extradata().is_some() || !s.side_data().is_empty()
            || !s.metadata().is_empty() || s.codec_tag().is_some_and(|tag| tag != 1)
        { return None; }
        let params = s.params()?;
        let MediaParams::Audio(a) = &params.media else { return None };
        let rate = a.sample_rate_hz.filter(|v| (1..=384_000).contains(v))?;
        let clock = s.time_base()?;
        let layout = match a.channels? {
            1 => ChannelLayout::Mono, 2 => ChannelLayout::Stereo, _ => return None,
        };
        let bits_per_second = u64::from(rate) * layout.channels() as u64 * 16;
        if a.sample_id != Some(SampleId::S16Le) || a.packing != Some(SamplePacking::Interleaved)
            || (clock.num(), clock.den()) != (1,rate)
            || params.coding.profile.is_some() || params.coding.level.is_some()
            || params.coding.bitrate_bps.is_some_and(|b| b != bits_per_second)
        { return None; }
        Some(Self { rate, layout, clock })
    }

    fn count(self, bytes: usize) -> Result<usize> {
        if bytes > MAX_PCM_BLOCK_BYTES {
            return Err(MediaError::new(ErrorKind::ResourceLimit, "PCM block exceeds byte limit"));
        }
        let stride = 2 * self.layout.channels();
        if bytes == 0 || bytes % stride != 0 { return Err(invalid("empty or incomplete PCM sample frame")); }
        Ok(bytes / stride)
    }

    fn timing(self, pts: Option<Timestamp>, duration: Option<Timestamp>, samples: usize)
        -> Result<(Timestamp, Timestamp)>
    {
        let pts = pts.ok_or_else(|| unsupported("PCM block requires explicit PTS"))?;
        let duration = duration.ok_or_else(|| unsupported("PCM block requires explicit duration"))?;
        if pts.base() != self.clock || duration.base() != self.clock {
            return Err(invalid("PCM timestamp outside selected sample clock"));
        }
        if duration.ticks() != samples as i64 {
            return Err(invalid("PCM duration does not match the sample count"));
        }
        Ok((pts,duration))
    }

    fn decode(self, p: &Packet) -> Result<Frame> {
        if !p.side_data().is_empty() || !p.metadata().is_empty() {
            return Err(unsupported("PCM decoder does not project packet annotations"));
        }
        let flags = p.flags();
        if flags.corrupt || flags.discard { return Err(unsupported("marked corrupt/discard PCM block")); }
        let samples = self.count(p.payload().len())?;
        let (pts,duration) = self.timing(p.pts(),p.duration(),samples)?;
        if p.dts().is_some_and(|d| d != pts) {
            return Err(unsupported("PCM decode and presentation timestamps must coincide"));
        }
        // Position and the key flag are packet/container properties, not
        // decoded-frame metadata. PCM has no inter-packet decode dependency.
        let desc = AudioDesc { rate:self.rate, channels:self.layout, samples_per_channel:samples, packing:PcmLayout::Interleaved };
        let annotation = FrameAnnotations::new(Some(duration),Default::default())?;
        Ok(Frame::Audio(AudioFrame::with_annotations(p.stream(),p.epoch(),Some(pts),desc,p.payload().clone(),annotation)?))
    }

    fn encode(self, f:&Frame, budget: &MemoryBudget) -> Result<Packet> {
        let Frame::Audio(a) = f else { return Err(unsupported("PCM encoder requires audio")); };
        let d = a.desc();
        if d.rate != self.rate || d.channels != self.layout || d.packing != PcmLayout::Interleaved || a.format() != SampleId::S16Le {
            return Err(unsupported("audio frame does not match selected packed PCM16LE profile"));
        }
        if !f.annotations().side_data().is_empty() || !f.annotations().metadata().is_empty() {
            return Err(unsupported("PCM encoder does not project frame annotations"));
        }
        let samples = self.count(a.bytes().len())?;
        if d.samples_per_channel != samples { return Err(invalid("PCM descriptor sample count mismatch")); }
        let (pts,duration) = self.timing(f.pts(),f.duration(),samples)?;
        let payload = SharedBytes::copy_from_slice(budget,a.bytes())?;
        let header = PacketHeader { pts:Some(pts), duration:Some(duration), ..Default::default() };
        Packet::new(f.stream(),f.epoch(),payload,header,Default::default())
    }
}

/// A single output slot: admission and transformation are atomic. No temporary
/// output is allocated, and no input referenced, while the slot is occupied.
struct Slot<T,F> { pending:Option<T>, ended:bool, transform:F }
impl<T,F> Slot<T,F> {
    fn new(transform:F) -> Self { Self {pending:None, ended:false, transform} }
}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F> {
    fn submit(&mut self, input:&I) -> Result<SubmitStatus> {
        if self.ended { return Err(MediaError::new(ErrorKind::InvalidState,"PCM session is sealed")); }
        if self.pending.is_some() { return Ok(SubmitStatus::NeedOutput); }
        self.pending = Some((self.transform)(input)?);
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<O>> {
        Ok(match self.pending.take() {
            Some(o) => PullOutcome::Item(o), None if self.ended => PullOutcome::Eof, None => PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self) -> Result<()> { self.ended = true; Ok(()) }
    fn discard(&mut self, _:Epoch) -> Result<()> {
        self.pending = None; self.ended = false; Ok(())
    }
}

struct ReadPcm;
impl DecodeFactory for ReadPcm {
    fn probe(&self,cfg:&OpenConfig)->Result<Support> {
        Ok(if Format::probe(cfg,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})
    }
    fn open(&self,cfg:&OpenConfig)->Result<Box<DecodeBackend>> {
        let format=Format::probe(cfg,Direction::Decode).ok_or_else(||unsupported("unsupported PCM decode configuration"))?;
        Ok(Box::new(Slot::new(move |p:&Packet| format.decode(p))))
    }
}
struct WritePcm(MemoryBudget);
impl EncodeFactory for WritePcm {
    fn probe(&self,cfg:&OpenConfig)->Result<Support> {
        Ok(if Format::probe(cfg,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})
    }
    fn open(&self,cfg:&OpenConfig)->Result<Box<EncodeBackend>> {
        let format=Format::probe(cfg,Direction::Encode).ok_or_else(||unsupported("unsupported PCM encode configuration"))?;
        let budget=self.0.clone();
        Ok(Box::new(Slot::new(move |f:&Frame| format.encode(f,&budget))))
    }
}

/// A catalog containing only the two executable NativeRust PCM16LE operations.
/// The encode payload budget is shared by every session opened from it.
pub fn catalog(budget:MemoryBudget)->Result<Catalog> {
    let mut builder=CatalogBuilder::new();
    for (id,op,factory) in [
        ("native.pcm_s16le.decode",Operation::Decode,Factory::Decode(Box::new(ReadPcm))),
        ("native.pcm_s16le.encode",Operation::Encode,Factory::Encode(Box::new(WritePcm(budget)))),
    ] {
        let cap=Capability::new(id.into(),CODEC.into(),Vec::new(),MediaKind::Audio,op,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?;
        builder.register(cap,factory)?;
    }
    Ok(builder.freeze())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::codec::{Decoder,Encoder,PushOutcome};
    use fm_core::packet::{PacketAnnotations,SideData,SideDataKind,MetadataEntry,PacketFlags};
    use fm_core::params::{AudioParams,CodecParams};
    use fm_core::provider::{BackendPolicy,Instance};
    use fm_core::session::{GuardedDecoder,GuardedEncoder};
    use fm_core::stream::StreamOptions;
    use fm_core::{StreamDesc,StreamId};

    const ID: StreamId=StreamId(5);
    fn base()->TimeBase { TimeBase::new(1,48_000).unwrap() }
    fn t(n:i64)->Timestamp { Timestamp::new(n,base()) }
    fn bytes(data:&[u8])->SharedBytes {SharedBytes::copy_from_slice(&MemoryBudget::new(data.len()),data).unwrap()}
    fn opts(ch:u16)->StreamOptions {
        StreamOptions {time_base:Some(base()),params:Some(CodecParams {
            media:MediaParams::Audio(AudioParams {sample_rate_hz:Some(48_000),channels:Some(ch),
                sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()
        }),..Default::default()}
    }
    fn config(op:Direction, options:StreamOptions, policy:BackendPolicy, threads:u16)->OpenConfig {
        OpenConfig::new(StreamDesc::new(ID,Epoch(0),MediaKind::Audio,CODEC,options).unwrap(),op,policy,threads).unwrap()
    }
    fn native()->BackendPolicy { BackendPolicy::Exact(Provider::NativeRust) }
    fn decoder(c:&Catalog, ch:u16)->GuardedDecoder {
        let cfg=config(Direction::Decode,opts(ch),native(),1);
        let Instance::Decode(d)=c.select(&cfg).unwrap().open().unwrap().instance else { panic!("no decoder") }; d
    }
    fn encoder(c:&Catalog, ch:u16)->GuardedEncoder {
        let cfg=config(Direction::Encode,opts(ch),native(),1);
        let Instance::Encode(e)=c.select(&cfg).unwrap().open().unwrap().instance else { panic!("no encoder") }; e
    }
    fn header(n:i64)->PacketHeader { PacketHeader {pts:Some(t(-7)),duration:Some(t(n)),..Default::default()} }
    fn packet(e:u64, data:&[u8], n:i64)->Packet {
        Packet::new(ID,Epoch(e),bytes(data),header(n),Default::default()).unwrap()
    }
    fn frame(e:u64, a:PacketAnnotations, packing:PcmLayout)->Frame {
        Frame::Audio(AudioFrame::with_annotations(ID,Epoch(e),Some(t(-7)),
            AudioDesc{rate:48_000,channels:ChannelLayout::Stereo,samples_per_channel:1,packing},bytes(&[0x12,0x80,0xff,0x7f]),
            FrameAnnotations::new(Some(t(1)),a).unwrap()).unwrap())
    }
    fn tag()->PacketAnnotations {
        let mut a=PacketAnnotations::default();
        a.push_tag(MetadataEntry{namespace:*b"test",key:bytes(b"x"),value:bytes(b"")}).unwrap(); a
    }

    #[test]
    fn catalog_rejects_nonmatching_clock_threads_formats_and_unavailable_backend() {
        let cat=catalog(MemoryBudget::new(128)).unwrap();
        assert_eq!(cat.descriptors().len(),2);
        for direction in [Direction::Encode,Direction::Decode] {
            let one=config(direction,opts(1),native(),1);
            let chosen=cat.select(&one).unwrap().capability();
            assert_eq!(chosen.provider(),Provider::NativeRust);
            assert_eq!(chosen.name(),CODEC);
            let mut noclock=opts(2);noclock.time_base=None;
            let mut wrongclock=opts(2);wrongclock.time_base=Some(TimeBase::new(1,44100).unwrap());
            let mut badparams=opts(2);badparams.params=None;
            let mut badpacking=opts(2);
            let MediaParams::Audio(a)=&mut badpacking.params.as_mut().unwrap().media else {unreachable!()};
            a.packing=Some(SamplePacking::Planar);
            let mut extra=opts(2);extra.extradata=Some(bytes(b"config"));
            for (s,p,n) in [(opts(3),native(),1),(opts(2),native(),2),(opts(1),BackendPolicy::Exact(Provider::External),1),
                (noclock,native(),1),(wrongclock,native(),1),(badparams,native(),1),(badpacking,native(),1),(extra,native(),1)]
            {
                let c=config(direction,s,p,n);
                assert_eq!(cat.select(&c).err().unwrap().kind,ErrorKind::Unsupported);
            }
        }
    }

    #[test]
    fn native_round_trip_decodes_shared_bytes_and_encodes_budgeted_exact_pcm() {
        let budget=MemoryBudget::new(8);
        let cat=catalog(budget.clone()).unwrap();
        let data=[0xff,0x7f,0x00,0x80,0x00,0x00,0xff,0xff];
        let mut d=decoder(&cat,2);
        let p=packet(0,&data,2);
        let ptr=p.payload().as_slice().as_ptr();
        assert!(matches!(d.push(p),Ok(PushOutcome::Accepted)));
        d.finish().unwrap();
        let PullOutcome::Item(frame)=d.pull().unwrap() else {panic!("missing frame")};
        let Frame::Audio(a)=&frame else {panic!("not audio")};
        assert_eq!(a.bytes().as_ptr(),ptr);
        assert_eq!((a.sample(0,0).unwrap(),a.sample(1,0).unwrap(),a.sample(1,1).unwrap()),(32767,-32768,-1));
        assert_eq!((frame.pts(),frame.duration()),(Some(t(-7)),Some(t(2))));
        assert_eq!(budget.used(),0);
        assert!(matches!(d.pull(),Ok(PullOutcome::Eof)));
        let mut e=encoder(&cat,2);
        assert!(matches!(e.push(frame.clone()),Ok(PushOutcome::Accepted)));
        e.finish().unwrap();
        let PullOutcome::Item(out)=e.pull().unwrap() else {panic!("missing packet")};
        assert_ne!(out.payload().as_slice().as_ptr(),ptr);
        assert_eq!(out.payload().as_slice(),&data);
        assert_eq!((out.pts(),out.duration(),out.dts()),(frame.pts(),frame.duration(),None));
        assert_eq!((out.stream(),out.epoch()),(ID,Epoch(0)));
        assert_eq!(budget.used(),8);
        assert!(matches!(e.pull(),Ok(PullOutcome::Eof)));
        drop(out); assert_eq!(budget.used(),0);
    }

    #[test]
    fn one_slot_backpressures_without_copy_or_loss_and_resets_to_new_epoch() {
        let budget=MemoryBudget::new(4);
        let cat=catalog(budget.clone()).unwrap();
        let mut d=decoder(&cat,1);
        let p=packet(0,&[0,1],1);
        assert!(matches!(d.pull(),Ok(PullOutcome::NeedInput)));
        assert!(matches!(d.push(p.clone()),Ok(PushOutcome::Accepted)));
        let ptr=p.payload().as_slice().as_ptr();
        let Ok(PushOutcome::NeedOutput(again))=d.push(p) else {panic!("lost packet")};
        assert_eq!(ptr,again.payload().as_slice().as_ptr());
        d.reset(Epoch(1)).unwrap(); assert!(matches!(d.pull(),Ok(PullOutcome::NeedInput)));
        assert_eq!(d.push(again).unwrap_err().error.kind,ErrorKind::InvalidState);
        assert!(matches!(d.push(packet(1,&[0,4],1)),Ok(PushOutcome::Accepted)));
        let mut e=encoder(&cat,2);
        let f=frame(0,Default::default(),PcmLayout::Interleaved);
        assert!(matches!(e.push(f.clone()),Ok(PushOutcome::Accepted)));
        let Frame::Audio(a)=&f else {unreachable!()};let ptr=a.bytes().as_ptr();
        let Ok(PushOutcome::NeedOutput(again))=e.push(f) else {panic!("lost frame")};
        let Frame::Audio(a)=&again else {unreachable!()};assert_eq!(a.bytes().as_ptr(),ptr);
        assert_eq!(budget.used(),4);
        let PullOutcome::Item(held)=e.pull().unwrap() else {panic!("missing output")};
        // The outstanding downstream owner consumes the budget even after pull.
        let fail=e.push(again).unwrap_err();assert_eq!(fail.error.kind,ErrorKind::ResourceLimit);
        let Frame::Audio(a)=fail.input else {unreachable!()};assert_eq!(a.bytes().as_ptr(),ptr);
        drop(held);assert_eq!(budget.used(),0);
        e.reset(Epoch(2)).unwrap();assert!(matches!(e.pull(),Ok(PullOutcome::NeedInput)));
        assert!(matches!(e.push(frame(2,Default::default(),PcmLayout::Interleaved)),Ok(PushOutcome::Accepted)));
        e.reset(Epoch(3)).unwrap();assert_eq!(budget.used(),0);
    }

    #[test]
    fn decode_rejects_bad_extents_clock_duration_flags_and_even_empty_side_data() {
        let c=catalog(MemoryBudget::new(0)).unwrap();
        let good=header(1);
        let mut side=PacketAnnotations::default();
        side.push_side(SideData{kind:SideDataKind::SkipSamples,data:bytes(&[])}).unwrap();
        for (h,a,v,kind) in [
            (good,Default::default(),vec![],ErrorKind::InvalidData),
            (good,Default::default(),vec![0;2],ErrorKind::InvalidData),
            (good,Default::default(),vec![0;4100],ErrorKind::ResourceLimit),
            (header(2),Default::default(),vec![0;4],ErrorKind::InvalidData),
            (PacketHeader{pts:None,..good},Default::default(),vec![0;4],ErrorKind::Unsupported),
            (PacketHeader{duration:None,..good},Default::default(),vec![0;4],ErrorKind::Unsupported),
            (PacketHeader{pts:Some(Timestamp::new(0,TimeBase::new(1,1000).unwrap())),..good},Default::default(),vec![0;4],ErrorKind::InvalidData),
            (PacketHeader{dts:Some(t(2)),..good},Default::default(),vec![0;4],ErrorKind::Unsupported),
            (PacketHeader{flags:PacketFlags{corrupt:true,..Default::default()},..good},Default::default(),vec![0;4],ErrorKind::Unsupported),
            (good,tag(),vec![0;4],ErrorKind::Unsupported),
            (good,side,vec![0;4],ErrorKind::Unsupported)
        ] {
            let mut d=decoder(&c,2);let p=Packet::new(ID,Epoch(0),bytes(&v),h,a).unwrap();
            let ptr=p.payload().as_slice().as_ptr();
            let err=d.push(p).unwrap_err(); assert_eq!(err.error.kind,kind);
            assert_eq!(err.input.payload().as_slice().as_ptr(),ptr);
        }
        let mut d=decoder(&c,2);assert!(matches!(d.push(packet(0,&[0;4096],1024)),Ok(PushOutcome::Accepted)));
    }

    #[test]
    fn encode_does_not_drop_annotations_or_reinterpret_planar_audio() {
        let budget=MemoryBudget::new(4);
        let c=catalog(budget.clone()).unwrap();
        for f in [frame(0,tag(),PcmLayout::Interleaved),frame(0,Default::default(),PcmLayout::Planar)] {
            let mut e=encoder(&c,2);
            let Frame::Audio(a)=&f else {unreachable!()};let ptr=a.bytes().as_ptr();
            let err=e.push(f).unwrap_err();assert_eq!(err.error.kind,ErrorKind::Unsupported);
            let Frame::Audio(a)=err.input else {unreachable!()};assert_eq!(a.bytes().as_ptr(),ptr);
            assert_eq!(budget.used(),0);
        }
    }
}
