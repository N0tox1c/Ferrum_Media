//! Sequential PCM16 WAV processing with an explicit input and output handle.
//! No path lookup, seeking, worker queues, automatic job retry or fallback.
//! Cancellation is cooperative; it does not interrupt a blocking OS call.
use std::io::{self, Read, Write};
use fm_core::cancellation::CancellationToken;
use fm_core::{ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, Rounding, SharedBytes,
              StreamDesc, TimeBase, Timestamp};
use fm_core::codec::{Decoder, Encoder, PullOutcome, PushOutcome, PushResult};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::packet::PacketHeader;
use fm_core::packet_queue::PacketQueue;
use fm_core::provider::{BackendPolicy, Direction, Instance, OpenConfig};
use fm_core::registry::Provider;
use fm_core::session::{GuardedDecoder, GuardedEncoder};
use fm_core::stream_contract::validate_frame_against_stream;
use fm_core::timeline::SampleClock;
use crate::dsp;
use crate::plan::{self, JobSpec, ResolvedPlan, MAX_BLOCK_BYTES, PAYLOAD_BUDGET_BYTES};
use crate::wav::{WavInfo, WavReader, WavWriter};

#[derive(Debug)]
pub struct Report {
    pub plan: ResolvedPlan,
    /// Nonempty native PCM packets handled by each side of the DSP.
    pub input_packets: u64,
    pub output_packets: u64,
    /// Peak bytes charged to this job's shared media payload budget. Excludes
    /// fixed scratch arrays, provider metadata, I/O buffering and allocator overhead.
    pub peak_payload_bytes: usize,
    /// Bytes accepted by Write::write, not a durability guarantee.
    pub output_bytes: u64,
}

#[derive(Debug)]
pub struct Failure {
    pub error: MediaError,
    /// Includes every successful short write, even during header output and
    /// before a failed flush. A partial WAV must not be published as complete.
    pub output_bytes: u64,
}

struct Counted<'a, W> { sink: W, count: &'a mut u64 }
impl<W: Write> Write for Counted<'_, W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let n = self.sink.write(data)?;
        if n > data.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "sink returned invalid write count"));
        }
        // Classic RIFF size limits guarantee the sum is well below u64::MAX.
        *self.count += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { self.sink.flush() }
}

/// Header-only, at the beginning of the data chunk. Does not read the PCM
/// payload, attest to its presence or check physical EOF beyond this RIFF.
pub fn probe<R: Read>(input: R, token: &CancellationToken) -> Result<WavInfo> {
    token.check()?;
    Ok(WavReader::open(input, token)?.info())
}

fn invariant(message: &'static str) -> MediaError { MediaError::new(ErrorKind::Internal, message) }

fn accepted<T>(outcome: PushResult<T>) -> Result<()> {
    match outcome {
        Ok(PushOutcome::Accepted) => Ok(()),
        Ok(PushOutcome::NeedOutput(_)) => Err(invariant("empty native PCM stage unexpectedly backpressured")),
        Err(e) => Err(e.error),
    }
}

// 1:1 synchronous native PCM stage: submit one block, retrieve its output,
// then allow another block. This is intentionally not an arbitrary-codec scheduler.
fn transfer(queue: &mut PacketQueue, packet: Packet) -> Result<Packet> {
    accepted(queue.push(packet))?;
    queue.pop().ok_or_else(|| invariant("accepted PCM packet missing from queue"))
}

fn layout(channels: u16) -> Result<ChannelLayout> {
    match channels {
        1 => Ok(ChannelLayout::Mono),
        2 => Ok(ChannelLayout::Stereo),
        _ => Err(invariant("unexpected WAV channel count in resolved plan")),
    }
}

fn sample_clock(stream: &StreamDesc, rate: u32) -> Result<SampleClock> {
    let base = TimeBase::new(1,rate)?;
    if stream.time_base()!=Some(base) { return Err(invariant("PCM route time base differs from sample clock")); }
    SampleClock::new(stream.epoch(),rate,base,Some(0))
}

struct DecodeStage<'a, R: Read> {
    reader: WavReader<R>,
    session: GuardedDecoder,
    queue: PacketQueue,
    clock: SampleClock,
    stream: &'a StreamDesc,
    budget: &'a MemoryBudget,
    cached: Option<AudioFrame>,
    at: usize,
    packets: u64,
}
impl<R: Read> DecodeStage<'_, R> {
    fn refill(&mut self, token: &CancellationToken) -> Result<()> {
        let mut raw = [0; MAX_BLOCK_BYTES];
        let n = self.reader.read_pcm(&mut raw, token)?;
        if n == 0 { return Err(MediaError::new(ErrorKind::InvalidData, "PCM ended before the planned frame count")); }
        let info = self.reader.info();
        let stride = usize::from(info.channels)*2;
        if n > raw.len() || n%stride != 0 { return Err(invariant("demux returned an invalid PCM block length")); }
        let frames = n/stride;
        let pts = self.clock.now(Rounding::Floor)?.stamp;
        let duration = Some(Timestamp::new(frames as i64,self.clock.base()));
        let packet = Packet::new(self.stream.id(),self.stream.epoch(),
            SharedBytes::copy_from_slice(self.budget,&raw[..n])?,
            PacketHeader { pts, duration, ..Default::default() }, Default::default())?;
        let packet = transfer(&mut self.queue,packet)?;
        accepted(self.session.push_checked(packet,token))?;
        let PullOutcome::Item(frame) = self.session.pull_checked(token)? else {return Err(invariant("native decoder did not produce a PCM block"));};
        validate_frame_against_stream(self.stream,&frame)?;
        if frame.pts()!=pts || frame.duration()!=duration ||
            !frame.annotations().side_data().is_empty() || !frame.annotations().metadata().is_empty() {
            return Err(invariant("native PCM decoder changed block timing or annotations"));
        }
        let Frame::Audio(audio) = frame else {return Err(invariant("native decoder did not return audio"));};
        if audio.desc().samples_per_channel!=frames || audio.desc().channels!=layout(info.channels)? {
            return Err(invariant("native PCM decoder changed block sample count or speaker order"));
        }
        self.clock.advance(self.stream.epoch(),frames as u64,Rounding::Floor)?;
        self.cached=Some(audio); self.at=0; self.packets+=1;
        Ok(())
    }
    fn read(&mut self, lanes:&mut [i16], token:&CancellationToken)->Result<()> {
        if self.cached.is_none() { self.refill(token)?; }
        let frame=self.cached.as_ref().ok_or_else(||invariant("no decoded PCM block"))?;
        if lanes.len()!=frame.desc().channels.channels() {return Err(invariant("DSP requested wrong PCM width"));}
        for (c,v) in lanes.iter_mut().enumerate() { *v=frame.sample(c,self.at)?; }
        self.at+=1;
        if self.at==frame.desc().samples_per_channel { self.cached=None; }
        Ok(())
    }
    fn finish(&mut self, token:&CancellationToken)->Result<()> {
        if self.cached.is_some() || self.clock.samples()!=self.reader.info().frames {
            return Err(invariant("DSP did not consume full native PCM input"));
        }
        self.reader.finish(token)?;
        self.queue.close()?;
        if !self.queue.is_drained(){return Err(invariant("PCM decoder ingress not drained"));}
        self.session.finish()?;
        if !matches!(self.session.pull_checked(token)?,PullOutcome::Eof) {return Err(invariant("unexpected delayed PCM decoder output"));}
        Ok(())
    }
}
struct EncodeStage<'a,W:Write> {
    writer:WavWriter<W>,
    session:GuardedEncoder,
    queue:PacketQueue,
    clock:SampleClock,
    stream:&'a StreamDesc,
    budget:&'a MemoryBudget,
    info:WavInfo,
    scratch:[u8;MAX_BLOCK_BYTES],
    used:usize,
    packets:u64,
}
impl<W:Write> EncodeStage<'_,W> {
    fn write(&mut self, lanes:&[i16],token:&CancellationToken)->Result<()> {
        if lanes.len()!=usize::from(self.info.channels) {return Err(invariant("DSP produced wrong PCM width"));}
        // 4096 is a multiple of both possible strides; no sample crosses a block.
        let end=self.used+lanes.len()*2;
        let segment=self.scratch.get_mut(self.used..end).ok_or_else(||invariant("PCM output staging overflow"))?;
        for (dst,s) in segment.chunks_exact_mut(2).zip(lanes) { dst.copy_from_slice(&s.to_le_bytes()); }
        self.used=end;
        if self.used==self.scratch.len() {self.flush_block(token)?;}
        Ok(())
    }
    fn flush_block(&mut self,token:&CancellationToken)->Result<()> {
        if self.used==0 {return Ok(());}
        let frames=self.used/(usize::from(self.info.channels)*2);
        let pts=self.clock.now(Rounding::Floor)?.stamp;
        let duration=Some(Timestamp::new(frames as i64,self.clock.base()));
        let desc=AudioDesc{rate:self.info.sample_rate,channels:layout(self.info.channels)?,
            samples_per_channel:frames,packing:PcmLayout::Interleaved};
        let frame=Frame::Audio(AudioFrame::with_annotations(self.stream.id(),self.stream.epoch(),pts,desc,
            SharedBytes::copy_from_slice(self.budget,&self.scratch[..self.used])?,
            FrameAnnotations::new(duration,Default::default())?)?);
        validate_frame_against_stream(self.stream,&frame)?;
        accepted(self.session.push_checked(frame,token))?;
        let PullOutcome::Item(packet)=self.session.pull_checked(token)? else {return Err(invariant("native encoder did not produce a PCM packet"));};
        let packet=transfer(&mut self.queue,packet)?;
        if packet.pts()!=pts || packet.dts().is_some_and(|d|Some(d)!=pts) ||
            packet.duration()!=duration || packet.payload().len()!=self.used ||
            packet.flags().corrupt || packet.flags().discard || packet.position().is_some() ||
            !packet.metadata().is_empty() || !packet.side_data().is_empty() {
            return Err(invariant("native PCM encoder produced an invalid mux packet"));
        }
        self.writer.write_pcm(packet.payload().as_slice(),token)?;
        self.clock.advance(self.stream.epoch(),frames as u64,Rounding::Floor)?;
        self.used=0; self.packets+=1;
        Ok(())
    }
    fn finish(&mut self,token:&CancellationToken)->Result<()> {
        self.flush_block(token)?;
        if self.clock.samples()!=self.info.frames {return Err(invariant("produced PCM frame count differs from plan"));}
        self.session.finish()?;
        if !matches!(self.session.pull_checked(token)?,PullOutcome::Eof) {return Err(invariant("unexpected delayed PCM encoder output"));}
        self.queue.close()?;
        if !self.queue.is_drained(){return Err(invariant("PCM mux ingress not drained"));}
        self.writer.finish(token)
    }
}

/// Reading the source header, resolving the route, opening both native sessions
/// and allocating both queue descriptors precede the first output write. After
/// it a malformed payload or cancellation may leave externally visible bytes.
pub fn transcode<R: Read, W: Write>(input: R, output: W, spec: JobSpec, token: &CancellationToken)
    -> std::result::Result<Report, Failure>
{
    let mut output_bytes = 0;
    let result = (|| {
        token.check()?;
        let reader = WavReader::open(input, token)?;
        let plan = plan::resolve(spec, reader.info())?;
        let (source,target)=(plan.input(),plan.output());
        let budget=MemoryBudget::new(PAYLOAD_BUDGET_BYTES);
        let catalog=crate::pcm::catalog(budget.clone())?;
        let policy=BackendPolicy::Exact(Provider::NativeRust);
        let dcfg=OpenConfig::new(plan.input_stream()?,Direction::Decode,policy,1)?;
        let ecfg=OpenConfig::new(plan.output_stream()?,Direction::Encode,policy,1)?;
        let Instance::Decode(decoder)=catalog.select(&dcfg)?.open()?.instance else {return Err(invariant("native PCM decoder selection mismatch"));};
        let Instance::Encode(encoder)=catalog.select(&ecfg)?.open()?.instance else {return Err(invariant("native PCM encoder selection mismatch"));};
        let input_stream=dcfg.stream();
        let output_stream=ecfg.stream();
        let mut decode=DecodeStage{reader,session:decoder,queue:PacketQueue::new(input_stream.id(),input_stream.epoch(),1,MAX_BLOCK_BYTES)?,
            clock:sample_clock(input_stream,source.sample_rate)?,stream:input_stream,budget:&budget,cached:None,at:0,packets:0};
        let queue=PacketQueue::new(output_stream.id(),output_stream.epoch(),1,MAX_BLOCK_BYTES)?;
        let clock=sample_clock(output_stream,target.sample_rate)?;
        token.check()?;
        let counted=Counted{sink:output,count:&mut output_bytes};
        let mut encode=EncodeStage{writer:WavWriter::open(counted,target,token)?,session:encoder,queue,clock,stream:output_stream,
            budget:&budget,info:target,scratch:[0;MAX_BLOCK_BYTES],used:0,packets:0};
        dsp::resample_with_mode(plan.mode(),source.frames,source.channels,source.sample_rate,target.sample_rate,token,
            |lanes|decode.read(lanes,token),|lanes|encode.write(lanes,token))?;
        decode.finish(token)?;
        encode.finish(token)?;
        Ok((plan,decode.packets,encode.packets,budget.stats().peak_charged))
    })();
    match result {
        Ok((plan,input_packets,output_packets,peak_payload_bytes)) =>
            Ok(Report{plan,input_packets,output_packets,peak_payload_bytes,output_bytes}),
        Err(error) => Err(Failure { error, output_bytes }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::cancellation::CancellationSource;

    // Canonical test bytes, independent of WavWriter under test.
    fn wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        assert_eq!(samples.len() % usize::from(channels), 0);
        let len = (samples.len()*2) as u32;
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF"); v.extend_from_slice(&(36+len).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt "); v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes()); v.extend_from_slice(&channels.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes()); v.extend_from_slice(&(rate*u32::from(channels)*2).to_le_bytes());
        v.extend_from_slice(&(channels*2).to_le_bytes()); v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data"); v.extend_from_slice(&len.to_le_bytes());
        for sample in samples { v.extend_from_slice(&sample.to_le_bytes()); }
        v
    }

    #[test]
    fn sdk_identity_preserves_stereo_and_leaves_next_riff_unconsumed() {
        let w = wav(44100, 2, &[i16::MIN, 17, -234, i16::MAX]);
        let mut chain = w.clone(); chain.extend_from_slice(&w);
        let mut source = chain.as_slice();
        let mut dst = Vec::new();
        let result = transcode(&mut source, &mut dst, JobSpec::default(), &CancellationSource::new(None).token()).unwrap();
        assert_eq!(dst, w);
        assert_eq!(source, w.as_slice());
        assert_eq!(result.output_bytes, w.len() as u64);
        assert_eq!(result.plan.output().frames, 2);
    }

    #[test]
    fn sdk_known_resample_produces_exact_header_and_signed_pairs() {
        let input = wav(24000, 2, &[0, -6, 12, 0, 0, 12]);
        let expected = wav(36000, 2, &[0,-6, 8,-2, 8,4, 0,12, 0,12]);
        let spec = JobSpec { output_rate: Some(36000), ..Default::default() };
        let mut out = Vec::new();
        let report = transcode(input.as_slice(), &mut out, spec, &CancellationSource::new(None).token()).unwrap();
        assert_eq!(report.plan.output().frames, 5);
        assert_eq!(report.output_bytes, expected.len() as u64);
        assert_eq!(out, expected);
    }

    #[test]
    fn header_only_probe_and_preflight_never_claim_complete_payload() {
        let mut w = wav(48000, 1, &[1,2,3]); w.truncate(44);
        let t = CancellationSource::new(None).token();
        assert_eq!(probe(w.as_slice(), &t).unwrap().frames, 3);
        let spec = JobSpec { max_output_frames: 2, ..Default::default() };
        let mut out = Vec::new();
        let denied = transcode(w.as_slice(), &mut out, spec, &t).unwrap_err();
        assert_eq!(denied.error.kind, ErrorKind::ResourceLimit);
        assert_eq!(denied.output_bytes, 0); assert!(out.is_empty());
        let err = transcode(w.as_slice(), &mut out, JobSpec::default(), &t).unwrap_err();
        assert_eq!(err.output_bytes, out.len() as u64);
        assert_eq!(out.len(), 44); assert_eq!(err.error.kind, ErrorKind::InvalidData);
    }

    struct FaultSink { bytes: Vec<u8>, limit: usize, bad_flush: bool }
    impl Write for FaultSink {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            let n = b.len().min(3).min(self.limit-self.bytes.len());
            if n==0 { return Err(io::Error::other("write fault")); }
            self.bytes.extend_from_slice(&b[..n]); Ok(n)
        }
        fn flush(&mut self)->io::Result<()> {
            if self.bad_flush { Err(io::Error::other("flush fault")) } else { Ok(()) }
        }
    }

    #[test]
    fn output_receipt_includes_partial_header_partial_sample_and_failed_flush() {
        let w = wav(48000, 2, &[100, -90, 300, -240]);
        let t = CancellationSource::new(None).token();
        for (limit,flush) in [(7,false), (47,false), (w.len(),true)] {
            let mut out = FaultSink { bytes:Vec::new(), limit, bad_flush:flush };
            let fail = transcode(w.as_slice(), &mut out, JobSpec::default(), &t).unwrap_err();
            assert_eq!(fail.error.kind, ErrorKind::Io);
            assert_eq!(fail.output_bytes, limit as u64);
            assert_eq!(out.bytes.as_slice(), &w[..limit]);
        }
    }

    #[test]
    fn cancellation_before_work_and_after_short_write_has_exact_receipt() {
        let w = wav(48000,1,&[3,4,5]);
        let already=CancellationSource::new(None); already.cancel();
        let mut out=Vec::new();
        let failure=transcode(w.as_slice(), &mut out, JobSpec::default(), &already.token()).unwrap_err();
        assert_eq!(failure.error.kind,ErrorKind::Cancelled);assert_eq!(failure.output_bytes,0);assert!(out.is_empty());
        struct Stop<'a> { source:&'a CancellationSource, seen:usize }
        impl Write for Stop<'_> {
            fn write(&mut self,b:&[u8])->io::Result<usize>{
                let n=b.len().min(1); self.seen+=n; self.source.cancel(); Ok(n)
            }
            fn flush(&mut self)->io::Result<()>{ Ok(()) }
        }
        let source=CancellationSource::new(None);
        let mut stop=Stop { source:&source,seen:0 };
        let failure=transcode(w.as_slice(), &mut stop, JobSpec::default(), &source.token()).unwrap_err();
        assert_eq!(failure.error.kind,ErrorKind::Cancelled);assert_eq!(failure.output_bytes,1);
        assert_eq!(stop.seen,1);
    }

    #[test]
    fn native_stereo_crosses_decode_and_encode_blocks_with_exact_partial_tail() {
        let n=MAX_BLOCK_BYTES/4*2+31;
        let mut input=Vec::new();
        for i in 0..n {
            let left=2*((i%901) as i16)-900;
            input.extend_from_slice(&[left,-left]);
        }
        let mut expected=Vec::new();
        for i in 0..n {
            let j=(i+1).min(n-1);
            expected.extend_from_slice(&input[2*i..2*i+2]);
            expected.extend_from_slice(&[(input[2*i]+input[2*j])/2,(input[2*i+1]+input[2*j+1])/2]);
        }
        let src=wav(16000,2,&input);
        let mut out=Vec::new(); let token=CancellationSource::new(None).token();
        let report=transcode(src.as_slice(),&mut out,JobSpec{output_rate:Some(32000),..Default::default()},&token).unwrap();
        assert_eq!(out,wav(32000,2,&expected));
        assert_eq!(report.input_packets,3);
        assert_eq!(report.output_packets,5);
        assert_eq!(report.output_bytes,44+8*n as u64);
        assert!((MAX_BLOCK_BYTES..=PAYLOAD_BUDGET_BYTES).contains(&report.peak_payload_bytes));
    }

    #[test]
    fn native_empty_source_drains_without_any_packet_or_payload_charge() {
        let src=wav(48000,1,&[]); let mut out=Vec::new();
        let report=transcode(src.as_slice(),&mut out,JobSpec::default(),&CancellationSource::new(None).token()).unwrap();
        assert_eq!(out,src);
        assert_eq!((report.input_packets,report.output_packets,report.peak_payload_bytes),(0,0,0));
    }

    #[test]
    fn cancellation_after_first_native_mux_block_never_publishes_tail() {
        struct Stop<'a> { source:&'a CancellationSource, bytes:Vec<u8> }
        impl Write for Stop<'_> {
            fn write(&mut self,buf:&[u8])->io::Result<usize>{
                self.bytes.extend_from_slice(buf);
                if self.bytes.len()>=44+MAX_BLOCK_BYTES {self.source.cancel();}
                Ok(buf.len())
            }
            fn flush(&mut self)->io::Result<()>{panic!("cancelled job must not successfully finalize this sink")}
        }
        let src=wav(16000,2,&vec![-3i16;MAX_BLOCK_BYTES*2+4]);
        let cancel=CancellationSource::new(None);
        let mut dst=Stop{source:&cancel,bytes:Vec::new()};
        let failure=transcode(src.as_slice(),&mut dst,JobSpec::default(),&cancel.token()).unwrap_err();
        assert_eq!(failure.error.kind,ErrorKind::Cancelled);
        assert_eq!(failure.output_bytes,44+MAX_BLOCK_BYTES as u64);
        assert_eq!(dst.bytes.as_slice(),&src[..44+MAX_BLOCK_BYTES]);
    }

    #[test]
    fn selected_bandlimited_mode_reaches_native_output_and_attenuates_alias() {
        let t=CancellationSource::new(None).token();
        let src=wav(48000,1,&(0..6144).map(|i|if i%2==0 {12000} else {-12000}).collect::<Vec<i16>>());
        for (mode,attenuated) in [(dsp::ResampleMode::Linear,false),(dsp::ResampleMode::Bandlimited,true)] {
            let mut out=Vec::new();
            let r=transcode(src.as_slice(),&mut out,JobSpec{output_rate:Some(24000),resample_mode:mode,..Default::default()},&t).unwrap();
            assert_eq!(r.input_packets,3); assert_eq!(r.output_packets,2);
            let steady=&out[44+2*64..out.len()-2*64];
            for lane in steady.chunks_exact(2) {
                let v=i16::from_le_bytes([lane[0],lane[1]]);
                if attenuated {assert!(v.unsigned_abs()<1000);} else {assert_eq!(v,12000);}
            }
        }
    }
}
