//! Duration, epoch-aware observations and sample-accurate timeline utilities.
use crate::{Epoch, ErrorKind, MediaError, Result, Rounding, TimeBase, Timestamp};

fn overflow() -> MediaError { MediaError::new(ErrorKind::Overflow, "timeline overflow") }
fn different_base() -> MediaError { MediaError::new(ErrorKind::InvalidData, "time bases differ; rescale explicitly") }
fn stale() -> MediaError { MediaError::new(ErrorKind::InvalidState, "different timeline epoch") }

/// Non-negative, representable duration in explicit units. Unknown is Option::None.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DurationTicks(Timestamp);
impl DurationTicks {
    pub fn new(ticks: i64, base: TimeBase) -> Result<Self> {
        if ticks < 0 { return Err(MediaError::new(ErrorKind::InvalidData, "negative duration")); }
        Ok(Self(Timestamp::new(ticks, base)))
    }
    pub const fn ticks(self) -> i64 { self.0.ticks() }
    pub const fn base(self) -> TimeBase { self.0.base() }
    pub fn rescale(self, target: TimeBase, mode: Rounding) -> Result<Self> {
        self.0.rescale(target,mode).map(Self)
    }
    pub fn add_to(self, ts: Timestamp) -> Result<Timestamp> {
        if ts.base() != self.base() { return Err(different_base()); }
        let n = i128::from(ts.ticks()) + i128::from(self.ticks()); // sum of two i64 fits i128
        Ok(Timestamp::new(i64::try_from(n).map_err(|_| overflow())?, self.base()))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EpochTime { pub epoch: Epoch, pub stamp: Option<Timestamp> }
impl EpochTime {
    /// A different epoch is always an error, even if its timestamps are unknown.
    pub fn duration_since(self, earlier: Self) -> Result<Option<DurationTicks>> {
        if self.epoch != earlier.epoch { return Err(stale()); }
        let (Some(a), Some(b)) = (self.stamp, earlier.stamp) else { return Ok(None); };
        if a.base() != b.base() { return Err(different_base()); }
        let delta = i128::from(a.ticks()) - i128::from(b.ticks());
        if delta < 0 { return Err(MediaError::new(ErrorKind::InvalidData, "end precedes start")); }
        Ok(Some(DurationTicks::new(i64::try_from(delta).map_err(|_| overflow())?, a.base())?))
    }
}
/// One sample means one sample per channel. Wall-clock time is never inferred.
#[derive(Clone, Debug)]
pub struct SampleClock { epoch: Epoch, rate: u32, base: TimeBase, origin: Option<i64>, samples: u64 }
impl SampleClock {
    pub fn new(epoch: Epoch, rate: u32, base: TimeBase, origin_ticks: Option<i64>) -> Result<Self> {
        if rate == 0 { return Err(MediaError::new(ErrorKind::InvalidData, "zero sample rate")); }
        Ok(Self {epoch, rate, base, origin: origin_ticks, samples: 0})
    }
    pub const fn epoch(&self) -> Epoch { self.epoch }
    pub const fn samples(&self) -> u64 { self.samples }
    pub const fn rate(&self) -> u32 { self.rate }
    pub const fn base(&self) -> TimeBase { self.base }

    fn at(&self, count: u64, mode: Rounding) -> Result<EpochTime> {
        let Some(origin) = self.origin else { return Ok(EpochTime{epoch:self.epoch,stamp:None}); };
        let n = i128::from(count).checked_mul(i128::from(self.base.den())).ok_or_else(overflow)?;
        let d = i128::from(self.rate).checked_mul(i128::from(self.base.num())).ok_or_else(overflow)?;
        // Split before adding origin: no products of a signed origin and denominator.
        let lo = i128::from(origin).checked_add(n / d).ok_or_else(overflow)?;
        let rem = n % d;
        let up = rem != 0 && match mode {
            Rounding::Floor => false,
            Rounding::Ceil => true,
            Rounding::TowardZero => lo < 0,
            Rounding::NearestTiesAway => rem * 2 > d || (rem * 2 == d && lo >= 0),
        };
        let ticks = lo.checked_add(if up {1} else {0}).ok_or_else(overflow)?;
        let stamp = Timestamp::new(i64::try_from(ticks).map_err(|_| overflow())?,self.base);
        Ok(EpochTime{epoch:self.epoch,stamp:Some(stamp)})
    }
    pub fn now(&self, mode: Rounding) -> Result<EpochTime> { self.at(self.samples,mode) }
    /// Reject stale events and leave the clock unchanged on any error.
    pub fn advance(&mut self, epoch: Epoch, samples: u64, mode: Rounding) -> Result<EpochTime> {
        if epoch != self.epoch { return Err(stale()); }
        let next = self.samples.checked_add(samples).ok_or_else(overflow)?;
        let result = self.at(next,mode)?;
        self.samples = next;
        Ok(result)
    }
    /// Starts a discontinuity and atomically replaces the rate, base and anchor.
    pub fn reset(&mut self, rate: u32, base: TimeBase, origin_ticks: Option<i64>) -> Result<Epoch> {
        let next = self.epoch.next()?;
        let fresh = Self::new(next,rate,base,origin_ticks)?;
        *self = fresh;
        Ok(next)
    }
}
/// Missing-PTS policy for presentation units with a caller-proven fixed
/// period (e.g. 1001/30000 seconds per video frame, or 1/rate per audio sample).
/// Never infer constant cadence from a nominal frame rate or decoder output order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MissingPts { KeepUnknown, RequireObserved, FromCadence(Rounding) }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresentationTime { Observed(Timestamp), FromCadence(Timestamp), Unknown }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CadenceTimeline {
    stream: crate::StreamId, epoch: Epoch, origin: Option<Timestamp>, period: TimeBase,
}
impl CadenceTimeline {
    /// Origin is the media PTS at presentation index zero, not a wall/NTP clock.
    /// Index counts units in presentation order, not packets or decode order.
    pub const fn new(stream: crate::StreamId, epoch: Epoch, origin: Option<Timestamp>, period: TimeBase) -> Self {
        Self {stream, epoch, origin, period}
    }
    /// Observed timestamps always retain their own units and provenance. For
    /// synthesis only, calculate origin + index * period and round once in
    /// the specified output clock. No anchor yields Unknown, never zero.
    pub fn resolve(&self, stream: crate::StreamId, observation: EpochTime, index: i64,
                   target: TimeBase, policy: MissingPts) -> Result<PresentationTime> {
        if stream != self.stream || observation.epoch != self.epoch {
            return Err(MediaError::new(ErrorKind::InvalidState, "cadence stream or epoch mismatch"));
        }
        if let Some(ts) = observation.stamp { return Ok(PresentationTime::Observed(ts)); }
        match policy {
            MissingPts::KeepUnknown => Ok(PresentationTime::Unknown),
            MissingPts::RequireObserved => Err(MediaError::new(ErrorKind::InvalidData, "observed PTS required")),
            MissingPts::FromCadence(mode) => {
                let ts = crate::time_math::add(self.origin, Some(Timestamp::new(index, self.period)), target, mode)?;
                Ok(ts.map_or(PresentationTime::Unknown, PresentationTime::FromCadence))
            }
        }
    }
    /// Explicit new presentation epoch. Do not retain the old anchor, even
    /// when the new cadence is unchanged. The caller supplies the new index zero.
    pub fn reset(&mut self, next_epoch: Epoch, origin: Option<Timestamp>, period: TimeBase) -> Result<()> {
        if next_epoch <= self.epoch { return Err(stale()); }
        *self = Self::new(self.stream, next_epoch, origin, period);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn b(n:u32,d:u32)->TimeBase{TimeBase::new(n,d).unwrap()}
    fn m(epoch:u64,ticks:i64,base:TimeBase)->EpochTime{EpochTime{epoch:Epoch(epoch),stamp:Some(Timestamp::new(ticks,base))}}
    #[test]
    fn duration_unknown_zero_negative_epoch_and_bounds() {
        let base=b(1,1000);let a=m(1,-5,base);let z=m(1,0,base);
        assert_eq!(z.duration_since(a).unwrap().unwrap().ticks(),5);
        assert_eq!(a.duration_since(a).unwrap().unwrap().ticks(),0);
        let none=EpochTime{epoch:Epoch(1),stamp:None};assert_eq!(none.duration_since(a),Ok(None));
        assert_eq!(m(2,0,base).duration_since(none).unwrap_err().kind,ErrorKind::InvalidState);
        assert_eq!(a.duration_since(z).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(m(1,0,b(1,1)).duration_since(a).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(m(1,i64::MAX,base).duration_since(m(1,i64::MIN,base)).unwrap_err().kind,ErrorKind::Overflow);
        assert!(DurationTicks::new(-1,base).is_err());
        let one=DurationTicks::new(1,base).unwrap();
        assert_eq!(one.add_to(Timestamp::new(i64::MAX,base)).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(one.rescale(b(1,1_000_000),Rounding::Floor).unwrap().ticks(),1000);
    }
    #[test]
    fn rational_clock_is_chunk_independent_for_1001_seconds_and_one_year() {
        let base=b(1,1000);let ep=Epoch(8);let origin=-567;
        let mut c=SampleClock::new(ep,44_100,base,Some(origin)).unwrap();let mut single=c.clone();
        for _ in 0..1001 {c.advance(ep,1,Rounding::Floor).unwrap();c.advance(ep,44_099,Rounding::Floor).unwrap();}
        let one=single.advance(ep,44_144_100,Rounding::Floor).unwrap();
        assert_eq!(c.now(Rounding::Floor).unwrap(),one);assert_eq!(one,m(8,origin+1_001_000,base));
        let year=365u64*86400*44100;
        assert_eq!(c.advance(ep,year-44_144_100,Rounding::Floor).unwrap(),m(8,origin+31_536_000_000,base));
    }
    #[test]
    fn rounds_absolute_negative_and_positive_half_ties() {
        let ep=Epoch(0);let base=b(1,1);let mut c=SampleClock::new(ep,2,base,Some(-1)).unwrap();
        assert_eq!(c.advance(ep,1,Rounding::NearestTiesAway).unwrap(),m(0,-1,base));
        assert_eq!(c.now(Rounding::TowardZero).unwrap(),m(0,0,base));
        assert_eq!(c.now(Rounding::Floor).unwrap(),m(0,-1,base));
        assert_eq!(c.now(Rounding::Ceil).unwrap(),m(0,0,base));
        assert_eq!(c.advance(ep,2,Rounding::NearestTiesAway).unwrap(),m(0,1,base));
    }
    #[test]
    fn discontinuity_and_overflow_are_transactional() {
        let mut c=SampleClock::new(Epoch(3),1,b(1,1),None).unwrap();
        assert_eq!(c.advance(Epoch(3),u64::MAX,Rounding::Floor).unwrap().stamp,None);
        assert_eq!(c.advance(Epoch(3),1,Rounding::Floor).unwrap_err().kind,ErrorKind::Overflow);
        assert!(c.reset(0,b(1,1),Some(0)).is_err());assert_eq!(c.samples(),u64::MAX);
        let ep=c.reset(1,b(1,1),Some(i64::MAX)).unwrap();assert_eq!(ep,Epoch(4));
        assert_eq!(c.advance(Epoch(3),1,Rounding::Floor).unwrap_err().kind,ErrorKind::InvalidState);
        assert_eq!(c.advance(ep,1,Rounding::Floor).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(c.samples(),0);assert_eq!(c.now(Rounding::Floor).unwrap(),m(4,i64::MAX,b(1,1)));
        let mut last=SampleClock::new(Epoch(u64::MAX),1,b(1,1),Some(-1)).unwrap();
        assert_eq!(last.reset(2,b(1,2),None).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(last.now(Rounding::Floor).unwrap(),m(u64::MAX,-1,b(1,1)));
    }
    #[test]
    fn cadence_observed_and_unknown_paths_never_reanchor_or_synthesize_silently() {
        let stream=crate::StreamId(2); let epoch=Epoch(8); let sec=b(1,1);
        let mut clock=CadenceTimeline::new(stream,epoch,None,b(1,48000));
        let unknown=EpochTime {epoch,stamp:None};
        let pts=Timestamp::new(-1,b(1,3));
        for mode in [MissingPts::KeepUnknown,MissingPts::RequireObserved,MissingPts::FromCadence(Rounding::Ceil)] {
            assert_eq!(clock.resolve(stream,EpochTime{epoch,stamp:Some(pts)},10,sec,mode),Ok(PresentationTime::Observed(pts)));
        }
        assert_eq!(clock.resolve(stream,unknown,12,sec,MissingPts::KeepUnknown),Ok(PresentationTime::Unknown));
        assert_eq!(clock.resolve(stream,unknown,12,sec,MissingPts::FromCadence(Rounding::Floor)),Ok(PresentationTime::Unknown));
        assert_eq!(clock.resolve(stream,unknown,12,sec,MissingPts::RequireObserved).unwrap_err().kind,ErrorKind::InvalidData);
        clock.reset(Epoch(9),Some(pts),b(1,3)).unwrap();
        assert_eq!(clock.resolve(stream,unknown,0,sec,MissingPts::KeepUnknown).unwrap_err().kind,ErrorKind::InvalidState);
        let now=EpochTime{epoch:Epoch(9),stamp:None};
        assert_eq!(clock.resolve(crate::StreamId(3),now,1,sec,MissingPts::KeepUnknown).unwrap_err().kind,ErrorKind::InvalidState);
        assert!(clock.reset(Epoch(9),None,sec).is_err());
        assert_eq!(clock.resolve(stream,now,1,sec,MissingPts::FromCadence(Rounding::Ceil)),Ok(PresentationTime::FromCadence(Timestamp::new(0,sec))));
    }
    #[test]
    fn cfr_golden_has_no_cumulative_rounding_and_negative_preroll_is_valid() {
        let s=crate::StreamId(1); let e=Epoch(0); let sec=b(1,1);
        let mut clock=CadenceTimeline::new(s,e,Some(Timestamp::new(0,sec)),b(1001,30000));
        let input=EpochTime{epoch:e,stamp:None}; let mode=MissingPts::FromCadence(Rounding::NearestTiesAway);
        for (index,target,expected) in [(30000,sec,1001),(30000,b(1,44100),44144100),
            (30000,b(1,48000),48048000),(-30000,sec,-1001)] {
            assert_eq!(clock.resolve(s,input,index,target,mode),Ok(PresentationTime::FromCadence(Timestamp::new(expected,target))));
        }
        clock.reset(Epoch(1),None,b(1,24)).unwrap();
        assert_eq!(clock.resolve(s,EpochTime{epoch:Epoch(1),stamp:None},1,sec,mode),Ok(PresentationTime::Unknown));
    }
    #[test]
    fn synthesized_pts_overflow_is_not_clipped() {
        let s=crate::StreamId(0); let e=Epoch(2); let sec=b(1,1);
        let clock=CadenceTimeline::new(s,e,Some(Timestamp::new(i64::MAX,sec)),sec);
        let input=EpochTime{epoch:e,stamp:None};
        assert_eq!(clock.resolve(s,input,1,sec,MissingPts::FromCadence(Rounding::Floor)).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(clock.resolve(s,input,0,sec,MissingPts::FromCadence(Rounding::Floor)),Ok(PresentationTime::FromCadence(Timestamp::new(i64::MAX,sec))));
    }

}
