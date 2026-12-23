//! ADTS transport framing, not AAC audio decode or validation of the raw_data_block.
//! MPEG-4 AAC-LC, one raw_data_block, CRC absent, mono/stereo; no PCE parsing,
//! HE-AAC inference, implicit reconfiguration, resynchronisation or timestamp guessing.
use fm_core::packet::{PacketAnnotations, PacketHeader};
use fm_core::{ErrorKind, MediaError, Packet, Result};

const HEADER_BYTES: usize = 7;
pub const MAX_FRAME_BYTES: usize = 8191; // 13-bit frame_length, including header
const SAMPLE_RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000,
    12_000, 11_025, 8_000, 7_350,
];

fn invalid(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, msg) }
fn unsupported(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, msg) }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdtsHeader {
    pub frame_len: usize,
    pub sample_rate: u32,
    pub channels: u8,
    /// Two-byte MPEG-4 AudioSpecificConfig, audioObjectType = 2.
    pub asc: [u8; 2],
}

/// Parse the fixed 7 bytes only: payload may not have arrived yet.
pub fn parse_header(input: &[u8]) -> Result<AdtsHeader> {
    let h = input.get(..HEADER_BYTES).ok_or_else(|| invalid("truncated ADTS header"))?;
    if h[0] != 0xff || h[1] >> 4 != 0xf { return Err(invalid("ADTS syncword missing")); }
    if h[1] & 6 != 0 { return Err(invalid("nonzero ADTS layer")); }
    if h[1] & 8 != 0 { return Err(unsupported("MPEG-2 ADTS not in profile")); }
    if h[1] & 1 == 0 { return Err(unsupported("CRC-protected ADTS not in profile")); }
    if h[2] >> 6 != 1 { return Err(unsupported("ADTS requires AAC-LC profile")); }
    let index = (h[2] >> 2) & 15;
    let sample_rate = *SAMPLE_RATES.get(usize::from(index))
        .ok_or_else(|| invalid("invalid ADTS sampling frequency index"))?;
    let channels = ((h[2] & 1) << 2) | (h[3] >> 6);
    if !matches!(channels, 1 | 2) { return Err(unsupported("ADTS supports explicit mono/stereo only")); }
    if h[6] & 3 != 0 { return Err(unsupported("multiple raw data blocks in ADTS")); }
    let frame_len = (usize::from(h[3] & 3) << 11) | (usize::from(h[4]) << 3)
        | usize::from(h[5] >> 5);
    if frame_len <= HEADER_BYTES { return Err(invalid("empty or undersized ADTS frame")); }
    // ASC: 5-bit AOT, 4-bit frequency index, 4-bit channel config, 3 zero GA flags.
    let asc = [(2 << 3) | (index >> 1), ((index & 1) << 7) | (channels << 3)];
    Ok(AdtsHeader { frame_len, sample_rate, channels, asc })
}

/// One exact frame only; return its configuration and a zero-copy raw payload.
pub fn strip_frame(input: &[u8]) -> Result<([u8; 2], &[u8])> {
    let h = parse_header(input)?;
    if input.len() != h.frame_len { return Err(invalid("ADTS packet is not exactly one complete frame")); }
    Ok((h.asc, &input[HEADER_BYTES..]))
}

/// Packet-level BSF: return ASC separately, preserve raw ordered tags and timing.
/// Position remains the position of the original transport packet. Side data
/// is rejected, not silently discarded or assumed valid in the new framing.
pub fn strip_packet(input: &Packet) -> Result<([u8; 2], Packet)> {
    if !input.side_data().is_empty() {
        return Err(unsupported("cannot translate ADTS packet side data"));
    }
    let (asc, _) = strip_frame(input.payload().as_slice())?;
    let raw = input.payload().slice(HEADER_BYTES..input.payload().len())?;
    let mut annotations = PacketAnnotations::default();
    for entry in input.metadata() { annotations.push_tag(entry.clone())?; }
    let header = PacketHeader { pts: input.pts(), dts: input.dts(), duration: input.duration(),
        position: input.position(), flags: input.flags() };
    Ok((asc, Packet::new(input.stream(), input.epoch(), raw, header, annotations)?))
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum State { Open, Finished, Failed }

/// Bounded, pull-drained stream parser. No heap storage, compaction, or lookahead
/// into a following frame. It accepts a single ASC for its lifetime.
pub struct AdtsParser {
    data: [u8; MAX_FRAME_BYTES],
    len: usize,
    header: Option<AdtsHeader>,
    config: Option<[u8; 2]>,
    state: State,
}

impl Default for AdtsParser {
    fn default() -> Self { Self::new() }
}

impl AdtsParser {
    pub fn new() -> Self {
        Self { data: [0; MAX_FRAME_BYTES], len: 0, header: None, config: None, state: State::Open }
    }

    /// Consume at most one frame boundary. If a frame is ready, returns 0 until
    /// drain. Retry the unconsumed suffix after draining. On error the stream is
    /// terminal; the failed call's bytes must not be replayed into this parser.
    pub fn feed(&mut self, input: &[u8]) -> Result<usize> {
        if self.state != State::Open {
            return Err(MediaError::new(ErrorKind::InvalidState, "ADTS input is closed"));
        }
        let mut used = 0;
        if self.header.is_none() {
            used = (HEADER_BYTES - self.len).min(input.len());
            self.data[self.len..self.len + used].copy_from_slice(&input[..used]);
            self.len += used;
            if self.len < HEADER_BYTES { return Ok(used); }
            let h = match parse_header(&self.data[..HEADER_BYTES]) {
                Ok(h) => h,
                Err(e) => { self.state = State::Failed; return Err(e); }
            };
            if self.config.is_some_and(|cfg| cfg != h.asc) {
                self.state = State::Failed;
                return Err(unsupported("ADTS configuration changed within stream"));
            }
            self.header = Some(h);
            self.config = Some(h.asc);
        }
        if let Some(h) = self.header {
            let count = (h.frame_len - self.len).min(input.len() - used);
            self.data[self.len..self.len + count].copy_from_slice(&input[used..used + count]);
            self.len += count;
            used += count;
        }
        Ok(used)
    }

    /// Borrow a complete raw AAC block. The returned reference prevents reuse
    /// of its storage until the caller has finished consuming it.
    pub fn drain(&mut self) -> Result<Option<(AdtsHeader, &[u8])>> {
        if self.state == State::Failed {
            return Err(MediaError::new(ErrorKind::InvalidState, "ADTS parser failed"));
        }
        if let Some(h) = self.header {
            if h.frame_len == self.len {
                self.len = 0;
                self.header = None;
                return Ok(Some((h, &self.data[HEADER_BYTES..h.frame_len])));
            }
        }
        Ok(None)
    }

    /// Signal EOF. Empty streams are valid. A final complete but undrained
    /// frame remains available exactly once; a partial frame is a hard error.
    pub fn finish(&mut self) -> Result<()> {
        if self.state == State::Failed {
            return Err(MediaError::new(ErrorKind::InvalidState, "ADTS parser failed"));
        }
        if self.len != 0 && !self.header.is_some_and(|h| self.len == h.frame_len) {
            self.state = State::Failed;
            return Err(invalid("truncated ADTS frame at EOF"));
        }
        self.state = State::Finished;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // First complete frame from 1024 zero stereo S16LE samples (44.1 kHz),
    // encoded independently by distribution FFmpeg 7.1.6 native AAC +bitexact.
    // Oracle fixture for transport only, not a 9.1 baseline or audio decoder.
    const STEREO: &[u8] = &[0xff, 0xf1, 0x50, 0x80, 0x01, 0xbf, 0xfc,
                             0x21, 0x10, 0x04, 0x60, 0x8c, 0x1c];

    #[test]
    fn known_44100_stereo_frame_and_exact_one_frame_requirement() {
        let h = parse_header(&STEREO[..7]).unwrap();
        assert_eq!(h, AdtsHeader { frame_len: 13, sample_rate: 44_100, channels: 2, asc: [0x12, 0x10] });
        let (asc, body) = strip_frame(STEREO).unwrap();
        assert_eq!((asc, body), (h.asc, &STEREO[7..]));
        assert_eq!(body.as_ptr(), STEREO[7..].as_ptr());
        for len in 0..STEREO.len() { assert!(strip_frame(&STEREO[..len]).is_err()); }
        assert!(strip_frame(&[STEREO, STEREO].concat()).is_err());
    }

    #[test]
    fn field_checks_and_all_rates() {
        let mutate = |byte: usize, value: u8| {
            let mut h = STEREO[..7].to_vec();
            h[byte] = value;
            h
        };
        for (byte, value, kind) in [
            (0,0xfe,ErrorKind::InvalidData), (1,0xe1,ErrorKind::InvalidData),
            (1,0xf3,ErrorKind::InvalidData), (1,0xf9,ErrorKind::Unsupported),
            (1,0xf0,ErrorKind::Unsupported), (2,0x10,ErrorKind::Unsupported),
            (3,0,ErrorKind::Unsupported), (3,0xc0,ErrorKind::Unsupported),
            (2,0x51,ErrorKind::Unsupported), (6,0xff,ErrorKind::Unsupported),
            (4,0,ErrorKind::InvalidData),
        ] { assert_eq!(parse_header(&mutate(byte,value)).unwrap_err().kind, kind); }
        for i in 0..16u8 {
            let mut h = mutate(2, 0x40 | (i << 2) | 2); // private_bit is independent
            h[3] = 0x40 | 0x3c; // mono, and flags unrelated to frame_length
            if i < 13 {
                let v = parse_header(&h).unwrap();
                assert_eq!((v.channels, v.sample_rate), (1, SAMPLE_RATES[usize::from(i)]));
                assert_eq!(u16::from_be_bytes(v.asc), (2u16<<11)|(u16::from(i)<<7)|(1<<3));
            } else { assert_eq!(parse_header(&h).unwrap_err().kind, ErrorKind::InvalidData); }
        }
        let mut h = STEREO[..7].to_vec();
        h[4] = 0; h[5] = 7<<5;
        assert!(parse_header(&h).is_err());
    }

    fn send_part(parser: &mut AdtsParser, mut chunk: &[u8], bodies: &mut Vec<Vec<u8>>) {
        while !chunk.is_empty() {
            let used = parser.feed(chunk).unwrap();
            assert!(used > 0);
            chunk = &chunk[used..];
            if let Some((_, body)) = parser.drain().unwrap() { bodies.push(body.to_vec()); }
        }
    }

    #[test]
    fn all_single_split_points_and_bytewise_multiframe() {
        let sequence = [STEREO, STEREO, STEREO].concat();
        for split in 0..=sequence.len() {
            let mut parser = AdtsParser::new();
            let mut bodies = Vec::new();
            send_part(&mut parser, &sequence[..split], &mut bodies);
            send_part(&mut parser, &sequence[split..], &mut bodies);
            parser.finish().unwrap();
            assert_eq!(bodies, vec![STEREO[7..].to_vec(); 3]);
            assert!(parser.drain().unwrap().is_none());
        }
        let mut p = AdtsParser::new();
        let mut bodies = Vec::new();
        for byte in sequence.chunks(1) { send_part(&mut p, byte, &mut bodies); }
        p.finish().unwrap();
        assert_eq!(bodies, vec![STEREO[7..].to_vec(); 3]);
    }

    #[test]
    fn bounded_8191_backpressure_and_final_drain() {
        let mut frame = vec![0x82; MAX_FRAME_BYTES];
        frame[..7].copy_from_slice(&[0xff,0xf1,0x50,0x83,0xff,0xff,0xfc]);
        let mut p = AdtsParser::new();
        assert_eq!(p.feed(&[&frame[..], STEREO].concat()).unwrap(), MAX_FRAME_BYTES);
        assert_eq!(p.feed(STEREO).unwrap(), 0);
        p.finish().unwrap();
        let (h, payload) = p.drain().unwrap().unwrap();
        assert_eq!(h.frame_len, MAX_FRAME_BYTES);
        assert_eq!(payload, &frame[7..]);
        assert!(p.drain().unwrap().is_none());
        p.finish().unwrap();
        assert_eq!(p.feed(&[]).unwrap_err().kind, ErrorKind::InvalidState);
    }

    #[test]
    fn eof_changes_and_bad_sync_never_conceal_partial_or_bad_frames() {
        AdtsParser::default().finish().unwrap();
        for i in 1..STEREO.len() {
            let mut p = AdtsParser::new();
            assert_eq!(p.feed(&STEREO[..i]).unwrap(), i);
            assert!(p.drain().unwrap().is_none());
            assert_eq!(p.finish().unwrap_err().kind, ErrorKind::InvalidData);
            assert_eq!(p.feed(STEREO).unwrap_err().kind, ErrorKind::InvalidState);
        }
        for (idx, val, kind) in [(0,0,ErrorKind::InvalidData),(2,0x4c,ErrorKind::Unsupported),
                                 (3,0x40,ErrorKind::Unsupported)] {
            let mut altered = STEREO.to_vec();
            altered[idx] = val;
            let mut p = AdtsParser::new();
            p.feed(STEREO).unwrap(); assert!(p.drain().unwrap().is_some());
            assert_eq!(p.feed(&altered).unwrap_err().kind, kind);
            assert_eq!(p.drain().unwrap_err().kind, ErrorKind::InvalidState);
        }
    }

    #[test]
    fn packet_bsf_preserves_provenance_timing_flags_tags_and_refuses_side_data() {
        use fm_core::{Epoch, StreamId, TimeBase, Timestamp, SharedBytes, MemoryBudget};
        use fm_core::packet::{MetadataEntry, PacketFlags, SideData, SideDataKind};
        let budget = MemoryBudget::new(100);
        let bytes = |b: &[u8]| SharedBytes::copy_from_slice(&budget, b).unwrap();
        let t = TimeBase::new(1,44_100).unwrap();
        let mut annotations = PacketAnnotations::default();
        for val in [0xff,1] {
            annotations.push_tag(MetadataEntry { namespace: *b"test", key:bytes(b"x"), value:bytes(&[val]) }).unwrap();
        }
        let header = PacketHeader { pts:Some(Timestamp::new(-1024,t)), dts:None,
            duration:Some(Timestamp::new(1024,t)), position:Some(0),
            flags:PacketFlags {key:true, corrupt:false, discard:true} };
        let build = |a| Packet::new(StreamId(8),Epoch(9),bytes(STEREO),header,a).unwrap();
        let input = build(annotations.clone());
        let (asc, out) = strip_packet(&input).unwrap();
        assert_eq!(asc,[0x12,0x10]);
        assert_eq!((out.stream(),out.epoch()),(input.stream(),input.epoch()));
        assert_eq!((out.pts(),out.dts(),out.duration(),out.position(),out.flags()),
                   (header.pts,header.dts,header.duration,header.position,header.flags));
        assert_eq!(out.metadata().iter().map(|m| m.value.as_slice()[0]).collect::<Vec<_>>(),[0xff,1]);
        assert_eq!(out.payload().as_slice().as_ptr(),input.payload().as_slice()[7..].as_ptr());
        annotations.push_side(SideData { kind:SideDataKind::SkipSamples,data:bytes(&[1]) }).unwrap();
        assert_eq!(strip_packet(&build(annotations)).unwrap_err().kind, ErrorKind::Unsupported);
    }
}
