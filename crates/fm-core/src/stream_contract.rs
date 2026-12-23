//! Strict check of an already decoded frame against facts that the caller
//! explicitly wants to enforce for this stream/epoch. Not a provider probe or
//! an automatic conversion. Unknown facts impose no defaults.
use crate::{ErrorKind, Frame, MediaError, Result, StreamDesc};
use crate::error::ErrorContext;
use crate::frame::PcmLayout;
use crate::layout::SamplePacking;
use crate::params::MediaParams;
use crate::registry::MediaKind;

/// Compares decoded, declared media properties only, not backing storage domain,
/// GPU resource format, CPU planes/mapping, coding profile, bitrate, clock units,
/// nominal FPS, timestamps or visible crop. A channel count does not declare
/// speaker order. A caller that changes decoded storage must validate against
/// the relevant output descriptor, not an earlier input descriptor.
pub fn validate_frame_against_stream(stream: &StreamDesc, frame: &Frame) -> Result<()> {
    let fail = |kind, msg: &'static str| MediaError::new(kind, msg).with_context(ErrorContext {
        stage: Some("stream.validate_frame"), stream: Some(frame.stream()),
        epoch: Some(frame.epoch()), ..Default::default()
    });
    if stream.id() != frame.stream() || stream.epoch() != frame.epoch() {
        return Err(fail(ErrorKind::InvalidState, "frame belongs to another stream or epoch"));
    }
    let kind = match frame { Frame::Audio(_) => MediaKind::Audio, Frame::Video(_) | Frame::HardwareVideo(_) => MediaKind::Video,
                             Frame::Subtitle(_) => MediaKind::Subtitle };
    if stream.kind() != kind { return Err(fail(ErrorKind::InvalidData, "frame media kind mismatch")); }
    let Some(params) = stream.params() else { return Ok(()); };
    let bad = |msg| fail(ErrorKind::InvalidData, msg);
    let video = |p: &crate::params::VideoParams, d: &crate::frame::VideoDesc| -> Result<()> {
        if p.coded.is_some_and(|s| u32::try_from(d.width) != Ok(s.width) || u32::try_from(d.height) != Ok(s.height)) {
            return Err(bad("coded frame size mismatch"));
        }
        if p.pixel_id.is_some_and(|s| s != d.format) { return Err(bad("video pixel format mismatch")); }
        Ok(())
    };
    match (&params.media, frame) {
        (MediaParams::Audio(p), Frame::Audio(f)) => {
            let d = f.desc();
            if p.sample_rate_hz.is_some_and(|r| r != d.rate) { return Err(bad("audio rate mismatch")); }
            if p.channels.is_some_and(|n| usize::from(n) != d.channels.channels()) {
                return Err(bad("audio channel count mismatch"));
            }
            if p.sample_id.is_some_and(|s| s != f.format()) { return Err(bad("audio sample format mismatch")); }
            let packing = match d.packing { PcmLayout::Interleaved => SamplePacking::Interleaved,
                                            PcmLayout::Planar => SamplePacking::Planar };
            if p.packing.is_some_and(|s| s != packing) { return Err(bad("audio packing mismatch")); }
        }
        (MediaParams::Video(p), Frame::Video(f)) => video(p, f.desc())?,
        (MediaParams::Video(p), Frame::HardwareVideo(f)) => video(p, f.desc())?,
        (MediaParams::Subtitle, Frame::Subtitle(_)) => (),
        _ => return Err(bad("codec parameter media kind mismatch")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Epoch, MemoryBudget, SharedBytes, StreamId, TimeBase, Timestamp};
    use crate::frame::{AudioDesc, AudioFrame, ChannelLayout, ColorInfo, ColorRange, Matrix, PlaneLayout,
                       Primaries, Rect, Speaker, Transfer, VideoDesc, VideoFrame};
    use crate::layout::{PixelId, SampleId};
    use crate::params::{AudioParams, CodecParams, CodedSize, FrameRate, VideoParams};
    use crate::stream::StreamOptions;
    use crate::subtitle::{CueBody, SubtitleCue};

    fn desc(kind: MediaKind, p: Option<MediaParams>, id: u32, epoch: u64) -> StreamDesc {
        StreamDesc::new(StreamId(id), Epoch(epoch), kind, "fixture", StreamOptions {
            params: p.map(|media| CodecParams { media, coding: Default::default() }),
            time_base: Some(TimeBase::new(1, 1000).unwrap()), ..Default::default()
        }).unwrap()
    }
    fn bytes(b: &[u8]) -> SharedBytes { SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()), b).unwrap() }
    fn audio() -> Frame {
        let d = AudioDesc { rate: 48000, channels: ChannelLayout::ordered(&[Speaker::Discrete(7), Speaker::Discrete(5)]).unwrap(),
                            packing: PcmLayout::Planar, samples_per_channel: 1 };
        Frame::Audio(AudioFrame::new_typed(StreamId(4), Epoch(1), Some(Timestamp::new(-1,TimeBase::new(1,48000).unwrap())),
            d, SampleId::S16Be, bytes(&[1,2,3,4])).unwrap())
    }

    #[test]
    fn known_audio_fields_checked_independently_and_count_does_not_imply_stereo() {
        let f = audio();
        let p = AudioParams { sample_rate_hz: Some(48000), channels: Some(2), sample_id: Some(SampleId::S16Be), packing: Some(SamplePacking::Planar) };
        let check = |params| validate_frame_against_stream(&desc(MediaKind::Audio, Some(MediaParams::Audio(params)), 4, 1), &f);
        assert!(check(p).is_ok());
        for v in [AudioParams {sample_rate_hz: Some(44100), ..p}, AudioParams {channels: Some(1), ..p},
                  AudioParams {sample_id: Some(SampleId::S16Le), ..p}, AudioParams {packing: Some(SamplePacking::Interleaved), ..p}] {
            let err = check(v).unwrap_err();
            assert_eq!(err.kind, ErrorKind::InvalidData);
            assert_eq!(err.context().stage, Some("stream.validate_frame"));
        }
        assert!(check(AudioParams::default()).is_ok());
        assert!(validate_frame_against_stream(&desc(MediaKind::Audio,None,4,1), &f).is_ok());
    }
    #[test]
    fn kind_and_origin_checked_without_parameters() {
        let f = audio();
        for (id,epoch) in [(7,1),(4,2)] {
            let err = validate_frame_against_stream(&desc(MediaKind::Audio,None,id,epoch), &f).unwrap_err();
            assert_eq!(err.kind, ErrorKind::InvalidState);
            assert_eq!((err.context().stream, err.context().epoch), (Some(StreamId(4)),Some(Epoch(1))));
        }
        for kind in [MediaKind::Video,MediaKind::Subtitle,MediaKind::Data] {
            assert_eq!(validate_frame_against_stream(&desc(kind,None,4,1), &f).unwrap_err().kind, ErrorKind::InvalidData);
        }
        let cue = Frame::Subtitle(SubtitleCue::new(StreamId(4),Epoch(1),None,CueBody::Clear,Default::default()));
        assert!(validate_frame_against_stream(&desc(MediaKind::Subtitle,Some(MediaParams::Subtitle),4,1), &cue).is_ok());
    }
    #[test]
    fn video_checks_coded_not_visible_size_and_ignores_nominal_fps() {
        let d = VideoDesc { width:3, height:2, visible:Rect{x:1,y:0,width:2,height:2}, format:PixelId::Gray8,
            color:ColorInfo{matrix:Matrix::Unspecified,range:ColorRange::Unspecified,primaries:Primaries::Unspecified,transfer:Transfer::Unspecified} };
        let f = Frame::Video(VideoFrame::new(StreamId(4),Epoch(1),None,d,
            vec![PlaneLayout{offset:0,stride:3,row_bytes:3,rows:2}],bytes(&[0;6])).unwrap());
        let p = VideoParams { coded:Some(CodedSize{width:3,height:2}), pixel_id:Some(PixelId::Gray8), nominal_fps:Some(FrameRate::new(24000,1001).unwrap()) };
        let check = |params| validate_frame_against_stream(&desc(MediaKind::Video,Some(MediaParams::Video(params)),4,1), &f);
        assert!(check(p).is_ok());
        assert!(check(VideoParams::default()).is_ok());
        assert!(check(VideoParams{coded:Some(CodedSize{width:2,height:2}),..p}).is_err());
        assert!(check(VideoParams{pixel_id:Some(PixelId::Rgb24),..p}).is_err());
    }
    #[test]
    fn hardware_video_checks_logical_descriptor_without_a_host_mapping() {
        use crate::hardware::{FenceObservation, HardwareOwner, HardwareVideoFrame, RetirementQueue};
        struct Owner;
        impl HardwareOwner for Owner {
            type Token = ();
            fn owns(&self, _: &()) -> bool { true }
            fn observe(&self) -> Result<FenceObservation> { Ok(FenceObservation::Quiesced) }
        }
        let mut queue = RetirementQueue::new(std::sync::Arc::new(Owner), 1).unwrap();
        let lease = queue.track_before_submit(1, ()).unwrap();
        let d = VideoDesc { width:3, height:2, visible:Rect{x:1,y:0,width:2,height:2}, format:PixelId::Gray8,
            color:ColorInfo{matrix:Matrix::Unspecified,range:ColorRange::Unspecified,primaries:Primaries::Unspecified,transfer:Transfer::Unspecified} };
        let f = Frame::HardwareVideo(HardwareVideoFrame::new(StreamId(4),Epoch(1),None,d,&lease,Default::default()).unwrap());
        drop(lease);
        let p = VideoParams { coded:Some(CodedSize{width:3,height:2}), pixel_id:Some(PixelId::Gray8), nominal_fps:None };
        let check = |params| validate_frame_against_stream(&desc(MediaKind::Video,Some(MediaParams::Video(params)),4,1), &f);
        assert!(check(p).is_ok());
        assert!(check(VideoParams{coded:Some(CodedSize{width:2,height:2}),..p}).is_err());
        assert!(check(VideoParams{pixel_id:Some(PixelId::Rgb24),..p}).is_err());
        assert_eq!(queue.poll().unwrap().pending, 1);
        drop(f);
        assert_eq!(queue.poll().unwrap().retired, 1);
    }

}
