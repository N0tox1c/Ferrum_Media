//! Pairwise, sample-exact continuity checks before reblocking. Read-only:
//! this does not concatenate buffers, create/synthesize timestamps or fill gaps.
use std::cmp::Ordering;
use crate::{ErrorKind, MediaError, Result, Timestamp};
use crate::frame::Frame;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpanBasis {
    /// Require a declared duration on the first frame; absent means unknown.
    DeclaredDuration,
    /// Explicitly use the first frame's number of sample frames / sample rate.
    SampleCount,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioBoundary { Contiguous, Gap, Overlap, Unknown }

// Euclidean decomposition in seconds: 0 <= rem < den <= u32::MAX.
// Whole PTS fits in 95 signed magnitude bits; three denominators fit in 96.
// Comparing fractional parts separately avoids a potentially 192-bit numerator.
#[derive(Clone, Copy)]
struct Parts { sec: i128, rem: i128, den: i128 }
fn split(num: i128, den: u32) -> Parts {
    let den = i128::from(den);
    Parts { sec: num.div_euclid(den), rem: num.rem_euclid(den), den }
}
fn stamp(t: Timestamp) -> Parts {
    split(i128::from(t.ticks()) * i128::from(t.base().num()), t.base().den())
}
fn physical(count: usize, rate: u32) -> Result<Parts> {
    let n = i128::try_from(count).map_err(|_| MediaError::new(ErrorKind::Overflow,"sample count overflow"))?;
    if rate == 0 { return Err(MediaError::new(ErrorKind::InvalidData,"zero sample rate")); }
    Ok(split(n, rate))
}
fn same(a: Parts, b: Parts) -> bool { a.sec == b.sec && a.rem*b.den == b.rem*a.den }
fn compare(end_start: Parts, duration: Parts, next: Parts) -> Result<AudioBoundary> {
    let common = end_start.den * duration.den;
    let frac = end_start.rem * duration.den + duration.rem * end_start.den;
    let sec = end_start.sec.checked_add(duration.sec).and_then(|v| v.checked_add(frac / common))
        .ok_or(MediaError::new(ErrorKind::Overflow,"audio boundary seconds overflow"))?;
    let cmp = next.sec.cmp(&sec).then_with(||
        (next.rem * common).cmp(&((frac % common) * next.den)));
    Ok(match cmp { Ordering::Equal => AudioBoundary::Contiguous, Ordering::Greater => AudioBoundary::Gap,
                   Ordering::Less => AudioBoundary::Overlap })
}

/// Compare two adjacent candidate frames, in supplied order. Require the same
/// stream/epoch, rate, channel order, lane type and memory packing; callers
/// explicitly repack or reset first. Any declared duration on either frame
/// must agree with its own physical sample span. Missing PTS is never zero.
/// Equality is exact even across distinct time bases and negative starts.
/// Gap/overlap indicates ordering only (not the number of missing samples).
pub fn classify_audio_boundary(first: &Frame, second: &Frame, basis: SpanBasis) -> Result<AudioBoundary> {
    let (Frame::Audio(a), Frame::Audio(b)) = (first, second) else {
        return Err(MediaError::new(ErrorKind::Unsupported, "expected two audio frames"));
    };
    if first.stream() != second.stream() || first.epoch() != second.epoch() {
        return Err(MediaError::new(ErrorKind::InvalidState, "stream or epoch changed"));
    }
    let (ad, bd) = (a.desc(), b.desc());
    if ad.rate != bd.rate || ad.channels != bd.channels || ad.packing != bd.packing || a.format() != b.format() {
        return Err(MediaError::new(ErrorKind::Unsupported, "audio storage or sample format changed"));
    }
    let span = physical(ad.samples_per_channel, ad.rate)?;
    let next_span = physical(bd.samples_per_channel, bd.rate)?;
    if first.duration().is_some_and(|t| !same(stamp(t), span))
        || second.duration().is_some_and(|t| !same(stamp(t), next_span)) {
        return Err(MediaError::new(ErrorKind::InvalidData, "duration conflicts with physical sample count"));
    }
    let duration = match (basis, first.duration()) {
        (SpanBasis::DeclaredDuration, None) => return Ok(AudioBoundary::Unknown),
        (SpanBasis::DeclaredDuration, Some(t)) => stamp(t),
        (SpanBasis::SampleCount, _) => span,
    };
    match (first.pts(), second.pts()) {
        (Some(t), Some(n)) => compare(stamp(t), duration, stamp(n)),
        _ => Ok(AudioBoundary::Unknown),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Epoch, MemoryBudget, SharedBytes, StreamId, TimeBase};
    use crate::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout, SampleId};
    fn t(x: i64, n: u32, d: u32) -> Timestamp { Timestamp::new(x,TimeBase::new(n,d).unwrap()) }
    fn f(rate: u32, count: usize, pts: Option<Timestamp>, duration: Option<Timestamp>) -> Frame {
        let d = AudioDesc {rate, channels: ChannelLayout::Mono, packing: PcmLayout::Interleaved, samples_per_channel: count};
        let raw = SharedBytes::copy_from_slice(&MemoryBudget::new(count), &vec![0;count]).unwrap();
        Frame::Audio(AudioFrame::with_typed_annotations(StreamId(3), Epoch(1), pts, d, SampleId::U8, raw,
            FrameAnnotations::new(duration, Default::default()).unwrap()).unwrap())
    }
    #[test]
    fn exact_boundary_negative_origin_and_subsample_offsets() {
        let a = f(3, 2, Some(t(-1,1,2)), Some(t(2,1,3)));
        for (next, expected) in [(t(2,1,12),AudioBoundary::Contiguous),
                                  (t(3,1,12),AudioBoundary::Gap),(t(1,1,12),AudioBoundary::Overlap)] {
            let b=f(3,1,Some(next),None);
            for basis in [SpanBasis::DeclaredDuration, SpanBasis::SampleCount] {
                assert_eq!(classify_audio_boundary(&a,&b,basis), Ok(expected));
            }
        }
    }
    #[test]
    fn unknown_pts_and_duration_are_not_invented() {
        let a=f(48000,1,Some(t(-1,1,48000)),None); let b=f(48000,1,Some(t(0,1,3)),None);
        assert_eq!(classify_audio_boundary(&a,&b,SpanBasis::DeclaredDuration),Ok(AudioBoundary::Unknown));
        assert_eq!(classify_audio_boundary(&a,&b,SpanBasis::SampleCount),Ok(AudioBoundary::Contiguous));
        let unknown=f(48000,1,None,None);
        assert_eq!(classify_audio_boundary(&unknown,&b,SpanBasis::SampleCount),Ok(AudioBoundary::Unknown));
        assert_eq!(classify_audio_boundary(&a,&unknown,SpanBasis::SampleCount),Ok(AudioBoundary::Unknown));
    }
    #[test]
    fn metadata_conflict_and_rate_change_precede_unknown_pts() {
        let a=f(44100,1,None,None); let bad=f(44100,2,None,Some(t(1,1,44100)));
        assert_eq!(classify_audio_boundary(&a,&bad,SpanBasis::SampleCount).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(classify_audio_boundary(&bad,&a,SpanBasis::DeclaredDuration).unwrap_err().kind,ErrorKind::InvalidData);
        let b=f(48000,1,None,None);
        assert_eq!(classify_audio_boundary(&a,&b,SpanBasis::SampleCount).unwrap_err().kind,ErrorKind::Unsupported);
    }
    #[test]
    fn extreme_pts_need_no_i64_endpoint_or_rounded_conversion() {
        for tick in [i64::MIN, i64::MAX] {
            let start=t(tick,u32::MAX,1);
            let a=f(u32::MAX,1,Some(start),None);
            assert_eq!(classify_audio_boundary(&a,&a,SpanBasis::SampleCount),Ok(AudioBoundary::Overlap));
        }
    }
    #[test]
    fn stream_epoch_and_storage_mismatch_precede_unknown_pts() {
        use crate::frame::Speaker::{FrontLeft, FrontRight};
        let build = |stream, epoch, channels, packing, format| {
            let d=AudioDesc {rate: 44100, channels, packing, samples_per_channel: 1};
            let n=d.shape_for(format).unwrap().tight_bytes;
            let data=SharedBytes::copy_from_slice(&MemoryBudget::new(n), &vec![0;n]).unwrap();
            Frame::Audio(AudioFrame::new_typed(StreamId(stream),Epoch(epoch),None,d,format,data).unwrap())
        };
        let baseline = ChannelLayout::Stereo;
        let rev=ChannelLayout::ordered(&[FrontRight,FrontLeft]).unwrap();
        let p=PcmLayout::Interleaved;
        let a=build(1,1,baseline,p,SampleId::U8);
        for b in [build(2,1,baseline,p,SampleId::U8),build(1,2,baseline,p,SampleId::U8)] {
            assert_eq!(classify_audio_boundary(&a,&b,SpanBasis::SampleCount).unwrap_err().kind,ErrorKind::InvalidState);
        }
        for b in [build(1,1,rev,p,SampleId::U8),build(1,1,baseline,PcmLayout::Planar,SampleId::U8),
                  build(1,1,baseline,p,SampleId::S16Le)] {
            assert_eq!(classify_audio_boundary(&a,&b,SpanBasis::SampleCount).unwrap_err().kind,ErrorKind::Unsupported);
        }
    }

}
