//! Strict sequential RIFF/WAVE PCM16LE. A stream is one declared RIFF member:
//! data must be its last chunk. Bytes after the member are not probed (a pipe
//! need not close); trailing chunks *inside* the member are unsupported.
//! Only pre-data JUNK, PAD and INFO lists are discarded, and counted. Cue,
//! timeline, format extensions, and unknown chunks are not silently discarded.
//! Polling is cooperative; no guarantee of interrupting an OS call in progress.
use fm_core::cancellation::CancellationToken;
use fm_core::{ErrorKind, MediaError, Result};
use std::io::{ErrorKind as IoKind, Read, Write};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WavInfo {
    pub sample_rate: u32,
    pub channels: u16,
    /// Number of interleaved sample frames, not individual channel samples.
    pub frames: u64,
    pub skipped_chunks: u32,
}

/// Upper bound for a single PCM payload transfer, independent of sample rate.
pub const MAX_PCM_BLOCK_BYTES: usize = 4096;

const MAX_SKIPPED_CHUNKS: u32 = 64;
const MAX_SKIPPED_BYTES: u64 = 1024 * 1024;
const INVALID: ErrorKind = ErrorKind::InvalidData;
const UNSUPPORTED: ErrorKind = ErrorKind::Unsupported;
const STATE: ErrorKind = ErrorKind::InvalidState;

fn err(kind: ErrorKind, msg: &'static str) -> MediaError { MediaError::new(kind, msg) }
fn u16le(b: &[u8]) -> u16 { u16::from_le_bytes([b[0], b[1]]) }
fn u32le(b: &[u8]) -> u32 { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) }

fn exact<R: Read>(r: &mut R, mut dst: &mut [u8], t: &CancellationToken) -> Result<()> {
    while !dst.is_empty() {
        t.check()?;
        match r.read(dst) {
            Ok(0) => return Err(err(INVALID, "truncated WAV member")),
            Ok(n) if n <= dst.len() => dst = &mut dst[n..],
            Ok(_) => return Err(err(ErrorKind::Io, "reader returned invalid progress")),
            Err(e) if e.kind() == IoKind::Interrupted => continue,
            Err(e) if e.kind() == IoKind::UnexpectedEof => return Err(err(INVALID, "truncated WAV member")),
            Err(_) => return Err(err(ErrorKind::Io, "WAV read failed")),
        }
    }
    t.check()
}

fn emit<W: Write>(w: &mut W, mut src: &[u8], t: &CancellationToken) -> Result<()> {
    while !src.is_empty() {
        t.check()?;
        match w.write(src) {
            Ok(0) => return Err(err(ErrorKind::Io, "WAV write made no progress")),
            Ok(n) if n <= src.len() => src = &src[n..],
            Ok(_) => return Err(err(ErrorKind::Io, "writer returned invalid progress")),
            Err(e) if e.kind() == IoKind::Interrupted => continue,
            Err(_) => return Err(err(ErrorKind::Io, "WAV write failed")),
        }
    }
    t.check()
}

fn fields(rate: u32, channels: u16) -> Result<(u16, u32)> {
    if channels == 0 || rate == 0 { return Err(err(INVALID, "zero WAV rate or channels")); }
    if rate > 384_000 { return Err(err(UNSUPPORTED, "WAV rate exceeds 384 kHz draft limit")); }
    if channels > 2 { return Err(err(UNSUPPORTED, "only mono/stereo PCM is supported")); }
    let align = channels * 2;
    let rate_bytes = rate.checked_mul(u32::from(align))
        .ok_or(err(ErrorKind::Overflow, "WAV byte rate too large"))?;
    Ok((align, rate_bytes))
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Status { Active, Failed, Finished }

pub struct WavReader<R: Read> {
    input: R,
    info: WavInfo,
    remaining: u64,
    status: Status,
}
impl<R: Read> WavReader<R> {
    pub fn open(mut input: R, token: &CancellationToken) -> Result<Self> {
        let mut h = [0; 12];
        exact(&mut input, &mut h, token)?;
        if &h[..4] != b"RIFF" || &h[8..] != b"WAVE" {
            return Err(err(UNSUPPORTED, "expected little-endian RIFF/WAVE"));
        }
        let mut left = u64::from(u32le(&h[4..8])).checked_sub(4)
            .ok_or(err(INVALID, "RIFF size excludes WAVE tag"))?;
        let mut fmt = None;
        let mut skipped = 0;
        let mut skipped_bytes = 0_u64;
        loop {
            left = left.checked_sub(8).ok_or(err(INVALID, "missing or incomplete WAV chunk header"))?;
            let mut chunk = [0; 8];
            exact(&mut input, &mut chunk, token)?;
            let len = u64::from(u32le(&chunk[4..]));
            let span = len + (len & 1);
            left = left.checked_sub(span).ok_or(err(INVALID, "chunk overruns RIFF boundary"))?;
            match &chunk[..4] {
                b"fmt " => {
                    if fmt.is_some() { return Err(err(INVALID, "duplicate WAV format chunk")); }
                    if len < 16 { return Err(err(INVALID, "short WAV format chunk")); }
                    if len != 16 { return Err(err(UNSUPPORTED, "extended WAV format unsupported")); }
                    let mut b = [0; 16];
                    exact(&mut input, &mut b, token)?;
                    if u16le(&b) != 1 || u16le(&b[14..]) != 16 {
                        return Err(err(UNSUPPORTED, "expected signed 16-bit linear PCM"));
                    }
                    let channels = u16le(&b[2..]);
                    let rate = u32le(&b[4..]);
                    let (align, byte_rate) = fields(rate, channels)?;
                    if u16le(&b[12..]) != align || u32le(&b[8..]) != byte_rate {
                        return Err(err(INVALID, "inconsistent PCM block alignment or byte rate"));
                    }
                    fmt = Some((rate, channels, align));
                }
                b"data" => {
                    let (sample_rate, channels, align) = fmt.ok_or(err(INVALID, "data precedes format"))?;
                    if len % u64::from(align) != 0 { return Err(err(INVALID, "partial sample frame")); }
                    if left != 0 { return Err(err(UNSUPPORTED, "chunks after WAV data unsupported")); }
                    let frames = len / u64::from(align);
                    let info = WavInfo { sample_rate, channels, frames, skipped_chunks: skipped };
                    return Ok(Self { input, info, remaining: frames, status: Status::Active });
                }
                id @ (b"JUNK" | b"PAD " | b"LIST") => {
                    if skipped == MAX_SKIPPED_CHUNKS || span > MAX_SKIPPED_BYTES - skipped_bytes {
                        return Err(err(ErrorKind::ResourceLimit, "WAV skipped chunk budget exceeded"));
                    }
                    skipped_bytes += span;
                    skipped += 1;
                    let mut pending = span;
                    if id == b"LIST" {
                        if len < 4 { return Err(err(INVALID, "short LIST form")); }
                        let mut form = [0; 4];
                        exact(&mut input, &mut form, token)?;
                        if &form != b"INFO" { return Err(err(UNSUPPORTED, "non-INFO WAV list unsupported")); }
                        pending -= 4;
                    }
                    let mut scratch = [0; 4096];
                    while pending > 0 {
                        let n = pending.min(scratch.len() as u64) as usize;
                        exact(&mut input, &mut scratch[..n], token)?;
                        pending -= n as u64;
                    }
                }
                _ => return Err(err(UNSUPPORTED, "unsupported WAV chunk")),
            }
        }
    }

    pub fn info(&self) -> WavInfo { self.info }

    /// Fill an aligned prefix with interleaved PCM16LE. An oversized destination
    /// is permitted, but at most MAX_PCM_BLOCK_BYTES are read per call. A zero
    /// result means declared data EOF, not a short OS read. The suffix beyond
    /// the returned count is unchanged. On an I/O or mid-read cancellation
    /// error, discard the destination: a prefix may have been overwritten and
    /// the reader cannot be retried.
    pub fn read_pcm(&mut self, dst: &mut [u8], token: &CancellationToken) -> Result<usize> {
        if self.status != Status::Active { return Err(err(STATE, "WAV reader no longer active")); }
        token.check()?;
        let align = usize::from(self.info.channels) * 2;
        if dst.is_empty() || dst.len() % align != 0 {
            return Err(err(INVALID, "PCM destination must contain whole frames"));
        }
        let count = (dst.len().min(MAX_PCM_BLOCK_BYTES) / align) as u64;
        let frames = count.min(self.remaining);
        let bytes = frames as usize * align; // bounded by MAX_PCM_BLOCK_BYTES
        if bytes != 0 {
            if let Err(e) = exact(&mut self.input, &mut dst[..bytes], token) {
                self.status = Status::Failed;
                return Err(e);
            }
            self.remaining -= frames;
        }
        Ok(bytes)
    }

    pub fn read_frame(&mut self, frame: &mut [i16], token: &CancellationToken) -> Result<bool> {
        if self.status != Status::Active { return Err(err(STATE, "WAV reader no longer active")); }
        token.check()?;
        if frame.len() != usize::from(self.info.channels) { return Err(err(INVALID, "wrong PCM destination width")); }
        let mut b = [0; 4];
        if self.read_pcm(&mut b[..frame.len() * 2], token)? == 0 { return Ok(false); }
        for (i, dst) in frame.iter_mut().enumerate() {
            *dst = i16::from_le_bytes([b[2*i], b[2*i+1]]);
        }
        Ok(true)
    }

    pub fn finish(&mut self, token: &CancellationToken) -> Result<()> {
        token.check()?;
        if self.status != Status::Active || self.remaining != 0 {
            return Err(err(STATE, "WAV reader not active or not fully consumed"));
        }
        self.status = Status::Finished;
        Ok(())
    }
}

pub struct WavWriter<W: Write> {
    output: W,
    channels: u16,
    remaining: u64,
    status: Status,
}
impl<W: Write> WavWriter<W> {
    /// Input metadata cannot be reproduced. A caller intentionally discarding
    /// it must construct an output description with skipped_chunks = 0.
    pub fn open(mut output: W, info: WavInfo, token: &CancellationToken) -> Result<Self> {
        token.check()?;
        if info.skipped_chunks != 0 { return Err(err(UNSUPPORTED, "writer cannot reproduce skipped chunks")); }
        let (align, byte_rate) = fields(info.sample_rate, info.channels)?;
        let bytes = info.frames.checked_mul(u64::from(align))
            .and_then(|b| u32::try_from(b).ok()).ok_or(err(ErrorKind::Overflow, "PCM data exceeds RIFF32"))?;
        let riff_len = bytes.checked_add(36).ok_or(err(ErrorKind::Overflow, "file exceeds RIFF32"))?;
        // Construct a canonical 44-byte header with no seek-back or trailer.
        let mut h = [0_u8; 44];
        h[..4].copy_from_slice(b"RIFF"); h[4..8].copy_from_slice(&riff_len.to_le_bytes());
        h[8..16].copy_from_slice(b"WAVEfmt "); h[16..20].copy_from_slice(&16_u32.to_le_bytes());
        h[20..22].copy_from_slice(&1_u16.to_le_bytes()); h[22..24].copy_from_slice(&info.channels.to_le_bytes());
        h[24..28].copy_from_slice(&info.sample_rate.to_le_bytes()); h[28..32].copy_from_slice(&byte_rate.to_le_bytes());
        h[32..34].copy_from_slice(&align.to_le_bytes()); h[34..36].copy_from_slice(&16_u16.to_le_bytes());
        h[36..40].copy_from_slice(b"data"); h[40..44].copy_from_slice(&bytes.to_le_bytes());
        emit(&mut output, &h, token)?;
        Ok(Self { output, channels: info.channels, remaining: info.frames, status: Status::Active })
    }

    /// Write one complete block of interleaved PCM16LE, without buffering or
    /// seeking. A bad shape/size or excess declared frames is rejected before
    /// writing any bytes. An I/O or mid-write cancellation error is terminal:
    /// the sink may already contain a prefix and must not be published.
    pub fn write_pcm(&mut self, src: &[u8], token: &CancellationToken) -> Result<()> {
        token.check()?;
        if self.status != Status::Active || self.remaining == 0 {
            return Err(err(STATE, "WAV writer closed or full"));
        }
        let align = usize::from(self.channels) * 2;
        if src.is_empty() || src.len() % align != 0 {
            return Err(err(INVALID, "PCM source must contain whole frames"));
        }
        if src.len() > MAX_PCM_BLOCK_BYTES {
            return Err(err(ErrorKind::ResourceLimit, "PCM block exceeds transfer limit"));
        }
        let frames = (src.len() / align) as u64;
        if frames > self.remaining {
            return Err(err(STATE, "PCM block exceeds remaining WAV frames"));
        }
        if let Err(e) = emit(&mut self.output, src, token) {
            self.status = Status::Failed;
            return Err(e);
        }
        self.remaining -= frames;
        Ok(())
    }

    pub fn write_frame(&mut self, frame: &[i16], token: &CancellationToken) -> Result<()> {
        token.check()?;
        if self.status != Status::Active || self.remaining == 0 { return Err(err(STATE, "WAV writer closed or full")); }
        if frame.len() != usize::from(self.channels) { return Err(err(INVALID, "wrong PCM source width")); }
        let mut b = [0; 4];
        for (i, x) in frame.iter().enumerate() { b[2*i..2*i+2].copy_from_slice(&x.to_le_bytes()); }
        self.write_pcm(&b[..frame.len() * 2], token)
    }

    pub fn finish(&mut self, token: &CancellationToken) -> Result<()> {
        token.check()?;
        if self.status != Status::Active || self.remaining != 0 {
            return Err(err(STATE, "WAV writer not active or sample count incomplete"));
        }
        self.status = Status::Failed;
        loop {
            token.check()?;
            match self.output.flush() {
                Ok(()) => break,
                Err(e) if e.kind() == IoKind::Interrupted => continue,
                Err(_) => return Err(err(ErrorKind::Io, "WAV output flush failed")),
            }
        }
        token.check()?;
        self.status = Status::Finished;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::cancellation::CancellationSource;
    use std::io::{self, Cursor};

    // Two stereo frames: (-32768, 32767), (-1, 0x1234), at 8000 Hz.
    const STEREO: &[u8] = b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x40\x1f\0\0\0\x7d\0\0\x04\0\x10\0data\x08\0\0\0\0\x80\xff\x7f\xff\xff\x34\x12";
    fn token() -> CancellationToken { CancellationSource::new(None).token() }
    fn stereo() -> WavInfo { WavInfo { sample_rate:8000, channels:2, frames:2, skipped_chunks:0 } }
    fn pre(bytes: &[u8]) -> Vec<u8> {
        let mut v = STEREO.to_vec();
        v.splice(12..12, bytes.iter().copied());
        let size = (v.len() - 8) as u32;
        v[4..8].copy_from_slice(&size.to_le_bytes()); v
    }
    fn open_err(data: &[u8]) -> ErrorKind {
        WavReader::open(data, &token()).err().expect("bad WAV must fail").kind
    }

    #[test]
    fn golden_stereo_samples_and_canonical_bytes() {
        let t=token();
        let mut src=WavReader::open(STEREO,&t).unwrap();
        assert_eq!(src.info(),stereo());
        assert_eq!(src.finish(&t).unwrap_err().kind,STATE);
        let mut bytes=Vec::new();
        let mut dst=WavWriter::open(&mut bytes,src.info(),&t).unwrap();
        for want in [[i16::MIN,i16::MAX],[-1,0x1234]] {
            let mut actual=[0;2];
            assert!(src.read_frame(&mut actual,&t).unwrap());
            assert_eq!(actual,want);
            dst.write_frame(&actual,&t).unwrap();
        }
        assert!(!src.read_frame(&mut [0;2],&t).unwrap());
        assert_eq!(dst.write_frame(&[0;2],&t).unwrap_err().kind,STATE);
        src.finish(&t).unwrap(); dst.finish(&t).unwrap();
        assert_eq!(bytes.as_slice(),STEREO);
    }

    #[test]
    fn zero_mono_does_not_read_past_member() {
        let t=token();
        let mut bytes=Vec::new();
        let info=WavInfo { channels:1, frames:0, ..stereo() };
        WavWriter::open(&mut bytes,info,&t).unwrap().finish(&t).unwrap();
        assert_eq!(bytes.len(),44);
        bytes.extend_from_slice(b"NEXT");
        let mut pipe=Cursor::new(bytes);
        let mut reader=WavReader::open(&mut pipe,&t).unwrap();
        assert_eq!(reader.info(),info);
        assert!(!reader.read_frame(&mut [0],&t).unwrap());
        reader.finish(&t).unwrap();
        assert_eq!(pipe.position(),44);
    }

    #[test]
    fn aligned_skip_is_counted_bounded_and_not_silently_emitted() {
        let t=token();
        let v=pre(b"JUNK\x01\0\0\0z\0LIST\x04\0\0\0INFO");
        let mut src=WavReader::open(v.as_slice(),&t).unwrap();
        assert_eq!(src.info().skipped_chunks,2);
        let mut frame=[0;2]; src.read_frame(&mut frame,&t).unwrap();
        assert_eq!(frame,[i16::MIN,i16::MAX]);
        let mut dst=Vec::new();
        let e=WavWriter::open(&mut dst,src.info(),&t).err().unwrap();
        assert_eq!(e.kind,UNSUPPORTED); assert!(dst.is_empty());
        assert_eq!(open_err(&pre(b"LIST\x04\0\0\0wavl")),UNSUPPORTED);
        assert_eq!(open_err(&pre(b"cue \0\0\0\0")),UNSUPPORTED);
        assert_eq!(open_err(&pre(&b"PAD \0\0\0\0".repeat(65))),ErrorKind::ResourceLimit);
        let mut huge=b"RIFF\0\0\0\0WAVEJUNK\0\0\0\0".to_vec();
        huge[4..8].copy_from_slice(&(12_u32+1024*1024+2).to_le_bytes());
        huge[16..20].copy_from_slice(&(1024_u32*1024+2).to_le_bytes());
        assert_eq!(open_err(&huge),ErrorKind::ResourceLimit);
    }

    #[test]
    fn rejects_inconsistent_bounds_format_and_trailing_chunks() {
        for (off,value) in [(4,3),(16,15),(22,0),(24,0),(28,1),(32,1),(40,12),(40,6)] {
            let mut v=STEREO.to_vec();
            if [22,32].contains(&off) {v[off..off+2].copy_from_slice(&(value as u16).to_le_bytes());}
            else {v[off..off+4].copy_from_slice(&(value as u32).to_le_bytes());}
            assert_eq!(open_err(&v),INVALID,"offset {off}");
        }
        for (off,value) in [(20,3_u16),(22,3),(34,24)] {
            let mut v=STEREO.to_vec(); v[off..off+2].copy_from_slice(&value.to_le_bytes());
            assert_eq!(open_err(&v),UNSUPPORTED);
        }
        let mut v=STEREO.to_vec(); v[4..8].copy_from_slice(&52_u32.to_le_bytes());
        v.extend_from_slice(b"JUNK\0\0\0\0"); assert_eq!(open_err(&v),UNSUPPORTED);
        assert_eq!(open_err(&pre(&STEREO[12..36])),INVALID);
        assert_eq!(open_err(&pre(b"data\0\0\0\0")),INVALID);
    }

    #[test]
    fn short_payload_never_mutates_partial_frame_or_allows_retry() {
        let t=token(); let mut src=WavReader::open(&STEREO[..51],&t).unwrap();
        assert_eq!(src.read_frame(&mut [0],&t).unwrap_err().kind,INVALID);
        src.read_frame(&mut [0;2],&t).unwrap();
        let mut last=[7;2]; assert_eq!(src.read_frame(&mut last,&t).unwrap_err().kind,INVALID);
        assert_eq!(last,[7;2]);
        assert_eq!(src.read_frame(&mut last,&t).unwrap_err().kind,STATE);
        assert_eq!(src.finish(&t).unwrap_err().kind,STATE);
    }

    #[test]
    fn writer_preflights_lengths_and_rejects_unfilled_finish() {
        let t=token(); let mut v=Vec::new();
        for (info,kind) in [
            (WavInfo { frames:u64::MAX,..stereo() },ErrorKind::Overflow),
            (WavInfo { frames:u64::from(u32::MAX)/4,..stereo() },ErrorKind::Overflow),
            (WavInfo { sample_rate:384001,..stereo() },UNSUPPORTED),
        ] {assert_eq!(WavWriter::open(&mut v,info,&t).err().unwrap().kind,kind);}
        assert!(v.is_empty());
        let mut w=WavWriter::open(&mut v,stereo(),&t).unwrap();
        assert_eq!(w.finish(&t).unwrap_err().kind,STATE);
        assert_eq!(w.write_frame(&[0],&t).unwrap_err().kind,INVALID);
        w.write_frame(&[1,2],&t).unwrap();
        assert_eq!(w.finish(&t).unwrap_err().kind,STATE);
        w.write_frame(&[3,4],&t).unwrap(); w.finish(&t).unwrap();
        assert_eq!(w.finish(&t).unwrap_err().kind,STATE);
    }

    struct CutWrite { bytes: Vec<u8>, limit: usize, fail_flush: bool }
    impl Write for CutWrite {
        fn write(&mut self, data:&[u8]) -> io::Result<usize> {
            let n=data.len().min(1).min(self.limit-self.bytes.len());
            self.bytes.extend_from_slice(&data[..n]); Ok(n)
        }
        fn flush(&mut self) -> io::Result<()> {
            if self.fail_flush {Err(io::Error::other("flush"))} else {Ok(())}
        }
    }

    #[test]
    fn partial_write_and_flush_errors_are_terminal() {
        let t=token(); let mut sink=CutWrite {bytes:Vec::new(),limit:45,fail_flush:false};
        let mut writer=WavWriter::open(&mut sink,stereo(),&t).unwrap();
        assert_eq!(writer.write_frame(&[0,0],&t).unwrap_err().kind,ErrorKind::Io);
        assert_eq!(writer.write_frame(&[0,0],&t).unwrap_err().kind,STATE);
        assert_eq!(writer.finish(&t).unwrap_err().kind,STATE);
        assert_eq!(sink.bytes.len(),45);
        let mut sink=CutWrite {bytes:Vec::new(),limit:44,fail_flush:true};
        let mut writer=WavWriter::open(&mut sink,WavInfo {frames:0,..stereo()},&t).unwrap();
        assert_eq!(writer.finish(&t).unwrap_err().kind,ErrorKind::Io);
        assert_eq!(writer.finish(&t).unwrap_err().kind,STATE);
    }

    #[test]
    fn cancellation_after_short_read_stops_without_another_read() {
        struct Trip<'a> { stream:&'a [u8], source:&'a CancellationSource, pos:usize }
        impl Read for Trip<'_> {
            fn read(&mut self,b:&mut [u8]) -> io::Result<usize> {
                if self.pos >= 45 {panic!("read after cancellation");}
                b[0]=self.stream[self.pos]; self.pos+=1;
                if self.pos == 45 {self.source.cancel();}
                Ok(1)
            }
        }
        let source=CancellationSource::new(None); let t=source.token();
        let mut input=Trip {stream:STEREO,source:&source,pos:0};
        let mut reader=WavReader::open(&mut input,&t).unwrap();
        let mut samples=[7;2];
        assert_eq!(reader.read_frame(&mut samples,&t).unwrap_err().kind,ErrorKind::Cancelled);
        assert_eq!(samples,[7;2]);
        assert_eq!(reader.read_frame(&mut samples,&token()).unwrap_err().kind,STATE);
        assert_eq!(input.pos,45);
    }

    #[test]
    fn block_io_obeys_cap_member_end_and_mixes_with_frame_calls() {
        let t = token();
        for channels in [1_u16, 2] {
            let align = usize::from(channels) * 2;
            let info = WavInfo { channels, frames: (4096 / align + 3) as u64, ..stereo() };
            let mut wav = Vec::new();
            let raw: Vec<u8> = (0..4096).map(|i| (i * 17 + 3) as u8).collect();
            let tail = [0xde_u8, 0xad, 0xff, 0x80];
            let mut w = WavWriter::open(&mut wav, info, &t).unwrap();
            w.write_pcm(&raw, &t).unwrap();
            w.write_frame(&[i16::MIN, 19][..usize::from(channels)], &t).unwrap();
            w.write_pcm(&tail[..align], &t).unwrap();
            w.write_pcm(&tail[..align], &t).unwrap();
            w.finish(&t).unwrap();
            let expected = wav[44..].to_vec();
            assert_eq!(&expected[..4096], raw);
            wav.extend_from_slice(b"NEXT");
            let mut input = wav.as_slice();
            let mut r = WavReader::open(&mut input, &t).unwrap();
            let mut dst = [0xa5; 8192];
            assert_eq!(r.read_pcm(&mut dst, &t).unwrap(), 4096);
            assert_eq!(&dst[..4096], raw);
            assert!(dst[4096..].iter().all(|&b| b == 0xa5));
            let mut frame = [123;2];
            assert!(r.read_frame(&mut frame[..usize::from(channels)], &t).unwrap());
            assert_eq!(frame[0], i16::MIN);
            if channels == 2 { assert_eq!(frame[1], 19); }
            dst.fill(0xa5);
            assert_eq!(r.read_pcm(&mut dst, &t).unwrap(), 2*align);
            assert_eq!(&dst[..2*align], &expected[4096+align..]);
            assert!(dst[2*align..].iter().all(|&b| b == 0xa5));
            assert_eq!(r.read_pcm(&mut dst, &t).unwrap(), 0);
            r.finish(&t).unwrap();
            assert_eq!(input, b"NEXT");
        }
    }

    #[test]
    fn malformed_blocks_neither_consume_nor_emit_partial_audio() {
        let t = token();
        let mut r = WavReader::open(STEREO, &t).unwrap();
        let mut out = Vec::new();
        let mut w = WavWriter::open(&mut out, stereo(), &t).unwrap();
        for bytes in [0,1,2,3,5,7] {
            assert_eq!(r.read_pcm(&mut [0;8][..bytes], &t).unwrap_err().kind, INVALID);
            assert_eq!(w.write_pcm(&[0;8][..bytes], &t).unwrap_err().kind, INVALID);
        }
        assert_eq!(w.write_pcm(&[0;4100], &t).unwrap_err().kind, ErrorKind::ResourceLimit);
        assert_eq!(w.write_pcm(&[0;12], &t).unwrap_err().kind, STATE);
        let mut block = [0;8];
        assert_eq!(r.read_pcm(&mut block, &t).unwrap(), 8);
        assert_eq!(block, STEREO[44..]);
        assert_eq!(r.read_pcm(&mut [], &t).unwrap_err().kind, INVALID);
        w.write_pcm(&block, &t).unwrap();
        r.finish(&t).unwrap(); w.finish(&t).unwrap();
        assert_eq!(out.as_slice(), STEREO);
    }

    #[test]
    fn partial_block_error_is_terminal_and_cannot_replay_prefix() {
        let t = token();
        let mut source = &STEREO[..50]; // 1.5 stereo frames physically available
        let mut r = WavReader::open(&mut source, &t).unwrap();
        let mut block = [0;8];
        assert_eq!(r.read_pcm(&mut block, &t).unwrap_err().kind, INVALID);
        assert_eq!(r.read_pcm(&mut block, &t).unwrap_err().kind, STATE);
        assert!(r.finish(&t).is_err());
        assert!(source.is_empty());
        let mut sink = CutWrite { bytes: Vec::new(), limit:50, fail_flush:false };
        let mut w = WavWriter::open(&mut sink, stereo(), &t).unwrap();
        assert_eq!(w.write_pcm(&STEREO[44..], &t).unwrap_err().kind, ErrorKind::Io);
        assert_eq!(w.write_pcm(&STEREO[44..48], &t).unwrap_err().kind, STATE);
        assert!(w.finish(&t).is_err());
        assert_eq!(sink.bytes.as_slice(), &STEREO[..50]);
    }

    #[test]
    fn large_block_uses_one_payload_call_when_stream_makes_full_progress() {
        struct Sink { bytes: Vec<u8>, writes: Vec<usize>, flushes: u8 }
        impl Write for Sink {
            fn write(&mut self, b:&[u8]) -> io::Result<usize> {
                self.writes.push(b.len()); self.bytes.extend_from_slice(b); Ok(b.len())
            }
            fn flush(&mut self) -> io::Result<()> { self.flushes += 1; Ok(()) }
        }
        let info=WavInfo { channels:2, frames:1025, ..stereo() };
        let t=token();
        let mut sink=Sink { bytes:vec![], writes:vec![], flushes:0 };
        let mut w=WavWriter::open(&mut sink, info, &t).unwrap();
        w.write_pcm(&[0x97;4096], &t).unwrap();
        w.write_pcm(&[2,3,4,5], &t).unwrap();
        w.finish(&t).unwrap();
        assert_eq!(sink.writes, [44,4096,4]);
        assert_eq!(sink.flushes, 1);
        struct Source<'a> { input:&'a [u8], reads:Vec<usize> }
        impl Read for Source<'_> {
            fn read(&mut self, b:&mut [u8]) -> io::Result<usize> {
                self.reads.push(b.len()); self.input.read(b)
            }
        }
        let mut source=Source { input:&sink.bytes, reads:vec![] };
        let mut r=WavReader::open(&mut source,&t).unwrap();
        let mut dst=[0;8192];
        assert_eq!(r.read_pcm(&mut dst,&t).unwrap(),4096);
        assert!(dst[..4096].iter().all(|&b| b==0x97));
        assert_eq!(r.read_pcm(&mut dst,&t).unwrap(),4);
        assert_eq!(&dst[..4], &[2,3,4,5]);
        assert_eq!(r.read_pcm(&mut dst,&t).unwrap(),0);
        r.finish(&t).unwrap();
        assert_eq!(source.reads, [12,8,16,8,4096,4]);
    }
}
