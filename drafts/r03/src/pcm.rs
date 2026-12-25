//! Native packed PCM wire profiles. Reordering bytes or toggling the offset-binary sign bit never evaluates floating-point lanes.
use crate::MAX_PACKET_BYTES;
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::MediaParams;
use fm_core::provider::{
    CatalogBuilder, DecodeFactory, Direction, EncodeFactory, Factory, OpenConfig, Support,
};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend, EncodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase, Timestamp};

fn name(sample: SampleId) -> &'static str {
    match sample {
        SampleId::U8 => "pcm_u8", SampleId::S16Le => "pcm_s16le",
        SampleId::S16Be => "pcm_s16be", SampleId::S24Le => "pcm_s24le",
        SampleId::S32Le => "pcm_s32le", SampleId::F32Le => "pcm_f32le",
        SampleId::F64Le => "pcm_f64le", SampleId::S64Le => "pcm_s64le",
    }
}

#[derive(Clone, Copy)]
struct Wire { codec: &'static str, sample: SampleId, reverse: bool, flip_sign: bool, planar: bool }
impl Wire {
    fn native(sample: SampleId) -> Self { Self { codec:name(sample), sample, reverse:false, flip_sign:false, planar:false } }
    fn daud(self)->bool { self.codec=="pcm_s24daud" }
    fn vidc(self)->bool { self.codec=="pcm_vidc" }
    fn coded_bytes(self)->usize { if self.daud(){3}else if self.vidc(){1}else{usize::from(self.sample.lane().bytes)} }
    fn transform(self, bytes:&mut [u8], encode:bool) {
        let n=usize::from(self.sample.lane().bytes);
        for lane in bytes.chunks_exact_mut(n) {
            // Offset binary <-> two's complement toggles precisely the sign bit.
            if encode && self.flip_sign { lane[n-1] ^= 0x80; }
            if self.reverse { lane.reverse(); }
            if !encode && self.flip_sign { lane[n-1] ^= 0x80; }
        }
    }
}
const PLANAR: [Wire;5] = [
    Wire { codec:"pcm_s8_planar", sample:SampleId::U8, reverse:false, flip_sign:true, planar:true },
    Wire { codec:"pcm_s16le_planar", sample:SampleId::S16Le, reverse:false, flip_sign:false, planar:true },
    Wire { codec:"pcm_s16be_planar", sample:SampleId::S16Le, reverse:true, flip_sign:false, planar:true },
    Wire { codec:"pcm_s24le_planar", sample:SampleId::S24Le, reverse:false, flip_sign:false, planar:true },
    Wire { codec:"pcm_s32le_planar", sample:SampleId::S32Le, reverse:false, flip_sign:false, planar:true },
];
const EXTRA: [Wire;18] = [
    Wire { codec:"pcm_f16le", sample:SampleId::F32Le, reverse:false, flip_sign:false, planar:false },
    Wire { codec:"pcm_f24le", sample:SampleId::F32Le, reverse:false, flip_sign:false, planar:false },
    Wire { codec:"pcm_lxf", sample:SampleId::S32Le, reverse:false, flip_sign:false, planar:false },
    Wire { codec:"pcm_sga", sample:SampleId::U8, reverse:false, flip_sign:false, planar:false },
    Wire { codec:"pcm_vidc", sample:SampleId::S16Le, reverse:false, flip_sign:false, planar:false },
    Wire { codec:"pcm_s24daud", sample:SampleId::S16Le, reverse:false, flip_sign:false, planar:false },
    Wire { codec:"pcm_s64be", sample:SampleId::S64Le, reverse:true, flip_sign:false, planar:false },
    Wire { codec:"pcm_s8", sample:SampleId::U8, reverse:false, flip_sign:true, planar:false },
    Wire { codec:"pcm_s24be", sample:SampleId::S24Le, reverse:true, flip_sign:false, planar:false },
    Wire { codec:"pcm_s32be", sample:SampleId::S32Le, reverse:true, flip_sign:false, planar:false },
    Wire { codec:"pcm_f32be", sample:SampleId::F32Le, reverse:true, flip_sign:false, planar:false },
    Wire { codec:"pcm_f64be", sample:SampleId::F64Le, reverse:true, flip_sign:false, planar:false },
    Wire { codec:"pcm_u16le", sample:SampleId::S16Le, reverse:false, flip_sign:true, planar:false },
    Wire { codec:"pcm_u16be", sample:SampleId::S16Le, reverse:true, flip_sign:true, planar:false },
    Wire { codec:"pcm_u24le", sample:SampleId::S24Le, reverse:false, flip_sign:true, planar:false },
    Wire { codec:"pcm_u24be", sample:SampleId::S24Le, reverse:true, flip_sign:true, planar:false },
    Wire { codec:"pcm_u32le", sample:SampleId::S32Le, reverse:false, flip_sign:true, planar:false },
    Wire { codec:"pcm_u32be", sample:SampleId::S32Le, reverse:true, flip_sign:true, planar:false },
];
/// VIDC: sign in bit 0, seven magnitude bits arranged in eight segments.
fn decode_vidc(code:u8)->i16 {
    let magnitude=i32::from(code>>1);
    let segment=magnitude>>4;
    let low=magnitude&15;
    let level=132*((1<<segment)-1) + (low*(8<<segment));
    if code&1==0{level as i16}else{-level as i16}
}
/// Invert the monotonic VIDC reconstruction levels by nearest magnitude;
/// ties choose the lower magnitude and both silence signs encode to 0.
/// Acorn VIDC data sheet, printed p.33 (PDF p.37): 8 chords x 16 steps, signed logarithmic DAC.
/// https://chrisacorns.computinghistory.org.uk/docs/Acorn/Misc/Acorn_VIDC_Datasheet.pdf
/// The frozen FFmpeg 9.1 encoder emits pathological codes (including 0xff
/// for zero input), so qualification uses its decoder, not encoder bytes.
fn encode_vidc(sample:i16)->u8 {
    let magnitude=i32::from(sample).abs();
    let level=|i:u8| i32::from(decode_vidc(i<<1));
    let (mut lo,mut hi)=(0u8,127u8);
    while lo<hi {
        let mid=lo+(hi-lo)/2;
        if level(mid)<magnitude {lo=mid+1;}else{hi=mid;}
    }
    let i=if lo>0 && (magnitude-level(lo-1)).abs()<=(magnitude-level(lo)).abs(){lo-1}else{lo};
    (i<<1)|u8::from(i!=0 && sample<0)
}
fn invalid(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, msg) }
fn unsupported(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, msg) }

#[derive(Clone, Copy)]
struct Format { wire:Wire, sample: SampleId, rate: u32, layout: ChannelLayout, clock: TimeBase }

impl Format {
    fn probe(cfg: &OpenConfig, direction: Direction, wire: Wire) -> Option<Self> {
        let sample=wire.sample;
        let s = cfg.stream();
        if cfg.direction() != direction || cfg.threads() != 1 || cfg.options().is_some()
            || s.kind() != MediaKind::Audio || s.codec_name() != wire.codec
            || s.extradata().is_some() || !s.side_data().is_empty()
            || !s.metadata().is_empty() || s.codec_tag().is_some()
        { return None; }
        let params = s.params()?;
        let MediaParams::Audio(a) = &params.media else { return None };
        let rate = a.sample_rate_hz.filter(|v| (1..=384_000).contains(v))?;
        if (wire.codec=="pcm_sga" && !matches!(rate,8000|22050|44100|48000))
            || (wire.codec=="pcm_lxf" && !matches!(rate,32000|44100|48000))
            || (matches!(wire.codec,"pcm_f16le"|"pcm_f24le") && !matches!(rate,22050|44100|48000|96000)) {return None;}
        let clock = s.time_base()?;
        let layout = match a.channels? {
            1 => ChannelLayout::Mono, 2 => ChannelLayout::Stereo, _ => return None,
        };
        let bits_per_second = u64::from(rate) * layout.channels() as u64 * if wire.codec=="pcm_lxf" {20} else {wire.coded_bytes() as u64 * 8};
        if a.sample_id != Some(sample) || a.packing != Some(SamplePacking::Interleaved)
            || (clock.num(), clock.den()) != (1,rate)
            || params.coding.profile.is_some() || params.coding.level.is_some()
            || params.coding.bitrate_bps.is_some_and(|b| b != bits_per_second)
        { return None; }
        Some(Self { wire, sample, rate, layout, clock })
    }

    fn count(self, bytes: usize, coded:bool) -> Result<usize> {
        if bytes > MAX_PACKET_BYTES {
            return Err(MediaError::new(ErrorKind::ResourceLimit, "PCM block exceeds byte limit"));
        }
        if coded && self.wire.codec=="pcm_lxf" {
            let group=5*self.layout.channels();
            if bytes==0 || bytes%group!=0{return Err(invalid("LXF requires channel planes of whole 5-byte pairs"));}
            if bytes/5*8>MAX_PACKET_BYTES{return Err(MediaError::new(ErrorKind::ResourceLimit,"LXF decoded block exceeds byte limit"));}
            return Ok(bytes/group*2);
        }
        let stride = (if coded {self.wire.coded_bytes()} else {usize::from(self.sample.lane().bytes)}) * self.layout.channels();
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

    /// Reorder a whole validated packet, never the entire stream. Input and
    /// output are distinct byte slices; only the output is allocated.
    fn project(self, input:&[u8], output:&mut [u8], samples:usize, encode:bool) {
        let wire=self.wire;
        let channels=self.layout.channels();
        let n=usize::from(self.sample.lane().bytes);
        if wire.planar && channels>1 {
            for t in 0..samples {
                for c in 0..channels {
                    let packed=(t*channels+c)*n;
                    let plane=(c*samples+t)*n;
                    let (from,to)=if encode {(packed,plane)} else {(plane,packed)};
                    output[to..to+n].copy_from_slice(&input[from..from+n]);
                }
            }
        }
        // If no transpose was needed, output already contains an exact copy.
        if wire.reverse || wire.flip_sign { wire.transform(output,encode); }
    }

    fn decode(self, p: &Packet, budget:&MemoryBudget) -> Result<Frame> {
        if !p.side_data().is_empty() || !p.metadata().is_empty() {
            return Err(unsupported("PCM decoder does not project packet annotations"));
        }
        let flags = p.flags();
        if flags.corrupt || flags.discard { return Err(unsupported("marked corrupt/discard PCM block")); }
        let samples = self.count(p.payload().len(),true)?;
        let (pts,duration) = self.timing(p.pts(),p.duration(),samples)?;
        if p.dts().is_some_and(|d| d != pts) {
            return Err(unsupported("PCM decode and presentation timestamps must coincide"));
        }
        // Position and the key flag are packet/container properties, not
        // decoded-frame metadata. PCM has no inter-packet decode dependency.
        let desc = AudioDesc { rate:self.rate, channels:self.layout, samples_per_channel:samples, packing:PcmLayout::Interleaved };
        let annotation = FrameAnnotations::new(Some(duration),Default::default())?;
        let mut data=p.payload().clone();
        if self.wire.daud() {
            let mut raw=[0u8;MAX_PACKET_BYTES];
            let len=samples*self.layout.channels()*2;
            for (wire,lane) in p.payload().as_slice().chunks_exact(3).zip(raw[..len].chunks_exact_mut(2)) {
                if wire[0]&0xf0!=0 || wire[2]&0x0f!=0 {return Err(unsupported("DAUD nonzero auxiliary bits"))}
                let u=u32::from_be_bytes([0,wire[0],wire[1],wire[2]]);
                lane.copy_from_slice(&((u>>4) as u16).reverse_bits().to_le_bytes());
            }
            data=SharedBytes::copy_from_slice(budget,&raw[..len])?;
        } else if self.wire.codec=="pcm_lxf" {
            // Each channel plane contains pairs of little-endian 20-bit words.
            // Expand by repeating the high 12 bits into the low 12 bits.
            let ch=self.layout.channels();
            let mut out=[0u8;MAX_PACKET_BYTES];
            for (c,plane) in p.payload().as_slice().chunks_exact(samples/2*5).enumerate() {
                for (pair,w) in plane.chunks_exact(5).enumerate() {
                    let bits=u64::from_le_bytes([w[0],w[1],w[2],w[3],w[4],0,0,0]);
                    for j in 0..2 {
                        let v=((bits>>(20*j))&0xfffff) as u32;
                        let at=((2*pair+j)*ch+c)*4;
                        out[at..at+4].copy_from_slice(&((v<<12)|(v>>8)).to_le_bytes());
                    }
                }
            }
            data=SharedBytes::copy_from_slice(budget,&out[..samples*ch*4])?;
        } else if matches!(self.wire.codec,"pcm_f16le"|"pcm_f24le") {
            // Cool Edit legacy 16.8/24.0 unnormalized IEEE float. The
            // actual wire uses 32-bit lanes. Normalize to the standard float
            // PCM reference amplitude. Verified using authored RIFF/WAVE
            // wrappers (Adobe legacy format description, not FFmpeg code).
            // Special values are excluded from this finite PCM profile.
            let scale=if self.wire.codec=="pcm_f16le"{1.0f32/32768.0}else{1.0f32/8388608.0};
            for lane in data.make_mut_in(budget)?.chunks_exact_mut(4){
                let x=f32::from_le_bytes(lane.try_into().unwrap());
                if !x.is_finite(){return Err(unsupported("legacy PCM float nonfinite lane"));}
                lane.copy_from_slice(&(x*scale).to_le_bytes());
            }
        } else if self.wire.codec=="pcm_sga" {
            // Sign-magnitude; both 0x00 and 0x80 represent silence.
            for v in data.make_mut_in(budget)? {
                let m=*v & 127; *v=if *v<128 {128+m} else {128-m};
            }
        } else if self.wire.vidc() {
            let len=samples*self.layout.channels()*2;
            if len>MAX_PACKET_BYTES{return Err(MediaError::new(ErrorKind::ResourceLimit,"VIDC decoded block exceeds byte limit"))}
            let mut raw=[0u8;MAX_PACKET_BYTES];
            for (&code,lane) in p.payload().as_slice().iter().zip(raw[..len].chunks_exact_mut(2)) {
                lane.copy_from_slice(&decode_vidc(code).to_le_bytes());
            }
            data=SharedBytes::copy_from_slice(budget,&raw[..len])?;
        } else if self.wire.reverse || self.wire.flip_sign || (self.wire.planar && self.layout.channels()>1) { self.project(p.payload().as_slice(),data.make_mut_in(budget)?,samples,false); }
        Ok(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),desc,self.sample,data,annotation)?))
    }

    fn encode(self, f:&Frame, budget: &MemoryBudget) -> Result<Packet> {
        let Frame::Audio(a) = f else { return Err(unsupported("PCM encoder requires audio")); };
        let d = a.desc();
        if d.rate != self.rate || d.channels != self.layout || d.packing != PcmLayout::Interleaved || a.format() != self.sample {
            return Err(unsupported("audio frame does not match selected packed PCM profile"));
        }
        if !f.annotations().side_data().is_empty() || !f.annotations().metadata().is_empty() {
            return Err(unsupported("PCM encoder does not project frame annotations"));
        }
        let samples = self.count(a.bytes().len(),false)?;
        if d.samples_per_channel != samples { return Err(invalid("PCM descriptor sample count mismatch")); }
        let (pts,duration) = self.timing(f.pts(),f.duration(),samples)?;
        let mut payload = if self.wire.daud(){
            let len=samples*self.layout.channels()*3;
            if len>MAX_PACKET_BYTES{return Err(MediaError::new(ErrorKind::ResourceLimit,"DAUD coded block exceeds byte limit"))}
            let mut wire=[0u8;MAX_PACKET_BYTES];
            for (lane,out) in a.bytes().chunks_exact(2).zip(wire[..len].chunks_exact_mut(3)) {
                let v=u32::from(u16::from_le_bytes([lane[0],lane[1]]).reverse_bits())<<4;
                out.copy_from_slice(&v.to_be_bytes()[1..]);
            }
            SharedBytes::copy_from_slice(budget,&wire[..len])?
        }else if self.wire.vidc(){
            let len=samples*self.layout.channels();
            let mut wire=[0u8;MAX_PACKET_BYTES];
            for (lane,out) in a.bytes().chunks_exact(2).zip(&mut wire[..len]) {
                *out=encode_vidc(i16::from_le_bytes([lane[0],lane[1]]));
            }
            SharedBytes::copy_from_slice(budget,&wire[..len])?
        }else{SharedBytes::copy_from_slice(budget,a.bytes())?};
        if self.wire.reverse || self.wire.flip_sign || (self.wire.planar && self.layout.channels()>1) { self.project(a.bytes(),payload.make_mut_in(budget)?,samples,true); }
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


struct PcmFactory { wire: Wire, budget: MemoryBudget }
impl PcmFactory {
    fn support(&self, cfg: &OpenConfig, direction: Direction) -> Result<Support> {
        Ok(if Format::probe(cfg, direction, self.wire).is_some() {
            Support::Supported
        } else {
            Support::Unsupported
        })
    }
}
impl DecodeFactory for PcmFactory {
    fn probe(&self,cfg:&OpenConfig)->Result<Support> { self.support(cfg,Direction::Decode) }
    fn open(&self,cfg:&OpenConfig)->Result<Box<DecodeBackend>> {
        let f=Format::probe(cfg,Direction::Decode,self.wire)
            .ok_or_else(||unsupported("unsupported PCM decode configuration"))?;
        let budget=self.budget.clone();
        Ok(Box::new(Slot::new(move |p:&Packet| f.decode(p,&budget))))
    }
}
impl EncodeFactory for PcmFactory {
    fn probe(&self,cfg:&OpenConfig)->Result<Support> { self.support(cfg,Direction::Encode) }
    fn open(&self,cfg:&OpenConfig)->Result<Box<EncodeBackend>> {
        let f=Format::probe(cfg,Direction::Encode,self.wire)
            .ok_or_else(||unsupported("unsupported PCM encode configuration"))?;
        let budget=self.budget.clone();
        Ok(Box::new(Slot::new(move |input:&Frame| f.encode(input,&budget))))
    }
}

/// Register independent native PCM directions. The caller should discard
/// the unfinished builder on any error. All encoder sessions share this budget.
pub fn register(builder:&mut CatalogBuilder, budget:&MemoryBudget)->Result<()> {
    for wire in SampleId::ALL.into_iter().map(Wire::native).chain(EXTRA).chain(PLANAR) {
        let codec=wire.codec;
        for (dir,op) in [("decode",Operation::Decode),("encode",Operation::Encode)] {
            if matches!(wire.codec,"pcm_lxf"|"pcm_sga"|"pcm_f16le"|"pcm_f24le") && op==Operation::Encode {continue;}
            let f=PcmFactory{wire,budget:budget.clone()};
            let factory=if op==Operation::Decode {Factory::Decode(Box::new(f))} else {Factory::Encode(Box::new(f))};
            let cap=Capability::new(format!("native.{codec}.{dir}"),codec.into(),Vec::new(),
                MediaKind::Audio,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),
                0,Availability::DeclaredAvailable)?;
            builder.register(cap,factory)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::codec::{Decoder,Encoder,PushOutcome};
    use fm_core::frame::SampleValue;
    use fm_core::packet::{PacketAnnotations,SideData,SideDataKind};
    use fm_core::params::{AudioParams,CodecParams};
    use fm_core::provider::{BackendPolicy,Catalog,Instance};
    use fm_core::session::{GuardedDecoder,GuardedEncoder};
    use fm_core::stream::StreamOptions;
    use fm_core::{StreamDesc,StreamId};

    const ID: StreamId=StreamId(2);
    const RATE:u32=48_000;
    fn base()->TimeBase { TimeBase::new(1,RATE).unwrap() }
    fn t(n:i64)->Timestamp { Timestamp::new(n,base()) }
    fn bytes(data:&[u8])->SharedBytes {SharedBytes::copy_from_slice(&MemoryBudget::new(data.len()),data).unwrap()}
    fn catalog(budget:&MemoryBudget)->Catalog {
        let mut b=CatalogBuilder::new();register(&mut b,budget).unwrap();b.freeze()
    }
    fn options(sample:SampleId, ch:u16)->StreamOptions {
        StreamOptions {time_base:Some(base()),params:Some(CodecParams {
            media:MediaParams::Audio(AudioParams {sample_rate_hz:Some(RATE),channels:Some(ch),
                sample_id:Some(sample),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()
        }),..Default::default()}
    }
    fn config(direction:Direction, name:&str, options:StreamOptions)->OpenConfig {
        OpenConfig::new(StreamDesc::new(ID,Epoch(0),MediaKind::Audio,name,options).unwrap(),direction,
            BackendPolicy::Exact(Provider::NativeRust),1).unwrap()
    }
    fn decoder(c:&Catalog, sample:SampleId, ch:u16)->GuardedDecoder {
        let cfg=config(Direction::Decode,name(sample),options(sample,ch));
        let Instance::Decode(d)=c.select(&cfg).unwrap().open().unwrap().instance else { panic!("no decoder") }; d
    }
    fn encoder(c:&Catalog, sample:SampleId, ch:u16)->GuardedEncoder {
        let cfg=config(Direction::Encode,name(sample),options(sample,ch));
        let Instance::Encode(e)=c.select(&cfg).unwrap().open().unwrap().instance else { panic!("no encoder") }; e
    }
    fn packet(epoch:u64,data:&[u8],n:i64)->Packet {
        Packet::new(ID,Epoch(epoch),bytes(data),PacketHeader{pts:Some(t(-90)),duration:Some(t(n)),..Default::default()},Default::default()).unwrap()
    }
    fn bits(v:SampleValue)->u64 {
        match v {
            SampleValue::U8(v)=>u64::from(v), SampleValue::I16(v)=>v as i64 as u64,
            SampleValue::I24(v)|SampleValue::I32(v)=>v as i64 as u64,
            SampleValue::F32(v)=>u64::from(v.to_bits()),SampleValue::F64(v)=>v.to_bits(), SampleValue::I64(v)=>v as u64,
        }
    }

    #[test]
    fn separate_public_directions_and_exact_codec_sample_matching() {
        let c=catalog(&MemoryBudget::new(128));
        let rows=[("pcm_u8",SampleId::U8),("pcm_s16le",SampleId::S16Le),("pcm_s16be",SampleId::S16Be),
            ("pcm_s24le",SampleId::S24Le),("pcm_s32le",SampleId::S32Le),("pcm_f32le",SampleId::F32Le),
            ("pcm_f64le",SampleId::F64Le),("pcm_s64le",SampleId::S64Le)];
        assert_eq!(c.descriptors().len(),58);
        for (codec,sample) in rows.into_iter().chain(EXTRA.into_iter().chain(PLANAR).map(|w|(w.codec,w.sample))) {
            for (dir,op) in [(Direction::Encode,Operation::Encode),(Direction::Decode,Operation::Decode)] {
                let cfg=config(dir,codec,options(sample,2));
                if matches!(codec,"pcm_sga"|"pcm_lxf"|"pcm_f16le"|"pcm_f24le") && dir==Direction::Encode{
                    assert_eq!(c.select(&cfg).err().unwrap().kind,ErrorKind::Unsupported);continue;
                }
                let sel=c.select(&cfg).unwrap();
                assert_eq!((sel.capability().operation(),sel.capability().provider()),(op,Provider::NativeRust));
                let wrong=if sample==SampleId::U8 { SampleId::S16Le } else { SampleId::U8 };
                let cfg=config(dir,codec,options(wrong,2));
                assert_eq!(c.select(&cfg).err().unwrap().kind,ErrorKind::Unsupported);
                let mut opts=options(sample,1);opts.time_base=None;
                assert_eq!(c.select(&config(dir,codec,opts)).err().unwrap().kind,ErrorKind::Unsupported);
            }
        }
    }

    #[test]
    fn legacy_float_normalization_and_special_reject() {
        let c=catalog(&MemoryBudget::new(64));
        for (codec,scale) in [("pcm_f16le",32768.0f32),("pcm_f24le",8388608.0f32)] {
            let cfg=config(Direction::Decode,codec,options(SampleId::F32Le,1));
            let Instance::Decode(mut d)=c.select(&cfg).unwrap().open().unwrap().instance else { panic!() };
            let data=[scale,-scale,-0.0,scale/2.0].into_iter().flat_map(f32::to_le_bytes).collect::<Vec<_>>();
            assert!(matches!(d.push(packet(0,&data,4)),Ok(PushOutcome::Accepted)));
            let PullOutcome::Item(Frame::Audio(a))=d.pull().unwrap() else { panic!() };
            assert_eq!(a.bytes(),[1.0f32,-1.0,-0.0,0.5].into_iter().flat_map(f32::to_le_bytes).collect::<Vec<_>>());
            assert_eq!(d.push(packet(0,&f32::INFINITY.to_le_bytes(),1)).unwrap_err().error.kind,ErrorKind::Unsupported);
        }
    }

    #[test]
    fn sga_signed_zero_and_symmetric_extrema() {
        let c=catalog(&MemoryBudget::new(32));
        let cfg=config(Direction::Decode,"pcm_sga",options(SampleId::U8,1));
        let Instance::Decode(mut d)=c.select(&cfg).unwrap().open().unwrap().instance else { panic!() };
        assert!(matches!(d.push(packet(0,&[0,128,127,255,1,129],6)),Ok(PushOutcome::Accepted)));
        let PullOutcome::Item(Frame::Audio(a))=d.pull().unwrap() else { panic!() };
        assert_eq!(a.bytes(),[128,128,255,1,129,127]);
    }

    #[test]
    fn lxf_replication_and_clock_reject() {
        let c=catalog(&MemoryBudget::new(32));
        let cfg=config(Direction::Decode,"pcm_lxf",options(SampleId::S32Le,2));
        let Instance::Decode(mut d)=c.select(&cfg).unwrap().open().unwrap().instance else { panic!() };
        let data=[1,0,32,0,0, 0,0,248,255,255];
        assert!(matches!(d.push(packet(0,&data,2)),Ok(PushOutcome::Accepted)));
        let PullOutcome::Item(Frame::Audio(a))=d.pull().unwrap() else { panic!() };
        let lanes:Vec<_>=a.bytes().chunks_exact(4).map(|p|u32::from_le_bytes(p.try_into().unwrap())).collect();
        assert_eq!(lanes,[0x1000,0x80000800,0x2000,0xffffffff]);
        assert_eq!(d.push(packet(0,&data,1)).unwrap_err().error.kind,ErrorKind::InvalidData);
    }

    #[test]
    fn vidc_signed_segment_extremes() {
        for (code,v) in [(0,0),(1,0),(0x1e,120),(0x20,132),(0x40,396),(0x60,924),(0xfe,32124),(0xff,-32124)]{
            assert_eq!(decode_vidc(code),v);
        }
    }

    #[test]
    fn vidc_encode_nearest_all_signed_lanes() {
        for x in i16::MIN..=i16::MAX {
            let code=encode_vidc(x);
            let d=(i32::from(x)-i32::from(decode_vidc(code))).abs();
            assert!(d<=644);
            for c in 0u8..=255 {
                assert!(d<=(i32::from(x)-i32::from(decode_vidc(c))).abs());
            }
        }
        assert_eq!(encode_vidc(0),0);
        assert_eq!(encode_vidc(i16::MIN),255);
        assert_eq!(encode_vidc(i16::MAX),254);
    }

    #[test]
    fn daud_fixed_word_extents_and_auxiliary_rejection() {
        let c=catalog(&MemoryBudget::new(32));
        let cfg=config(Direction::Decode,"pcm_s24daud",options(SampleId::S16Le,2));
        let Instance::Decode(mut d)=c.select(&cfg).unwrap().open().unwrap().instance else { panic!() };
        let cfg=config(Direction::Encode,"pcm_s24daud",options(SampleId::S16Le,2));
        let Instance::Encode(mut e)=c.select(&cfg).unwrap().open().unwrap().instance else { panic!() };
        let wire=[0x08,0,0,0x0f,0xff,0xf0];
        let p=packet(0,&wire,1);
        assert!(matches!(d.push(p),Ok(PushOutcome::Accepted)));
        let PullOutcome::Item(frame)=d.pull().unwrap() else { panic!() };
        let Frame::Audio(a)=&frame else { panic!() };
        assert_eq!(a.bytes(),&[1,0,0xff,0xff]);
        assert!(matches!(e.push(frame),Ok(PushOutcome::Accepted)));
        let PullOutcome::Item(out)=e.pull().unwrap() else { panic!() };
        assert_eq!(out.payload().as_slice(),wire);
        let bad=[0x18,0,0,0,0,1];
        assert_eq!(d.push(packet(0,&bad,1)).unwrap_err().error.kind,ErrorKind::Unsupported);
    }

    #[test]
    fn planar_packets_restart_channel_planes_and_preserve_negative_pts() {
        let c=catalog(&MemoryBudget::new(32));
        let codec="pcm_s16be_planar";
        let cfg=config(Direction::Decode,codec,options(SampleId::S16Le,2));
        let Instance::Decode(mut d)=c.select(&cfg).unwrap().open().unwrap().instance else { panic!() };
        let enc=config(Direction::Encode,codec,options(SampleId::S16Le,2));
        let Instance::Encode(mut e)=c.select(&enc).unwrap().open().unwrap().instance else { panic!() };
        for (src,want,frames) in [(&[0x01,0x02,0xff,0xee,0x80,0x02,0x7f,0x01][..],
                                    &[0x02,0x01,0x02,0x80,0xee,0xff,0x01,0x7f][..],2),
                                   (&[0x11,0x22,0x33,0x44][..],&[0x22,0x11,0x44,0x33][..],1)] {
            let p=packet(0,src,frames);
            assert!(matches!(d.push(p),Ok(PushOutcome::Accepted)));
            let PullOutcome::Item(frame)=d.pull().unwrap() else { panic!() };
            assert_eq!(frame.pts(),Some(t(-90)));
            assert_eq!(frame.duration(),Some(t(frames)));
            let Frame::Audio(a)=&frame else { panic!() };
            assert_eq!(a.bytes(),want);
            assert!(matches!(e.push(frame),Ok(PushOutcome::Accepted)));
            let PullOutcome::Item(out)=e.pull().unwrap() else { panic!() };
            assert_eq!(out.payload().as_slice(),src);
        }
    }

    #[test]
    fn converted_decode_is_budgeted_and_preserves_wire_on_rejection() {
        let c=catalog(&MemoryBudget::new(5));
        let cfg=config(Direction::Decode,"pcm_u24be",options(SampleId::S24Le,2));
        let Instance::Decode(mut d)=c.select(&cfg).unwrap().open().unwrap().instance else { panic!() };
        let wire=[0,0,0,255,255,255];
        let err=d.push(packet(0,&wire,1)).unwrap_err();
        assert_eq!(err.error.kind,ErrorKind::ResourceLimit);
        assert_eq!(err.input.payload().as_slice(),wire);
    }

    #[test]
    fn transformed_decode_preserves_stereo_order_pts_and_duration() {
        let budget=MemoryBudget::new(12);
        let c=catalog(&budget);
        let cfg=config(Direction::Decode,"pcm_u24be",options(SampleId::S24Le,2));
        let Instance::Decode(mut d)=c.select(&cfg).unwrap().open().unwrap().instance else { panic!() };
        let wire=[0,0,0,255,255,255,128,0,0,127,255,255];
        let p=packet(0,&wire,2);
        let original=p.payload().clone();
        assert!(matches!(d.push(p),Ok(PushOutcome::Accepted)));
        let PullOutcome::Item(frame)=d.pull().unwrap() else { panic!() };
        assert_eq!((frame.pts(),frame.duration()),(Some(t(-90)),Some(t(2))));
        let Frame::Audio(a)=frame else { panic!() };
        assert_eq!(a.bytes(),[0,0,128,255,255,127,0,0,0,255,255,255]);
        assert_eq!(original.as_slice(),wire);
        assert_eq!(budget.used(),12);
        drop(a);
        assert_eq!(budget.used(),0);
    }

    #[test]
    fn seven_formats_interpret_golden_lanes_and_preserve_every_encoded_bit() {
        use SampleId::*;
        let cases:&[(SampleId,&[u8],u64,u64)]=&[
            (U8,&[0x00,0xff],0,255),
            (S16Le,&[0x00,0x80,0xff,0x7f],-32768i64 as u64,32767),
            (S16Be,&[0x80,0x00,0x7f,0xff],-32768i64 as u64,32767),
            (S24Le,&[0x00,0x00,0x80,0xff,0xff,0x7f],-8388608i64 as u64,8388607),
            (S32Le,&[0x00,0x00,0x00,0x80,0xff,0xff,0xff,0x7f],i64::from(i32::MIN) as u64,i32::MAX as u64),
            (F32Le,&[0x45,0x23,0xa1,0x7f,0x00,0x00,0x00,0x80],0x7fa12345,0x80000000),
            (S64Le,&[0,0,0,0,0,0,0,128,255,255,255,255,255,255,255,127],i64::MIN as u64,i64::MAX as u64),
            (F64Le,&[0x35,0x00,0x00,0x00,0x00,0x00,0xf8,0xff, 1,0,0,0,0,0,0,0],0xfff8000000000035,1),
        ];
        let budget=MemoryBudget::new(16);let c=catalog(&budget);
        for &(sample,v,first,second) in cases {
            for ch in [1,2] {
                let count=2/ch as i64;
                let mut d=decoder(&c,sample,ch);let mut e=encoder(&c,sample,ch);
                let p=packet(0,v,count);let ptr=p.payload().as_slice().as_ptr();
                assert!(matches!(d.push(p),Ok(PushOutcome::Accepted)));
                d.finish().unwrap();
                let PullOutcome::Item(frame)=d.pull().unwrap() else {panic!("missing frame")};
                assert!(matches!(d.pull(),Ok(PullOutcome::Eof)));
                let Frame::Audio(a)=&frame else {panic!("not audio")};
                assert_eq!(a.format(),sample);
                assert_eq!(a.bytes().as_ptr(),ptr);
                assert_eq!(bits(a.sample_value(0,0).unwrap()),first);
                let (channel,index)=if ch==2{(1,0)}else{(0,1)};
                assert_eq!(bits(a.sample_value(channel,index).unwrap()),second);
                assert_eq!(a.desc().samples_per_channel,count as usize);
                assert_eq!((frame.pts(),frame.duration()),(Some(t(-90)),Some(t(count))));
                assert_eq!(budget.used(),0);
                assert!(matches!(e.push(frame.clone()),Ok(PushOutcome::Accepted)));
                e.finish().unwrap();
                let PullOutcome::Item(out)=e.pull().unwrap() else {panic!("missing packet")};
                assert_ne!(out.payload().as_slice().as_ptr(),ptr);
                assert_eq!(out.payload().as_slice(),v);
                assert_eq!((out.pts(),out.duration()),(Some(t(-90)),Some(t(count))));
                assert_eq!(budget.used(),v.len());
                assert!(matches!(e.pull(),Ok(PullOutcome::Eof)));
                drop(out); assert_eq!(budget.used(),0);
            }
        }
    }

    #[test]
    fn exhaustive_u8_and_signed_16bit_lane_values_through_both_directions() {
        let c=catalog(&MemoryBudget::new(MAX_PACKET_BYTES));
        for sample in [SampleId::U8,SampleId::S16Le,SampleId::S16Be] {
            let limit=if sample==SampleId::U8 {256u32} else {65536u32};
            let mut d=decoder(&c,sample,1);
            let mut e=encoder(&c,sample,1);
            // Deliberately awkward packet length also exercises the final short tail.
            for begin in (0..limit).step_by(333) {
                let end=(begin+333).min(limit);let mut v=Vec::new();
                for n in begin..end {
                    match sample {
                        SampleId::U8=>v.push(n as u8),
                        SampleId::S16Le=>v.extend_from_slice(&(n as u16).to_le_bytes()),
                        SampleId::S16Be=>v.extend_from_slice(&(n as u16).to_be_bytes()),
                        _=>unreachable!(),
                    }
                }
                assert!(matches!(d.push(packet(0,&v,i64::from(end-begin))),Ok(PushOutcome::Accepted)));
                let PullOutcome::Item(frame)=d.pull().unwrap() else {panic!("missing frame")};
                let Frame::Audio(a)=&frame else {panic!("not audio")};
                for (idx,n) in (begin..end).enumerate() {
                    let expected=if sample==SampleId::U8 {SampleValue::U8(n as u8)}
                                 else {SampleValue::I16(n as u16 as i16)};
                    assert_eq!(a.sample_value(0,idx).unwrap(),expected);
                }
                assert!(matches!(e.push(frame),Ok(PushOutcome::Accepted)));
                let PullOutcome::Item(out)=e.pull().unwrap() else {panic!("missing packet")};
                assert_eq!(out.payload().as_slice(),&v);
            }
            d.finish().unwrap();e.finish().unwrap();
            assert!(matches!(d.pull(),Ok(PullOutcome::Eof)));
            assert!(matches!(e.pull(),Ok(PullOutcome::Eof)));
        }
    }

    #[test]
    fn byte_ceiling_alignment_and_exact_duration_do_not_consume_bad_inputs() {
        let c=catalog(&MemoryBudget::new(0));
        for sample in SampleId::ALL {
            for ch in [1,2] {
                let stride=usize::from(sample.lane().bytes)*usize::from(ch);
                let max=MAX_PACKET_BYTES/stride*stride;
                let mut d=decoder(&c,sample,ch);
                assert!(matches!(d.push(packet(0,&vec![0;max],(max/stride) as i64)),Ok(PushOutcome::Accepted)));
                for (n,duration,kind) in [(0,0,ErrorKind::InvalidData),(max+stride,(max/stride + 1) as i64,ErrorKind::ResourceLimit),
                    (stride,2,ErrorKind::InvalidData),(stride-1,1,ErrorKind::InvalidData)]
                {
                    let p=packet(1,&vec![0;n],duration);
                    let ptr=p.payload().as_slice().as_ptr();
                    let mut d=decoder(&c,sample,ch); d.reset(Epoch(1)).unwrap();
                    let e=d.push(p).unwrap_err();assert_eq!(e.error.kind,kind);
                    assert_eq!(e.input.payload().as_slice().as_ptr(),ptr);
                }
            }
        }
    }

    #[test]
    fn exactly_one_pending_item_and_budget_tracks_outstanding_packets() {
        let budget=MemoryBudget::new(16);let c=catalog(&budget);
        let sample=SampleId::F64Le;
        let mut d=decoder(&c,sample,2);let mut e=encoder(&c,sample,2);
        let p=packet(0,&[0xfd;16],1);let ptr=p.payload().as_slice().as_ptr();
        assert!(matches!(d.push(p.clone()),Ok(PushOutcome::Accepted)));
        let Ok(PushOutcome::NeedOutput(retry))=d.push(p) else {panic!("packet consumed")};
        assert_eq!(retry.payload().as_slice().as_ptr(),ptr);
        let PullOutcome::Item(f)=d.pull().unwrap() else {panic!("missing frame")};
        assert!(matches!(e.push(f.clone()),Ok(PushOutcome::Accepted)));
        let Ok(PushOutcome::NeedOutput(retry_frame))=e.push(f) else {panic!("frame consumed")};
        let PullOutcome::Item(held)=e.pull().unwrap() else {panic!("missing packet")};
        let e2=e.push(retry_frame).unwrap_err();assert_eq!(e2.error.kind,ErrorKind::ResourceLimit);
        let Frame::Audio(a)=e2.input else {panic!("wrong frame")};assert_eq!(a.bytes().as_ptr(),ptr);
        assert_eq!(budget.used(),16);drop(held);assert_eq!(budget.used(),0);
        e.reset(Epoch(1)).unwrap(); assert!(matches!(e.pull(),Ok(PullOutcome::NeedInput)));
        d.reset(Epoch(1)).unwrap();assert_eq!(d.push(retry).unwrap_err().error.kind,ErrorKind::InvalidState);
    }

    #[test]
    fn reject_empty_side_data_and_type_mismatch_before_output_allocation() {
        let budget=MemoryBudget::new(32);let c=catalog(&budget);
        let mut ann=PacketAnnotations::default();
        ann.push_side(SideData{kind:SideDataKind::SkipSamples,data:bytes(&[])}).unwrap();
        let p=Packet::new(ID,Epoch(0),bytes(&[0;2]),PacketHeader{pts:Some(t(0)),duration:Some(t(2)),..Default::default()},ann).unwrap();
        assert_eq!(decoder(&c,SampleId::U8,1).push(p).unwrap_err().error.kind,ErrorKind::Unsupported);
        let mut d=decoder(&c,SampleId::S16Be,1);
        assert!(matches!(d.push(packet(0,&[1,2],1)),Ok(PushOutcome::Accepted)));
        let PullOutcome::Item(f)=d.pull().unwrap() else {panic!("missing frame")};
        let mut e=encoder(&c,SampleId::S16Le,1);
        assert_eq!(e.push(f).unwrap_err().error.kind,ErrorKind::Unsupported);
        assert_eq!(budget.used(),0);
    }
}
