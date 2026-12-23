//! Strict concatenation of two adjacent, decoded audio blocks. Not a mixer,
//! resampler or gap filler. The caller supplies the only output payload slot.
use crate::audio_continuity::{classify_audio_boundary, AudioBoundary, SpanBasis};
use crate::frame::{AudioDesc, AudioFrame, Frame, FrameAnnotations};
use crate::{BufferPool, ErrorKind, MediaError, Result, TimeBase, Timestamp};

/// Copy the bytes of each matching plane consecutively, preserving every
/// lane bit. The two inputs remain immutable and alive across checkout.
/// Unknown duration stays unknown; mixed presence is rejected rather than
/// inventing or discarding timing. Known duration is exact in sample ticks.
/// No implicit policy for frame-scoped tags or binary side data.
pub fn join_audio_frames(first: &Frame, second: &Frame, pool: &BufferPool) -> Result<Frame> {
    let (Frame::Audio(a), Frame::Audio(b)) = (first, second) else {
        return Err(MediaError::new(ErrorKind::Unsupported, "expected two audio frames"));
    };
    match classify_audio_boundary(first, second, SpanBasis::SampleCount)? {
        AudioBoundary::Contiguous => {}
        AudioBoundary::Unknown => return Err(MediaError::new(ErrorKind::Unsupported, "join requires both timestamps")),
        AudioBoundary::Gap => return Err(MediaError::new(ErrorKind::InvalidData, "gap between audio frames")),
        AudioBoundary::Overlap => return Err(MediaError::new(ErrorKind::InvalidData, "overlapping audio frames")),
    }
    for f in [first, second] {
        let ann = f.annotations();
        if !ann.side_data().is_empty() || !ann.metadata().is_empty() {
            return Err(MediaError::new(ErrorKind::Unsupported, "join needs an explicit annotation merge policy"));
        }
    }
    let count = a.desc().samples_per_channel.checked_add(b.desc().samples_per_channel)
        .ok_or(MediaError::new(ErrorKind::Overflow, "joined sample count overflow"))?;
    let desc = AudioDesc { samples_per_channel: count, ..*a.desc() };
    let shape = desc.shape_for(a.format())?;
    let duration = match (first.duration(), second.duration()) {
        (None, None) => None,
        (Some(_), Some(_)) => Some(Timestamp::new(
            i64::try_from(count).map_err(|_| MediaError::new(ErrorKind::Overflow, "joined duration overflow"))?,
            TimeBase::new(1, desc.rate)?)),
        _ => return Err(MediaError::new(ErrorKind::Unsupported, "join would lose partial duration knowledge")),
    };
    let ann = FrameAnnotations::new(duration, Default::default())?;
    let mut dst = pool.acquire(shape.tight_bytes)?;
    // Interleaved storage has one plane. Planar storage must append B[ch]
    // after A[ch], rather than appending the complete B payload after A.
    for (ch, out) in dst.as_mut_slice().chunks_exact_mut(shape.bytes_per_plane).enumerate() {
        let left = a.plane_bytes(ch)?;
        let right = b.plane_bytes(ch)?;
        let (prefix, suffix) = out.split_at_mut(left.len()); // count is the checked sum, with identical lane/packing
        prefix.copy_from_slice(left);
        suffix.copy_from_slice(right);
    }
    Ok(Frame::Audio(AudioFrame::with_typed_annotations(first.stream(), first.epoch(), first.pts(),
        desc, a.format(), dst.freeze(), ann)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Epoch, MemoryBudget, SharedBytes, StreamId};
    use crate::frame::{ChannelLayout, PcmLayout, SampleId};
    use crate::packet::{MetadataEntry, PacketAnnotations, SideData, SideDataKind};

    fn bytes(p: &[u8]) -> SharedBytes {
        SharedBytes::copy_from_slice(&MemoryBudget::new(p.len()), p).unwrap()
    }
    fn t(ticks: i64, den: u32) -> Timestamp { Timestamp::new(ticks, TimeBase::new(1,den).unwrap()) }
    fn block(packing: PcmLayout, fmt: SampleId, count: usize, start: Option<Timestamp>,
             duration: Option<Timestamp>, annotations: PacketAnnotations, raw: &[u8]) -> Frame {
        Frame::Audio(AudioFrame::with_typed_annotations(StreamId(3), Epoch(1), start,
            AudioDesc { channels: ChannelLayout::Stereo, packing, rate: 3, samples_per_channel: count },
            fmt, bytes(raw), FrameAnnotations::new(duration, annotations).unwrap()).unwrap())
    }
    fn pool(n: usize) -> BufferPool { BufferPool::new(&MemoryBudget::new(n), n, 1).unwrap() }

    #[test]
    fn golden_join_copies_per_plane_for_every_lane_format() {
        for fmt in SampleId::ALL {
            let w = usize::from(fmt.lane().bytes);
            for packing in [PcmLayout::Interleaved, PcmLayout::Planar] {
                // Three sample frames: [L1,R1], [L2,R2], [L3,R3].
                let src_a: &[u8] = match packing { PcmLayout::Interleaved => &[1,11,2,12], PcmLayout::Planar => &[1,2,11,12] };
                let expected: &[u8] = match packing { PcmLayout::Interleaved => &[1,11,2,12,3,13], PcmLayout::Planar => &[1,2,3,11,12,13] };
                let lanes = |codes: &[u8]| -> Vec<u8> {
                    codes.iter().flat_map(|&id| (0..w).map(move |off| id.wrapping_mul(17).wrapping_add(off as u8))).collect()
                };
                let a = block(packing,fmt,2,Some(t(-1,2)),Some(t(4,6)),Default::default(),&lanes(src_a));
                let b = block(packing,fmt,1,Some(t(1,6)),Some(t(1,3)),Default::default(),&lanes(&[3,13]));
                let p = pool(6*w);
                let out = join_audio_frames(&a,&b,&p).unwrap();
                assert_eq!((out.pts(),out.duration(),out.stream(),out.epoch()),(a.pts(),Some(t(3,3)),StreamId(3),Epoch(1)));
                let Frame::Audio(audio) = &out else { panic!("expected audio"); };
                assert_eq!(audio.bytes(),lanes(expected).as_slice());
                assert_eq!((audio.desc().samples_per_channel,audio.desc().packing,audio.format()),(3,packing,fmt));
                assert_eq!(p.idle(),0); drop(out); assert_eq!(p.idle(),1);
            }
        }
    }

    #[test]
    fn missing_duration_is_not_synthesized_and_mixed_is_refused() {
        let f = |start,dur| block(PcmLayout::Interleaved,SampleId::U8,1,Some(t(start,3)),dur,Default::default(),&[3,4]);
        let a = f(-1,None); let b = f(0,None); let p = pool(4);
        let out = join_audio_frames(&a,&b,&p).unwrap();
        assert_eq!(out.duration(),None); drop(out);
        assert!(join_audio_frames(&f(-1,Some(t(1,3))),&b,&p).is_err());
        assert!(join_audio_frames(&a,&f(0,Some(t(1,3))),&p).is_err());
        assert!(join_audio_frames(&a,&f(0,Some(t(2,3))),&p).is_err());
        assert_eq!(p.idle(),1);
    }

    #[test]
    fn reject_gaps_missing_pts_storage_changes_and_annotations() {
        let f = |s,pack,ann| block(pack,SampleId::U8,1,s,None,ann,&[1,2]);
        let a = f(Some(t(0,3)),PcmLayout::Planar,Default::default());
        let p = pool(4);
        for bad in [None, Some(t(2,3)), Some(t(0,3))] {
            assert!(join_audio_frames(&a,&f(bad,PcmLayout::Planar,Default::default()),&p).is_err());
        }
        let start = Some(t(1,3));
        assert!(join_audio_frames(&a,&f(start,PcmLayout::Interleaved,Default::default()),&p).is_err());
        let mut tag = PacketAnnotations::default();
        tag.push_tag(MetadataEntry {namespace:*b"test",key:bytes(b"x"),value:bytes(b"y")}).unwrap();
        let mut side = PacketAnnotations::default();
        side.push_side(SideData {kind:SideDataKind::SkipSamples,data:bytes(&[3])}).unwrap();
        for ann in [tag,side] {
            assert!(join_audio_frames(&a,&f(start,PcmLayout::Planar,ann),&p).is_err());
        }
        assert_eq!(p.idle(),1);
    }

    #[test]
    fn pool_failure_is_atomic_and_does_not_change_input_payloads() {
        let a = block(PcmLayout::Planar,SampleId::U8,1,Some(t(0,3)),None,Default::default(),&[1,9]);
        let b = block(PcmLayout::Planar,SampleId::U8,1,Some(t(1,3)),None,Default::default(),&[2,8]);
        let p = pool(4); let held = p.acquire(4).unwrap();
        assert!(join_audio_frames(&a,&b,&p).is_err()); drop(held);
        assert!(join_audio_frames(&a,&b,&pool(3)).is_err());
        let out = join_audio_frames(&a,&b,&p).unwrap();
        let (Frame::Audio(a),Frame::Audio(b),Frame::Audio(out)) = (&a,&b,out) else { panic!("expected audio"); };
        assert_eq!(a.bytes(),&[1,9]); assert_eq!(b.bytes(),&[2,8]); assert_eq!(out.bytes(),&[1,2,9,8]);
    }
}
