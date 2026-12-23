use crate::{ErrorKind, MediaError, Result};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct StreamId(pub u32);
/// Optional logical track identity, distinct from stream id; no automatic equivalence.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TrackId(pub u64);
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NodeId(pub u32);
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Epoch(pub u64);

impl Epoch {
    pub fn next(self) -> Result<Self> {
        self.0.checked_add(1).map(Self).ok_or(MediaError::new(ErrorKind::Overflow, "epoch overflow"))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn epoch_increases_and_cannot_wrap() {
        assert_eq!(Epoch(41).next(), Ok(Epoch(42)));
        assert_eq!(Epoch(u64::MAX).next().unwrap_err().kind, ErrorKind::Overflow);
    }
}
