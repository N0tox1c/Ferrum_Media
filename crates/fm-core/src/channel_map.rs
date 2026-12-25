//! Logical, borrowed channel reorder. No mixing, dropping, relabeling, or rewriting PCM.
use crate::frame::{AudioFrame, ChannelLayout};
use crate::{ErrorKind, MediaError, Result};

/// Output slot -> input slot, determined solely by matching declared speaker identities.
/// Both layouts must name the exact same set of speakers (including discrete IDs).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChannelPermutation {
    source: ChannelLayout,
    destination: ChannelLayout,
    input_slots: [u8; ChannelLayout::MAX_CHANNELS],
}

impl ChannelPermutation {
    pub fn new(source: ChannelLayout, destination: ChannelLayout) -> Result<Self> {
        if source.channels() != destination.channels() {
            return Err(MediaError::new(ErrorKind::Unsupported, "channel permutation cannot change channel count"));
        }
        let mut input_slots = [0; ChannelLayout::MAX_CHANNELS];
        for (out, speaker) in destination.positions().iter().enumerate() {
            let input = source.index_of(*speaker).ok_or(MediaError::new(
                ErrorKind::Unsupported, "channel permutation requires identical speaker sets"
            ))?;
            // ChannelLayout's constructors bound every slot to 0..8 and prohibit duplicates.
            input_slots[out] = input as u8;
        }
        Ok(Self { source, destination, input_slots })
    }

    pub fn source(&self) -> ChannelLayout { self.source }
    pub fn destination(&self) -> ChannelLayout { self.destination }
    pub fn input_slots(&self) -> &[u8] { &self.input_slots[..self.destination.channels()] }

    /// Validate the complete input order once, not merely its channel count.
    pub fn view<'a>(&self, frame: &'a AudioFrame) -> Result<ChannelView<'a>> {
        if self.source != frame.desc().channels {
            return Err(MediaError::new(ErrorKind::InvalidData, "frame channel order differs from permutation source"));
        }
        Ok(ChannelView { plan: *self, frame })
    }
}

/// Read-only lane access in destination order. This does not claim the original raw
/// buffer is already interleaved or laid out in the destination order.
#[derive(Clone, Copy, Debug)]
pub struct ChannelView<'a> {
    plan: ChannelPermutation,
    frame: &'a AudioFrame,
}

impl<'a> ChannelView<'a> {
    pub fn layout(&self) -> ChannelLayout { self.plan.destination }
    pub fn sample_bytes(&self, out: usize, sample: usize) -> Result<&'a [u8]> {
        let input = self.plan.input_slots().get(out).copied().ok_or(
            MediaError::new(ErrorKind::InvalidData, "output channel out of range")
        )?;
        self.frame.sample_bytes(usize::from(input), sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{AudioDesc, PcmLayout, SampleId, Speaker};
    use crate::{Epoch, MemoryBudget, SharedBytes, StreamId};

    #[test]
    fn exact_sets_only_including_discrete_identity() {
        use Speaker::*;
        let s = ChannelLayout::ordered(&[Discrete(255), FrontLeft, FrontRight]).unwrap();
        let d = ChannelLayout::ordered(&[FrontLeft, FrontRight, Discrete(255)]).unwrap();
        assert_eq!(ChannelPermutation::new(s, d).unwrap().input_slots(), &[1, 2, 0]);
        assert_eq!(ChannelPermutation::new(d, s).unwrap().input_slots(), &[2, 0, 1]);
        for bad in [ChannelLayout::Stereo, ChannelLayout::ordered(&[Discrete(0), FrontLeft, FrontRight]).unwrap()] {
            assert_eq!(ChannelPermutation::new(s, bad).unwrap_err().kind, ErrorKind::Unsupported);
        }
    }

    #[test]
    fn mono_identity_and_full_eight_channel_reverse() {
        let mono = ChannelLayout::Mono;
        assert_eq!(ChannelPermutation::new(mono, mono).unwrap().input_slots(), &[0]);
        let mut speakers = [Speaker::Discrete(0); ChannelLayout::MAX_CHANNELS];
        for (i, slot) in speakers.iter_mut().enumerate() { *slot = Speaker::Discrete(i as u8); }
        let src = ChannelLayout::ordered(&speakers).unwrap();
        speakers.reverse();
        let dst = ChannelLayout::ordered(&speakers).unwrap();
        let p = ChannelPermutation::new(src, dst).unwrap();
        assert_eq!((p.source(), p.destination()), (src, dst));
        assert_eq!(p.input_slots(), &[7, 6, 5, 4, 3, 2, 1, 0]);
    }

    #[test]
    fn wide_front_center_speakers_are_not_side_or_discrete_aliases() {
        use Speaker::*;
        let wide=ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackLeft,BackRight,FrontLeftOfCenter,FrontRightOfCenter]).unwrap();
        let rear_side=ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackLeft,BackRight,SideLeft,SideRight]).unwrap();
        let reordered=ChannelLayout::ordered(&[FrontCenter,FrontLeftOfCenter,FrontRightOfCenter,FrontLeft,FrontRight,BackLeft,BackRight,LowFrequency]).unwrap();
        assert_eq!(ChannelPermutation::new(wide,reordered).unwrap().input_slots(), &[2,6,7,0,1,4,5,3]);
        assert!(ChannelPermutation::new(wide,rear_side).is_err());
        assert_ne!(FrontLeftOfCenter,FrontLeft);assert_ne!(FrontRightOfCenter,FrontRight);assert_ne!(FrontLeftOfCenter,Discrete(6));
    }

    #[test]
    fn borrowed_lanes_follow_order_not_packing_or_numeric_value() {
        use Speaker::*;
        let reversed = ChannelLayout::ordered(&[FrontRight, FrontLeft]).unwrap();
        let plan = ChannelPermutation::new(ChannelLayout::Stereo, reversed).unwrap();
        for packing in [PcmLayout::Interleaved, PcmLayout::Planar] {
            for format in SampleId::ALL {
                let desc = AudioDesc { rate: 48000, channels: ChannelLayout::Stereo, samples_per_channel: 3, packing };
                let bytes: Vec<u8> = (0..desc.shape_for(format).unwrap().tight_bytes).map(|i| (255-i) as u8).collect();
                let data = SharedBytes::copy_from_slice(&MemoryBudget::new(bytes.len()), &bytes).unwrap();
                let f = AudioFrame::new_typed(StreamId(1), Epoch(0), None, desc, format, data).unwrap();
                let v = plan.view(&f).unwrap();
                assert_eq!(v.layout(), reversed);
                for out in 0..2 {
                    for sample in 0..3 {
                        let got = v.sample_bytes(out, sample).unwrap();
                        let lane = f.sample_bytes(1-out, sample).unwrap();
                        assert!(std::ptr::eq(got, lane));
                    }
                }
                assert!(v.sample_bytes(usize::MAX, 0).is_err());
                assert!(v.sample_bytes(0, usize::MAX).is_err());
                assert!(ChannelPermutation::new(reversed, ChannelLayout::Stereo).unwrap().view(&f).is_err());
            }
        }
    }
}
