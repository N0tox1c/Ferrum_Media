//! Rational media time in seconds per tick. No implicit wall clock or unknown sentinel.
use crate::{ErrorKind, MediaError, Result};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct TimeBase { num: u32, den: u32 }

impl TimeBase {
    pub fn new(num: u32, den: u32) -> Result<Self> {
        if num == 0 || den == 0 {
            return Err(MediaError::new(ErrorKind::InvalidData, "time base must be positive"));
        }
        let (mut a, mut b) = (num, den);
        while b != 0 { let r = a % b; a = b; b = r; }
        Ok(Self { num: num / a, den: den / a })
    }
    pub const fn num(self) -> u32 { self.num }
    pub const fn den(self) -> u32 { self.den }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rounding { TowardZero, Floor, Ceil, NearestTiesAway }

/// Equality and hashing distinguish representations. Use cmp_time for physical time.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Timestamp { ticks: i64, base: TimeBase }

impl Timestamp {
    pub const fn new(ticks: i64, base: TimeBase) -> Self { Self { ticks, base } }
    pub const fn ticks(self) -> i64 { self.ticks }
    pub const fn base(self) -> TimeBase { self.base }
    pub const fn time_base(self) -> TimeBase { self.base }

    /// Compares actual instants, without rounding into either time base.
    pub fn cmp_time(self, other: Self) -> Ordering {
        // Bound: 2^63 * (2^32-1)^2 < 2^127, including i64::MIN on either side.
        let left = i128::from(self.ticks) * i128::from(self.base.num) * i128::from(other.base.den);
        let right = i128::from(other.ticks) * i128::from(other.base.num) * i128::from(self.base.den);
        left.cmp(&right)
    }

    /// Round only once, after exact rational conversion. A nonrepresentable result is an error.
    pub fn rescale(self, target: TimeBase, rounding: Rounding) -> Result<Self> {
        let overflow = || MediaError::new(ErrorKind::Overflow, "timestamp rescale overflow");
        let n = i128::from(self.ticks).checked_mul(i128::from(self.base.num))
            .and_then(|v| v.checked_mul(i128::from(target.den))).ok_or_else(overflow)?;
        let d = i128::from(self.base.den).checked_mul(i128::from(target.num)).ok_or_else(overflow)?;
        let q = n / d;
        let r = n % d;
        let delta = match rounding {
            Rounding::Floor if r < 0 => -1,
            Rounding::Ceil if r > 0 => 1,
            Rounding::NearestTiesAway if 2 * r.abs() >= d => r.signum(),
            _ => 0,
        };
        let rounded = q.checked_add(delta).ok_or_else(overflow)?;
        let ticks = i64::try_from(rounded).map_err(|_| overflow())?;
        Ok(Self::new(ticks, target))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn b(n: u32, d: u32) -> TimeBase { TimeBase::new(n,d).unwrap() }
    fn t(x: i64, n: u32, d: u32) -> Timestamp { Timestamp::new(x,b(n,d)) }

    #[test]
    fn positive_and_reduced() {
        for (n,d) in [(0,1),(3,0),(0,0)] {
            assert_eq!(TimeBase::new(n,d).unwrap_err().kind, ErrorKind::InvalidData);
        }
        let base = b(48_000,96_000);
        assert_eq!((base.num(),base.den()), (1,2));
        assert_eq!(b(u32::MAX,u32::MAX), b(1,1));
    }

    #[test]
    fn video_and_audio_clocks_do_not_drift() {
        let end = t(30_000,1001,30_000);
        assert_eq!(end.rescale(b(1,1),Rounding::TowardZero).unwrap(), t(1001,1,1));
        assert_eq!(end.rescale(b(1,48_000),Rounding::TowardZero).unwrap(), t(48_048_000,1,48_000));
        assert_eq!(end.rescale(b(1,44_100),Rounding::TowardZero).unwrap(), t(44_144_100,1,44_100));
    }

    #[test]
    fn four_roundings_on_both_sides_of_zero() {
        use Rounding::*;
        let modes = [TowardZero, Floor, Ceil, NearestTiesAway];
        for (num, expected) in [(5,[1,1,2,1]),(6,[1,1,2,2]),(7,[1,1,2,2]),
                (-5,[-1,-2,-1,-1]),(-6,[-1,-2,-1,-2]),(-7,[-1,-2,-1,-2]),
                (-1,[0,-1,0,0]),(0,[0,0,0,0]),(-8,[-2,-2,-2,-2])] {
            for (mode,want) in modes.into_iter().zip(expected) {
                assert_eq!(t(num,1,4).rescale(b(1,1),mode).unwrap().ticks(),want);
            }
        }
    }

    #[test]
    fn compare_without_rescaling_or_treating_ticks_as_seconds() {
        let a=t(1,1,2); let same=t(24,1,48);
        assert_ne!(a,same); assert_eq!(a.cmp_time(same),Ordering::Equal);
        assert_eq!(t(1,1,3).cmp_time(a),Ordering::Less);
        assert_eq!(t(-1,1,3).cmp_time(t(-1,1,2)),Ordering::Greater);
        assert_eq!(t(i64::MIN,u32::MAX,1).cmp_time(t(i64::MAX,1,u32::MAX)),Ordering::Less);
    }

    #[test]
    fn extreme_ticks_and_bases_fail_explicitly() {
        let wide=b(u32::MAX,u32::MAX-1);
        let fine=b(1,u32::MAX);
        for x in [i64::MAX,i64::MIN] {
            let stamp=Timestamp::new(x,wide);
            assert_eq!(stamp.rescale(wide,Rounding::NearestTiesAway).unwrap(),stamp);
            assert_eq!(t(x,u32::MAX,1).rescale(fine,Rounding::TowardZero).unwrap_err().kind,ErrorKind::Overflow);
        }
    }
}
