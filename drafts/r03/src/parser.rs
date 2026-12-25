//! Byte-preserving framing of a caller-described, packed PCM elementary stream.
//! Not a demuxer: no format sniffing, header stripping, endian conversion or
//! resynchronization is possible. A sample frame contains one lane per channel.
//! Source chunk boundaries need not coincide with a lane, sample frame or packet.
use crate::MAX_PACKET_BYTES;
use fm_core::cancellation::CancellationToken;
use fm_core::codec::PullOutcome;
use fm_core::packet::{PacketFlags, PacketHeader};
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes,
              StreamId, TimeBase, Timestamp};

/// Width is the stored lane width (e.g. 3 for packed 24-bit; 4 for
/// 24-in-32). Bytes from different source formats are never reinterpreted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcmFraming {
    pub sample_rate: u32,
    pub channels: u16,
    pub bytes_per_sample: u8,
    /// Target samples per channel. An aligned final packet may be shorter.
    pub frames_per_packet: u16,
}

/// Only this prefix was copied. The caller retains the suffix and can retry
/// it after pull. An empty chunk is not an end-of-input signal.
#[must_use]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Feed { pub consumed: usize, pub packet_ready: bool }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State { Open, Draining, Eof, Failed }

pub struct PcmParser {
    stream: StreamId,
    epoch: Epoch,
    base: TimeBase,
    anchor: Option<i64>,
    emitted_frames: u64,
    stride: usize,
    capacity: usize,
    // At most one packet is staged here. Outstanding output packets instead
    // own immutable payloads charged to the supplied (possibly shared) budget.
    staging: [u8; MAX_PACKET_BYTES],
    len: usize,
    budget: MemoryBudget,
    state: State,
}

fn error(kind: ErrorKind, msg: &'static str) -> MediaError { MediaError::new(kind, msg) }

impl PcmParser {
    /// anchor_ticks is the first sample PTS in units of 1/sample_rate. None
    /// keeps PTS unknown throughout this epoch (never substituted with zero).
    pub fn new(stream: StreamId, epoch: Epoch, format: PcmFraming, anchor_ticks: Option<i64>,
               budget: MemoryBudget) -> Result<Self> {
        if format.sample_rate == 0 || format.channels == 0 || format.frames_per_packet == 0 {
            return Err(error(ErrorKind::InvalidData, "empty PCM framing dimension"));
        }
        if format.channels > fm_core::params::MAX_CHANNELS || format.sample_rate > fm_core::params::MAX_SAMPLE_RATE {
            return Err(error(ErrorKind::ResourceLimit, "PCM framing exceeds core audio limits"));
        }
        if !matches!(format.bytes_per_sample, 1|2|3|4|8) {
            return Err(error(ErrorKind::Unsupported, "unsupported packed PCM storage width"));
        }
        let stride = usize::from(format.channels) * usize::from(format.bytes_per_sample);
        let capacity = stride.checked_mul(usize::from(format.frames_per_packet))
            .ok_or_else(|| error(ErrorKind::Overflow, "PCM packet size overflow"))?;
        if capacity > MAX_PACKET_BYTES || capacity > budget.limit() {
            return Err(error(ErrorKind::ResourceLimit, "PCM packet exceeds staging or payload limit"));
        }
        Ok(Self {
            stream, epoch, base: TimeBase::new(1, format.sample_rate)?, anchor: anchor_ticks,
            emitted_frames: 0, stride, capacity, staging: [0; MAX_PACKET_BYTES], len: 0,
            budget, state: State::Open,
        })
    }

    /// Does not allocate, even when filling a packet. Resource accounting for
    /// the detached packet starts on successful pull. An error consumes zero.
    pub fn feed(&mut self, input: &[u8], token: &CancellationToken) -> Result<Feed> {
        token.check()?;
        if self.state != State::Open { return Err(error(ErrorKind::InvalidState, "PCM parser input sealed")); }
        let n = input.len().min(self.capacity - self.len);
        self.staging[self.len..self.len+n].copy_from_slice(&input[..n]);
        self.len += n;
        Ok(Feed { consumed: n, packet_ready: self.len == self.capacity })
    }

    /// NeedInput is nonterminal. In draining mode the final aligned block is
    /// emitted before sticky Eof. On quota pressure or cancellation, nothing
    /// advances; release old packets or supply a live token to retry the pull.
    pub fn pull(&mut self, token: &CancellationToken) -> Result<PullOutcome<Packet>> {
        token.check()?;
        match self.state {
            State::Failed => return Err(error(ErrorKind::InvalidState, "PCM parser epoch failed")),
            State::Eof => return Ok(PullOutcome::Eof),
            State::Open if self.len < self.capacity => return Ok(PullOutcome::NeedInput),
            State::Draining if self.len == 0 => { self.state = State::Eof; return Ok(PullOutcome::Eof); }
            _ => {}
        }
        let frames = (self.len / self.stride) as u64;
        let Some(next) = self.emitted_frames.checked_add(frames) else {
            self.state = State::Failed;
            return Err(error(ErrorKind::Overflow, "PCM sample counter overflow"));
        };
        let pts = if let Some(origin) = self.anchor {
            // Wide addition supports a negative origin with a positive count
            // larger than i64::MAX. Do not silently wrap even the exclusive end.
            let start = i128::from(origin) + i128::from(self.emitted_frames);
            let end = i128::from(origin) + i128::from(next);
            if end > i128::from(i64::MAX) {
                self.state = State::Failed;
                return Err(error(ErrorKind::Overflow, "PCM sample timeline overflow"));
            }
            Some(Timestamp::new(start as i64, self.base))
        } else { None };
        let header = PacketHeader {
            pts, duration: Some(Timestamp::new(frames as i64, self.base)),
            flags: PacketFlags { key: true, ..Default::default() }, ..Default::default()
        };
        let bytes = SharedBytes::copy_from_slice(&self.budget, &self.staging[..self.len])?;
        let p = Packet::new(self.stream, self.epoch, bytes, header, Default::default())?;
        self.emitted_frames = next;
        self.len = 0;
        Ok(PullOutcome::Item(p))
    }

    /// Seal ingress. A truncated channel frame is malformed, not padding or
    /// EOF. The buffered suffix is retained in the failed epoch until reset.
    pub fn finish(&mut self, token: &CancellationToken) -> Result<()> {
        token.check()?;
        if self.state != State::Open { return Err(error(ErrorKind::InvalidState, "PCM parser already sealed")); }
        if self.len % self.stride != 0 {
            self.state = State::Failed;
            return Err(error(ErrorKind::InvalidData, "incomplete packed PCM sample frame at EOF"));
        }
        self.state = State::Draining;
        Ok(())
    }

    /// Explicit discontinuity discards staged bytes (reported to caller).
    /// Previously returned packets are independent and retain their old epoch.
    pub fn reset(&mut self, new_epoch: Epoch, anchor_ticks: Option<i64>) -> Result<usize> {
        if new_epoch <= self.epoch { return Err(error(ErrorKind::InvalidState, "newer PCM epoch required")); }
        let discarded = self.len;
        self.epoch = new_epoch;
        self.anchor = anchor_ticks;
        self.len = 0;
        self.emitted_frames = 0;
        self.state = State::Open;
        Ok(discarded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::cancellation::CancellationSource;
    const S:StreamId=StreamId(23);
    const E:Epoch=Epoch(8);
    fn token()->CancellationToken { CancellationSource::new(None).token() }
    fn fmt()->PcmFraming { PcmFraming {sample_rate:44100,channels:2,bytes_per_sample:3,frames_per_packet:2} }
    fn parser(anchor:Option<i64>,budget:&MemoryBudget)->PcmParser {
        PcmParser::new(S,E,fmt(),anchor,budget.clone()).unwrap()
    }
    fn packet(p:&mut PcmParser,t:&CancellationToken)->Packet {
        let PullOutcome::Item(x)=p.pull(t).unwrap() else {panic!("expected packet")}; x
    }

    #[test]
    fn every_byte_split_preserves_stereo_s24_samples_pts_and_tail() {
        let t=token();
        let data:Vec<_>=(0..42).collect(); // 7 stereo frames, 3 full packets + short final
        for split in 0..=data.len() {
            let b=MemoryBudget::new(12); let mut p=parser(Some(-5),&b);
            let mut out=Vec::new();
            for mut x in [&data[..split],&data[split..]] {
                while !x.is_empty() {
                    let f=p.feed(x,&t).unwrap(); x=&x[f.consumed..];
                    if f.packet_ready {
                        let pk=packet(&mut p,&t);
                        assert_eq!(pk.pts(),Some(Timestamp::new(-5+(out.len()/6) as i64,TimeBase::new(1,44100).unwrap())));
                        assert_eq!(pk.duration().unwrap().ticks(),2);
                        assert_eq!((pk.stream(),pk.epoch()),(S,E)); assert!(pk.flags().key);
                        out.extend_from_slice(pk.payload().as_slice());
                    }
                }
            }
            assert!(matches!(p.pull(&t).unwrap(),PullOutcome::NeedInput));
            p.finish(&t).unwrap(); let last=packet(&mut p,&t);
            assert_eq!(last.duration().unwrap().ticks(),1); assert_eq!(last.pts().unwrap().ticks(),1);
            out.extend_from_slice(last.payload().as_slice()); assert_eq!(out,data);
            for _ in 0..2 { assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof)); }
        }
    }

    #[test]
    fn backpressure_and_quota_retries_do_not_replace_staged_bytes() {
        let t=token(); let b=MemoryBudget::new(12); let mut p=parser(None,&b);
        let mut bytes=[7;24];
        assert_eq!(p.feed(&bytes,&t).unwrap(),Feed{consumed:12,packet_ready:true});
        bytes[..12].fill(8);
        assert_eq!(p.feed(&bytes[12..],&t).unwrap(),Feed{consumed:0,packet_ready:true});
        let first=packet(&mut p,&t); assert_eq!(first.payload().as_slice(),&[7;12]); assert!(first.pts().is_none());
        assert_eq!(p.feed(&bytes[..12],&t).unwrap().consumed,12);
        p.finish(&t).unwrap();
        assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!(b.used(),12); drop(first);
        let second=packet(&mut p,&t); assert!(second.pts().is_none()); assert_eq!(second.duration().unwrap().ticks(),2);
        assert_eq!(second.payload().as_slice(),&[8;12]);
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));drop(second);assert_eq!(b.used(),0);
    }

    #[test]
    fn malformed_partial_frame_is_not_eof_reset_discards_only_explicitly() {
        let t=token(); let b=MemoryBudget::new(24);
        for n in [1,2,3,4,5,7,8,9,10,11] {
            let mut p=parser(Some(101),&b);
            assert_eq!(p.feed(&[3;12],&t).unwrap().consumed,12); let first=packet(&mut p,&t);
            assert_eq!(p.feed(&[4;12][..n],&t).unwrap().consumed,n);
            assert_eq!(p.finish(&t).unwrap_err().kind,ErrorKind::InvalidData);
            assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::InvalidState);
            assert!(p.reset(E,None).is_err());
            assert_eq!(p.reset(Epoch(9),Some(20)).unwrap(),n);
            assert_eq!(p.feed(&[5;6],&t).unwrap().consumed,6); p.finish(&t).unwrap();
            let next=packet(&mut p,&t);
            assert_eq!((next.epoch(),next.pts().unwrap().ticks()),(Epoch(9),20));
            assert_eq!(first.epoch(),E); assert_eq!(first.payload().as_slice(),&[3;12]);
        }
    }

    #[test]
    fn cancellation_and_empty_input_do_not_seal_or_consume() {
        let t=token(); let stopped=CancellationSource::new(None); stopped.cancel(); let cancel=stopped.token();
        let mut p=parser(Some(0),&MemoryBudget::new(12));
        assert_eq!(p.feed(&[],&t).unwrap(),Feed{consumed:0,packet_ready:false});
        assert_eq!(p.feed(&[8;7],&cancel).unwrap_err().kind,ErrorKind::Cancelled);
        assert_eq!(p.feed(&[3;6],&t).unwrap().consumed,6);
        assert_eq!(p.finish(&cancel).unwrap_err().kind,ErrorKind::Cancelled); p.finish(&t).unwrap();
        assert_eq!(p.pull(&cancel).unwrap_err().kind,ErrorKind::Cancelled);
        assert_eq!(packet(&mut p,&t).payload().as_slice(),&[3;6]);
        assert_eq!(p.feed(&[],&t).unwrap_err().kind,ErrorKind::InvalidState);
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
        assert_eq!(p.reset(Epoch(55),None).unwrap(),0);p.finish(&t).unwrap();
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
    }

    #[test]
    fn configuration_boundaries_and_sample_clock_overflow() {
        let b=MemoryBudget::new(MAX_PACKET_BYTES);
        let make=|params|PcmParser::new(S,E,params,Some(0),b.clone());
        for width in [1,2,3,4,8] {assert!(make(PcmFraming{bytes_per_sample:width,..fmt()}).is_ok());}
        for width in [0,5,6,7,9] {assert!(make(PcmFraming{bytes_per_sample:width,..fmt()}).is_err());}
        for bad in [PcmFraming{sample_rate:0,..fmt()},PcmFraming{channels:0,..fmt()},PcmFraming{frames_per_packet:0,..fmt()},
                    PcmFraming{channels:257,..fmt()},PcmFraming{sample_rate:fm_core::params::MAX_SAMPLE_RATE+1,..fmt()}] {assert!(make(bad).is_err());}
        let full=PcmFraming{sample_rate:48000,channels:2,bytes_per_sample:2,frames_per_packet:1024};
        assert!(make(full).is_ok());assert!(make(PcmFraming{frames_per_packet:1025,..full}).is_err());
        assert!(PcmParser::new(S,E,full,None,MemoryBudget::new(4095)).is_err());
        let t=token();let mut p=parser(Some(i64::MAX-1),&b);
        assert_eq!(p.feed(&[6;12],&t).unwrap().consumed,12);assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(p.reset(Epoch(12),Some(i64::MIN)).unwrap(),12);
        assert_eq!(p.feed(&[6;12],&t).unwrap().consumed,12);let x=packet(&mut p,&t);
        assert_eq!(x.pts().unwrap().ticks(),i64::MIN); assert_eq!(x.duration().unwrap().ticks(),2);
    }

    #[test]
    fn one_byte_feeds_drive_real_native_s24_decoder_through_partial_last_packet() {
        use fm_core::{Frame, StreamDesc};
        use fm_core::codec::{Decoder, PushOutcome};
        use fm_core::frame::SampleValue;
        use fm_core::layout::{SampleId, SamplePacking};
        use fm_core::params::{AudioParams, CodecParams, MediaParams};
        use fm_core::provider::{BackendPolicy, Direction, Instance, OpenConfig};
        use fm_core::registry::{MediaKind, Provider};
        use fm_core::stream::StreamOptions;

        let budget=MemoryBudget::new(24);
        let t=token();
        let base=TimeBase::new(1,44100).unwrap();
        let mut p=parser(Some(100),&budget);
        let cfg=OpenConfig::new(StreamDesc::new(S,E,MediaKind::Audio,"pcm_s24le",StreamOptions {
            time_base:Some(base), params:Some(CodecParams {media:MediaParams::Audio(AudioParams{
                sample_rate_hz:Some(44100),channels:Some(2),sample_id:Some(SampleId::S24Le),
                packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}), ..Default::default()
        }).unwrap(),Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
        let catalog=crate::catalog(&budget).unwrap();
        let Instance::Decode(mut decoder)=catalog.select(&cfg).unwrap().open().unwrap().instance else {panic!("expected decoder")};
        let raw=[0,0,128,255,255,127,255,255,255,0,0,0,0x56,0x34,0x12,0xaa,0xcb,0xed];
        let mut received=Vec::new();
        let mut receive=|p:&mut PcmParser,decoder:&mut fm_core::session::GuardedDecoder| {
            let item=packet(p,&t);
            let pts=item.pts(); let duration=item.duration();
            assert!(matches!(decoder.push(item).unwrap(),PushOutcome::Accepted));
            let PullOutcome::Item(frame)=decoder.pull().unwrap() else {panic!("expected decoded packet")};
            assert_eq!(frame.pts(),pts); assert_eq!(frame.duration(),duration);
            let Frame::Audio(a)=frame else {panic!("expected audio")};
            for i in 0..a.desc().samples_per_channel { for ch in 0..2 {
                let SampleValue::I24(v)=a.sample_value(ch,i).unwrap() else {panic!("not packed signed 24-bit")};
                received.push(v);
            }}
        };
        for byte in &raw {
            let f=p.feed(std::slice::from_ref(byte),&t).unwrap();
            assert_eq!(f.consumed,1);
            if f.packet_ready {receive(&mut p,&mut decoder);}
        }
        p.finish(&t).unwrap();receive(&mut p,&mut decoder);
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
        decoder.finish().unwrap();assert!(matches!(decoder.pull().unwrap(),PullOutcome::Eof));
        assert_eq!(received,[-8388608,8388607,-1,0,0x123456,-0x123456]);
        assert_eq!(budget.used(),0);
    }
}

/// Parser registry provides typed constructors because each framing profile
/// returns different structured facts. No codec Decode/Encode factory or
/// claim of generic parser parity. Canonical names follow the reference
/// parser registrations; aliases select the corresponding bounded profile.
pub struct ParserCatalog { registry:fm_core::registry::Registry }
impl ParserCatalog {
    pub fn new()->Result<Self>{
        use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider,RegistryBuilder};
        let mut b=RegistryBuilder::new();
        for (name,media,aliases) in [
            ("aac",MediaKind::Audio,vec!["adts"]),("aac_latm",MediaKind::Audio,vec!["loas"]),("adx",MediaKind::Audio,vec![]),("ffv1",MediaKind::Video,vec![]),("g729",MediaKind::Audio,vec![]),("g723_1",MediaKind::Audio,vec![]),("amr",MediaKind::Audio,vec!["amr_nb","amr_wb"]),("ac3",MediaKind::Audio,vec!["eac3"]),
            ("mpegaudio",MediaKind::Audio,vec!["mp1","mp2","mp3"]),
            ("mpegvideo",MediaKind::Video,vec!["mpeg2video"]),("vc1",MediaKind::Video,vec![]),("cavsvideo",MediaKind::Video,vec![]),("avs2",MediaKind::Video,vec![]),("avs3",MediaKind::Video,vec![]),("ipu",MediaKind::Video,vec![]),
            ("h264",MediaKind::Video,vec![]),("hevc",MediaKind::Video,vec![]),
            ("av1",MediaKind::Video,vec![]),("mpeg4video",MediaKind::Video,vec!["mpeg4"]),
            ("dca",MediaKind::Audio,vec!["dts"]),("h263",MediaKind::Video,vec![]),
            ("vp8",MediaKind::Video,vec![]),("vp9",MediaKind::Video,vec![]),("opus",MediaKind::Audio,vec![]),("mlp",MediaKind::Audio,vec!["truehd"]),("vvc",MediaKind::Video,vec![]),("vorbis",MediaKind::Audio,vec![]),("flac",MediaKind::Audio,vec![]),("prores",MediaKind::Video,vec![]),("jpeg2000",MediaKind::Video,vec![]),("mjpeg",MediaKind::Video,vec![]),("png",MediaKind::Video,vec![]),("webp",MediaKind::Video,vec![]),("gif",MediaKind::Video,vec![]),("bmp",MediaKind::Video,vec![]),("hdr",MediaKind::Video,vec![]),("jpegxl",MediaKind::Video,vec![]),("jpegxs",MediaKind::Video,vec![]),("dpx",MediaKind::Video,vec![]),("xwd",MediaKind::Video,vec![]),("xbm",MediaKind::Video,vec![]),("qoi",MediaKind::Video,vec![]),("pnm",MediaKind::Video,vec!["pbm","pgm","ppm"]),("dnxhd",MediaKind::Video,vec![]),("dirac",MediaKind::Video,vec![]),("h261",MediaKind::Video,vec![]),("gsm",MediaKind::Audio,vec![]),("sbc",MediaKind::Audio,vec![]),("xma",MediaKind::Audio,vec!["xma2"]),("dvaudio",MediaKind::Audio,vec![]),("dvdsub",MediaKind::Subtitle,vec!["dvd_subtitle"]),("dvbsub",MediaKind::Subtitle,vec!["dvb_subtitle"]),
        ]{
            b.register(Capability::new(format!("native.parser.{name}"),name.into(),aliases.into_iter().map(str::to_owned).collect(),
                media,Operation::Parse,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?)?;
        }
        Ok(Self{registry:b.freeze()})
    }
    pub fn descriptors(&self)->&[fm_core::registry::Capability]{self.registry.list()}
    fn check(&self,name:&str,media:fm_core::registry::MediaKind,canonical:&str)->Result<()>{
        use fm_core::registry::{Operation,Provider};
        let row=self.registry.select(name,media,Operation::Parse,Some(Provider::NativeRust))?;
        if row.id()!=format!("native.parser.{canonical}"){return Err(MediaError::new(ErrorKind::Unsupported,"wrong parser profile constructor"));}
        Ok(())
    }
    pub fn open_adx(&self,name:&str,s:StreamId,e:Epoch,anchor:Option<i64>,b:MemoryBudget)->Result<crate::adx_parser70::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"adx")?;
        Ok(crate::adx_parser70::Parser::new(s,e,anchor,b))
    }
    pub fn open_g729(&self,name:&str,s:StreamId,e:Epoch,rate:u32,anchor:Option<i64>,b:MemoryBudget)->Result<crate::g729_parser74::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"g729")?;
        crate::g729_parser74::Parser::new(s,e,rate,anchor,b)
    }
    pub fn open_ffv1_74(&self,name:&str,cfg:crate::ffv1_parser74::Config,s:StreamId,e:Epoch)->Result<crate::ffv1_parser74::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"ffv1")?;
        crate::ffv1_parser74::Parser::new(cfg,s,e)
    }
    pub fn open_g723(&self,name:&str,s:StreamId,e:Epoch,anchor:Option<i64>,b:MemoryBudget)->Result<crate::g723_parser70::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"g723_1")?;
        Ok(crate::g723_parser70::Parser::new(s,e,anchor,b))
    }
    pub fn open_amr(&self,name:&str,s:StreamId,e:Epoch,band:crate::amr_parser63::Band,anchor:Option<i64>,b:MemoryBudget)->Result<crate::amr_parser63::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"amr")?;
        if name!="amr" && !matches!((name,band),("amr_nb",crate::amr_parser63::Band::Narrow)|("amr_wb",crate::amr_parser63::Band::Wide)){return Err(MediaError::new(ErrorKind::Unsupported,"AMR alias/band mismatch"));}
        Ok(crate::amr_parser63::Parser::new(s,e,band,anchor,b))
    }
    pub fn open_latm(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::aac_latm60::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"aac_latm")?;
        Ok(crate::aac_latm60::Parser::new(s,e,b))
    }
    pub fn open_adts(&self,name:&str)->Result<crate::adts::AdtsParser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"aac")?;Ok(crate::adts::AdtsParser::new())
    }
    pub fn open_ac3(&self,name:&str,s:StreamId,e:Epoch,a:Option<i64>,b:MemoryBudget)->Result<crate::ac3_parser::Ac3Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"ac3")?;
        if name!="ac3"{return Err(MediaError::new(ErrorKind::Unsupported,"AC3 constructor requires ac3"));}
        Ok(crate::ac3_parser::Ac3Parser::new(s,e,a,b))
    }
    pub fn open_eac3(&self,name:&str,s:StreamId,e:Epoch,a:Option<i64>,b:MemoryBudget)->Result<crate::eac3_parser13::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"ac3")?;
        if name!="eac3"{return Err(MediaError::new(ErrorKind::Unsupported,"EAC3 constructor requires eac3"));}
        Ok(crate::eac3_parser13::Parser::new(s,e,a,b))
    }
    pub fn open_mpegaudio(&self,name:&str,s:StreamId,e:Epoch,a:Option<i64>,b:MemoryBudget,l:crate::mpeg_audio::MpegLayer)->Result<crate::mpeg_audio::MpegAudioParser>{
        use crate::mpeg_audio::MpegLayer;
        self.check(name,fm_core::registry::MediaKind::Audio,"mpegaudio")?;
        if name!="mpegaudio" && !matches!((name,l),("mp1",MpegLayer::I)|("mp2",MpegLayer::II)|("mp3",MpegLayer::III)){return Err(MediaError::new(ErrorKind::Unsupported,"MPEG audio layer alias mismatch"));}
        Ok(crate::mpeg_audio::MpegAudioParser::new_layer(s,e,a,b,l))
    }
    pub fn open_mpegvideo(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::mpeg_video_parser08::Mpeg2VideoParser>{
        self.check(name,fm_core::registry::MediaKind::Video,"mpegvideo")?;Ok(crate::mpeg_video_parser08::Mpeg2VideoParser::new(s,e,b))
    }
    pub fn open_h264(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::h264_parser12::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"h264")?;Ok(crate::h264_parser12::Parser::new(s,e,b))
    }
    pub fn open_hevc(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::hevc_parser14::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"hevc")?;Ok(crate::hevc_parser14::Parser::new(s,e,b))
    }
    pub fn open_av1(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::av1_parser25::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"av1")?;Ok(crate::av1_parser25::Parser::new(s,e,b))
    }
    pub fn open_mpeg4(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::mpeg4_parser25::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"mpeg4video")?;Ok(crate::mpeg4_parser25::Parser::new(s,e,b))
    }
    pub fn open_h263(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::h263_parser25::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"h263")?;Ok(crate::h263_parser25::Parser::new(s,e,b))
    }
    pub fn open_vp8(&self,name:&str,s:StreamId,e:Epoch)->Result<crate::vp_parser25::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"vp8")?;Ok(crate::vp_parser25::Parser::new(crate::vp_parser25::Kind::Vp8,s,e))
    }
    pub fn open_vp9(&self,name:&str,s:StreamId,e:Epoch)->Result<crate::vp_parser25::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"vp9")?;Ok(crate::vp_parser25::Parser::new(crate::vp_parser25::Kind::Vp9,s,e))
    }
    pub fn open_opus(&self,name:&str,s:StreamId,e:Epoch)->Result<crate::opus_parser25::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"opus")?;Ok(crate::opus_parser25::Parser::new(s,e))
    }
    pub fn open_dvbsub(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::dvbsub_parser42::Parser>{
        self.check(name,fm_core::registry::MediaKind::Subtitle,"dvbsub")?;
        Ok(crate::dvbsub_parser42::Parser::new(s,e,b))
    }
    pub fn open_dvdsub(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::dvdsub_parser41::Parser>{
        self.check(name,fm_core::registry::MediaKind::Subtitle,"dvdsub")?;
        Ok(crate::dvdsub_parser41::Parser::new(s,e,b))
    }
    pub fn open_xma86(&self,name:&str,rate:u32,ch:u16,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::xma_parser86::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"xma")?;
        crate::xma_parser86::Parser::new(rate,ch,s,e,b)
    }
    pub fn open_msbc84(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::audio_parser84::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"sbc")?;
        crate::audio_parser84::Parser::new(crate::audio_parser84::Kind::Msbc,s,e,b)
    }
    pub fn open_dvaudio84(&self,name:&str,kind:crate::audio_parser84::Kind,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::audio_parser84::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"dvaudio")?;
        if kind==crate::audio_parser84::Kind::Msbc{return Err(MediaError::new(ErrorKind::Unsupported,"wrong DV audio parser profile"))}
        crate::audio_parser84::Parser::new(kind,s,e,b)
    }
    pub fn open_sbc(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::sbc_parser36::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"sbc")?;
        Ok(crate::sbc_parser36::Parser::new(s,e,b))
    }
    pub fn open_gsm(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::gsm_parser34::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"gsm")?;
        Ok(crate::gsm_parser34::Parser::new(s,e,b))
    }
    pub fn open_h261(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::h261_parser33::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"h261")?;
        Ok(crate::h261_parser33::Parser::new(s,e,b))
    }
    pub fn open_xbm85(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::xbm_parser85::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"xbm")?;
        Ok(crate::xbm_parser85::Parser::new(s,e,b))
    }
    pub fn open_image71(&self,name:&str,kind:crate::image_parser71::Kind,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::image_parser71::Parser>{
        let canonical=match kind{crate::image_parser71::Kind::Qoi=>"qoi",crate::image_parser71::Kind::Pnm=>"pnm"};
        self.check(name,fm_core::registry::MediaKind::Video,canonical)?;
        Ok(crate::image_parser71::Parser::new(kind,s,e,b))
    }
    pub fn open_raster72(&self,name:&str,kind:crate::dpx_xwd_parser72::Kind,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::dpx_xwd_parser72::Parser>{
        let canonical=match kind{crate::dpx_xwd_parser72::Kind::Dpx=>"dpx",crate::dpx_xwd_parser72::Kind::Xwd=>"xwd"};
        self.check(name,fm_core::registry::MediaKind::Video,canonical)?;
        Ok(crate::dpx_xwd_parser72::Parser::new(kind,s,e,b))
    }
    pub fn open_jpegxs80(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::jpegxs_parser80::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"jpegxs")?;
        Ok(crate::jpegxs_parser80::Parser::new(s,e,b))
    }
    pub fn open_hdr_jxl77(&self,name:&str,kind:crate::hdr_jxl_parser77::Kind,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::hdr_jxl_parser77::Parser>{
        let canonical=match kind{crate::hdr_jxl_parser77::Kind::Hdr=>"hdr",crate::hdr_jxl_parser77::Kind::Jxl=>"jpegxl"};
        self.check(name,fm_core::registry::MediaKind::Video,canonical)?;
        Ok(crate::hdr_jxl_parser77::Parser::new(kind,s,e,b))
    }
    pub fn open_ipu88(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::ipu_parser88::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"ipu")?;
        Ok(crate::ipu_parser88::Parser::new(s,e,b))
    }
    pub fn open_avs3_87(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::avs3_parser87::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"avs3")?;
        Ok(crate::avs3_parser87::Parser::new(s,e,b))
    }
    pub fn open_avs79(&self,name:&str,kind:crate::avs_parser79::Kind,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::avs_parser79::Parser>{
        let canonical=match kind{crate::avs_parser79::Kind::Cavs=>"cavsvideo",crate::avs_parser79::Kind::Avs2=>"avs2"};
        self.check(name,fm_core::registry::MediaKind::Video,canonical)?;
        Ok(crate::avs_parser79::Parser::new(kind,s,e,b))
    }
    pub fn open_vc1_78(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::vc1_parser78::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"vc1")?;
        Ok(crate::vc1_parser78::Parser::new(s,e,b))
    }
    pub fn open_bmp(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::bmp_parser69::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"bmp")?;
        Ok(crate::bmp_parser69::Parser::new(s,e,b))
    }
    pub fn open_gif(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::gif_parser66::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"gif")?;
        Ok(crate::gif_parser66::Parser::new(s,e,b))
    }
    pub fn open_webp(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::webp_parser62::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"webp")?;
        Ok(crate::webp_parser62::Parser::new(s,e,b))
    }
    pub fn open_dirac(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::dirac_parser64::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"dirac")?;
        Ok(crate::dirac_parser64::Parser::new(s,e,b))
    }
    pub fn open_dnxhd(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::dnxhd_parser61::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"dnxhd")?;
        Ok(crate::dnxhd_parser61::Parser::new(s,e,b))
    }
    pub fn open_png(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::png_parser59::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"png")?;
        Ok(crate::png_parser59::Parser::new(s,e,b))
    }
    pub fn open_mjpeg(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::mjpeg_parser35::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"mjpeg")?;
        Ok(crate::mjpeg_parser35::Parser::new(s,e,b))
    }
    pub fn open_jpeg2000(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::j2k_parser33::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"jpeg2000")?;
        Ok(crate::j2k_parser33::Parser::new(s,e,b))
    }
    pub fn open_prores(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::prores_bsf32::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"prores")?;
        Ok(crate::prores_bsf32::Parser::new(s,e,b))
    }
    pub fn open_flac(&self,name:&str,s:StreamId,e:Epoch,a:Option<i64>,b:MemoryBudget,format:crate::flac_parser31::Format)->Result<crate::flac_parser31::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"flac")?;
        crate::flac_parser31::Parser::new(s,e,a,b,format)
    }
    pub fn open_vorbis(&self,name:&str,extra:&[u8],s:StreamId,e:Epoch)->Result<crate::vorbis_parser31::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"vorbis")?;
        crate::vorbis_parser31::Parser::new(extra,s,e)
    }
    pub fn open_mlp(&self,name:&str,s:StreamId,e:Epoch,a:Option<i64>,b:MemoryBudget)->Result<crate::mlp_parser30::Parser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"mlp")?;
        let kind=match name{"mlp"=>crate::mlp_parser30::Kind::Mlp,"truehd"=>crate::mlp_parser30::Kind::TrueHd,_=>return Err(MediaError::new(ErrorKind::Unsupported,"wrong MLP parser profile"))};
        Ok(crate::mlp_parser30::Parser::new(kind,s,e,a,b))
    }
    pub fn open_vvc(&self,name:&str,s:StreamId,e:Epoch,b:MemoryBudget)->Result<crate::vvc_parser30::Parser>{
        self.check(name,fm_core::registry::MediaKind::Video,"vvc")?;
        Ok(crate::vvc_parser30::Parser::new(s,e,b))
    }
    pub fn open_dts(&self,name:&str,s:StreamId,e:Epoch,a:Option<i64>,b:MemoryBudget)->Result<crate::dts_parser25::DtsParser>{
        self.check(name,fm_core::registry::MediaKind::Audio,"dca")?;Ok(crate::dts_parser25::DtsParser::new(s,e,a,b))
    }
}

#[cfg(test)]
mod registry_tests{
    use super::*;
    #[test]fn parser_catalog_is_typed_and_separate(){
        let c=ParserCatalog::new().unwrap();
        assert_eq!(c.descriptors().len(),52);
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.ipu"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.avs3"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.xma"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.xbm"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.dvaudio"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.jpegxs"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.cavsvideo"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.avs2"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.vc1"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.hdr"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.jpegxl"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.ffv1"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.g729"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.dpx"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.xwd"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.qoi"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.pnm"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.adx"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.g723_1"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.bmp"));
        assert!(c.descriptors().iter().all(|x|x.operation()==fm_core::registry::Operation::Parse));
        let b=MemoryBudget::new(1024);
        assert!(c.open_av1("av1",StreamId(0),Epoch(0),b.clone()).is_ok());
        assert!(c.open_adts("adts").is_ok());
        assert!(c.open_mlp("mlp",StreamId(0),Epoch(0),None,b.clone()).is_ok());
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.vorbis"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.flac"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.png"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.aac_latm"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.dnxhd"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.webp"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.amr"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.dirac"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.parser.gif"));
        assert!(c.open_prores("prores",StreamId(0),Epoch(0),b.clone()).is_ok());
        assert!(c.open_jpeg2000("jpeg2000",StreamId(0),Epoch(0),b.clone()).is_ok());
        assert!(c.open_h261("h261",StreamId(0),Epoch(0),b.clone()).is_ok());
        assert!(c.open_gsm("gsm",StreamId(0),Epoch(0),b.clone()).is_ok());
        assert!(c.open_mjpeg("mjpeg",StreamId(0),Epoch(0),b.clone()).is_ok());
        assert!(c.open_mlp("truehd",StreamId(0),Epoch(0),None,b.clone()).is_ok());
        assert!(c.open_vvc("vvc",StreamId(0),Epoch(0),b.clone()).is_ok());
        assert!(c.open_h263("h263",StreamId(0),Epoch(0),b.clone()).is_ok());
        assert!(c.open_vp8("vp8",StreamId(0),Epoch(0)).is_ok());
        assert!(c.open_vp9("vp9",StreamId(0),Epoch(0)).is_ok());
        assert!(c.open_vp8("vp9",StreamId(0),Epoch(0)).is_err());
        assert!(c.open_av1("h264",StreamId(0),Epoch(0),b.clone()).is_err());
        assert!(c.open_mpeg4("mpeg4",StreamId(0),Epoch(0),b.clone()).is_ok());
        assert!(c.open_dts("dts",StreamId(0),Epoch(0),None,b.clone()).is_ok());
        assert!(c.open_ac3("eac3",StreamId(0),Epoch(0),None,b.clone()).is_err());
        assert!(c.open_mpegaudio("mp2",StreamId(0),Epoch(0),None,b,crate::mpeg_audio::MpegLayer::III).is_err());
    }
}
