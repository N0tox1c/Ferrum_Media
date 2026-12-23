//! Pure plan resolution for the isolated PCM16LE WAV path. No I/O is performed,
//! so CLI and SDK callers can reject a job before creating or truncating a sink.

use crate::dsp::{output_frames, validate_mode, ResampleMode};
use crate::wav::WavInfo;
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::params::{AudioParams, CodecParams, MediaParams};
use fm_core::registry::MediaKind;
use fm_core::stream::StreamOptions;
use fm_core::{Epoch, ErrorKind, MediaError, Result, StreamDesc, StreamId, TimeBase};

const DEFAULT_FRAME_LIMIT: u64 = 48_000 * 60 * 60;
/// Maximum PCM payload in one runtime block, not a byte limit on the file.
pub const MAX_BLOCK_BYTES: usize = crate::wav::MAX_PCM_BLOCK_BYTES;
/// Applies to budgeted core payloads, not stack/allocator/process memory.
pub const PAYLOAD_BUDGET_BYTES: usize = 4 * MAX_BLOCK_BYTES;

/// Frame limits count samples *per channel*, not interleaved scalar samples.
/// A zero limit permits an empty stream only. The default allows one hour at
/// 48 kHz on each side. RIFF size limits still apply with any user override.
#[derive(Clone, Copy, Debug)]
pub struct JobSpec {
    /// None preserves the input rate. Some(0) is never "auto".
    pub output_rate: Option<u32>,
    /// DSP algorithm is explicit; unsupported conversions are not replaced.
    pub resample_mode: ResampleMode,
    pub max_input_frames: u64,
    pub max_output_frames: u64,
    /// Explicit opt-in to omit chunks the WAV reader did not interpret.
    pub allow_metadata_loss: bool,
}

impl Default for JobSpec {
    fn default() -> Self {
        Self {
            output_rate: None,
            resample_mode: ResampleMode::Linear,
            max_input_frames: DEFAULT_FRAME_LIMIT,
            max_output_frames: DEFAULT_FRAME_LIMIT,
            allow_metadata_loss: false,
        }
    }
}

/// A checked single-stream plan; both endpoints are interleaved PCM16LE.
/// Channel count and order pass through unchanged (no remixing or inference).
/// Compare the rates to see whether resampling is needed and the frame counts
/// to inspect its exact extent. Input skipped chunks will not appear in output.
#[derive(Clone, Copy, Debug)]
pub struct ResolvedPlan {
    input: WavInfo,
    output: WavInfo,
    mode: ResampleMode,
}

/// This immutable route describes only the native mono/stereo PCM16LE WAV
/// pipeline. It is not a general graph compiler or provider registry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanStage {
    ByteSource,
    WavDemux,
    Pcm16LeDecode,
    SampleRateDsp(ResampleMode),
    Pcm16LeEncode,
    WavMux,
    ByteSink,
}

impl ResolvedPlan {
    pub fn input(&self) -> WavInfo {
        self.input
    }
    pub fn output(&self) -> WavInfo {
        self.output
    }
    pub fn mode(&self) -> ResampleMode {
        self.mode
    }
    pub fn stages(&self) -> [PlanStage; 7] {
        use PlanStage::*;
        [ByteSource, WavDemux, Pcm16LeDecode, SampleRateDsp(self.mode),
         Pcm16LeEncode, WavMux, ByteSink]
    }
    pub fn input_stream(&self) -> Result<StreamDesc> {
        pcm_stream(self.input, StreamId(0))
    }
    pub fn output_stream(&self) -> Result<StreamDesc> {
        pcm_stream(self.output, StreamId(1))
    }
}

fn pcm_stream(info: WavInfo, id: StreamId) -> Result<StreamDesc> {
    let media = MediaParams::Audio(AudioParams {
        sample_rate_hz: Some(info.sample_rate),
        channels: Some(info.channels),
        sample_id: Some(SampleId::S16Le),
        packing: Some(SamplePacking::Interleaved),
    });
    StreamDesc::new(id, Epoch(0), MediaKind::Audio, "pcm_s16le", StreamOptions {
        time_base: Some(TimeBase::new(1, info.sample_rate)?),
        params: Some(CodecParams { media, coding: Default::default() }),
        ..Default::default()
    })
}

/// 'RIFF' chunk size excludes its fourcc and size field. PCM16 has an even
/// payload, so no extra data padding byte. For input this is a *lower bound*:
/// each skipped chunk contributed at least its 8-byte header. The demuxer is
/// responsible for checking the actual chunk extents in the source.
fn check_riff_extent(frames: u64, channels: u16, skipped: u32) -> Result<()> {
    let bytes_per_frame = u64::from(channels) * 2;
    let min_header = 36_u64 + u64::from(skipped) * 8;
    let data_budget = u64::from(u32::MAX).checked_sub(min_header);
    if !data_budget.is_some_and(|budget| frames <= budget / bytes_per_frame) {
        return Err(MediaError::new(
            ErrorKind::ResourceLimit,
            "PCM payload and mandatory chunk headers exceed classic RIFF size",
        ));
    }
    Ok(())
}

pub fn resolve(spec: JobSpec, input: WavInfo) -> Result<ResolvedPlan> {
    if !matches!(input.channels, 1 | 2) {
        return Err(MediaError::new(ErrorKind::Unsupported, "only mono/stereo PCM16LE supported"));
    }
    let rate = spec.output_rate.unwrap_or(input.sample_rate);
    // The executing DSP owns the one authoritative rate/mode capability check.
    validate_mode(spec.resample_mode, input.sample_rate, rate)?;
    if input.frames > spec.max_input_frames {
        return Err(MediaError::new(ErrorKind::ResourceLimit, "input frame limit exceeded"));
    }
    check_riff_extent(input.frames, input.channels, input.skipped_chunks)?;
    if input.skipped_chunks != 0 && !spec.allow_metadata_loss {
        return Err(MediaError::new(ErrorKind::Unsupported, "plan would discard ancillary chunks"));
    }
    let frames = output_frames(input.frames, input.sample_rate, rate)?;
    if frames > spec.max_output_frames {
        return Err(MediaError::new(ErrorKind::ResourceLimit, "output frame limit exceeded"));
    }
    check_riff_extent(frames, input.channels, 0)?;
    Ok(ResolvedPlan {
        input,
        mode: spec.resample_mode,
        output: WavInfo {
            channels: input.channels,
            sample_rate: rate,
            frames,
            skipped_chunks: 0,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::MAX_SAMPLE_RATE;

    fn wav(frames: u64) -> WavInfo {
        WavInfo { sample_rate: 48_000, channels: 2, frames, skipped_chunks: 0 }
    }

    #[test]
    fn endpoints_have_distinct_ids_and_exact_sample_clocks() {
        let p = resolve(JobSpec { output_rate: Some(44_100), ..Default::default() }, wav(48_000)).unwrap();
        for (desc, id, rate) in [(p.input_stream().unwrap(), 0, 48_000), (p.output_stream().unwrap(), 1, 44_100)] {
            assert_eq!(desc.id(), StreamId(id));
            assert_eq!(desc.epoch(), Epoch(0));
            assert_eq!(desc.kind(), MediaKind::Audio);
            assert_eq!(desc.codec_name(), "pcm_s16le");
            assert_eq!(desc.time_base(), Some(TimeBase::new(1, rate).unwrap()));
            let audio = AudioParams { sample_rate_hz: Some(rate), channels: Some(2),
                sample_id: Some(SampleId::S16Le), packing: Some(SamplePacking::Interleaved) };
            assert_eq!(desc.params().unwrap().media, MediaParams::Audio(audio));
        }
        assert_eq!(p.output().frames, 44_100);
    }

    #[test]
    fn fixed_route_reports_applied_algorithm_and_budget() {
        let p = resolve(JobSpec::default(), wav(1)).unwrap();
        use PlanStage::*;
        assert_eq!(p.mode(), ResampleMode::Linear);
        assert_eq!(p.stages(), [ByteSource, WavDemux, Pcm16LeDecode,
            SampleRateDsp(p.mode()), Pcm16LeEncode, WavMux, ByteSink]);
        assert_eq!(MAX_BLOCK_BYTES, 4096);
        assert_eq!(PAYLOAD_BUDGET_BYTES, 16_384);
    }

    #[test]
    fn unsupported_bandlimited_ratio_is_rejected_not_silently_substituted() {
        let job = JobSpec { output_rate: Some(3_000), resample_mode: ResampleMode::Bandlimited,
            ..Default::default() };
        let valid = resolve(job, wav(49)).unwrap();
        assert_eq!(valid.mode(), ResampleMode::Bandlimited);
        assert_eq!(valid.stages()[3], PlanStage::SampleRateDsp(ResampleMode::Bandlimited));
        let over = JobSpec { output_rate: Some(2_999), ..job };
        assert_eq!(resolve(over, wav(49)).unwrap_err().kind, ErrorKind::Unsupported);
        assert!(resolve(JobSpec { resample_mode: ResampleMode::Linear, ..over }, wav(49)).is_ok());
    }

    #[test]
    fn identity_and_exact_conversion_preserve_channels() {
        let input = wav(24);
        let same = resolve(JobSpec::default(), input).unwrap();
        assert_eq!(same.input().frames, 24);
        assert_eq!(same.output().frames, 24);
        assert_eq!(same.output().sample_rate, 48_000);
        let half = resolve(JobSpec { output_rate: Some(24_000), ..JobSpec::default() }, input).unwrap();
        assert_eq!(half.output().frames, 12);
        assert_eq!(half.output().channels, 2);
    }

    #[test]
    fn invalid_rate_or_unsupported_channels_never_become_defaults() {
        let spec = JobSpec::default();
        for channels in [0, 3, u16::MAX] {
            assert!(resolve(spec, WavInfo { channels, ..wav(0) }).is_err());
        }
        for rate in [0, MAX_SAMPLE_RATE + 1, u32::MAX] {
            assert!(resolve(spec, WavInfo { sample_rate: rate, ..wav(0) }).is_err());
            assert!(resolve(JobSpec { output_rate: Some(rate), ..spec }, wav(0)).is_err());
        }
        assert!(resolve(spec, WavInfo { channels: 1, sample_rate: MAX_SAMPLE_RATE, ..wav(0) }).is_ok());
    }

    #[test]
    fn metadata_loss_is_not_silent() {
        let spec = JobSpec::default();
        let info = WavInfo { skipped_chunks: 1, ..wav(3) };
        assert_eq!(resolve(spec, info).unwrap_err().kind, ErrorKind::Unsupported);
        let plan = resolve(JobSpec { allow_metadata_loss: true, ..spec }, info).unwrap();
        assert_eq!(plan.input().skipped_chunks, 1);
        assert_eq!(plan.output().skipped_chunks, 0);
    }

    #[test]
    fn each_ceiling_checks_its_own_side_even_for_equal_rates() {
        let spec = JobSpec { max_input_frames: 3, max_output_frames: 3, ..JobSpec::default() };
        assert!(resolve(spec, wav(3)).is_ok());
        assert_eq!(resolve(JobSpec { max_input_frames: 2, ..spec }, wav(3)).unwrap_err().kind, ErrorKind::ResourceLimit);
        assert_eq!(resolve(JobSpec { max_output_frames: 2, ..spec }, wav(3)).unwrap_err().kind, ErrorKind::ResourceLimit);
        assert_eq!(resolve(JobSpec { output_rate: Some(96_000), ..spec }, wav(3)).unwrap_err().kind, ErrorKind::ResourceLimit);
        assert!(resolve(JobSpec { max_input_frames: 0, max_output_frames: 0, ..spec }, wav(0)).is_ok());
    }

    #[test]
    fn declared_frame_budgets_cannot_override_riff_extents() {
        let spec = JobSpec { max_input_frames: u64::MAX, max_output_frames: u64::MAX, allow_metadata_loss: true, ..JobSpec::default() };
        let largest_stereo = (u64::from(u32::MAX) - 36) / 4;
        assert!(resolve(spec, wav(largest_stereo)).is_ok());
        assert_eq!(resolve(spec, wav(largest_stereo + 1)).unwrap_err().kind, ErrorKind::ResourceLimit);
        assert_eq!(resolve(spec, wav(u64::MAX)).unwrap_err().kind, ErrorKind::ResourceLimit);
        assert_eq!(resolve(spec, WavInfo { skipped_chunks: 1, ..wav(largest_stereo) }).unwrap_err().kind, ErrorKind::ResourceLimit);
        assert_eq!(resolve(JobSpec { output_rate: Some(96_000), ..spec }, wav(largest_stereo)).unwrap_err().kind, ErrorKind::ResourceLimit);
    }
}
