//! An opt-in interpretation of **Ferrum's own** skip-samples v1 annotation.
//! Never sniff foreign payloads (including the unnamespaced `SkipSamples` kind).
//! This interprets a declaration; it does not edit a frame or infer total length,
//! validity against a stream duration, or compatibility with any other format.

use crate::packet::{SideData, SideDataKind, MAX_SIDE_ITEMS};

/// Ferrum side-data namespace, type 1, version 1. Other versions are opaque.
pub const SKIP_SAMPLES_V1: SideDataKind = SideDataKind::Opaque {
    namespace: *b"FMSD", type_id: 0x0001_0001,
};

/// Raw reason code with lossless round-trip, including values without known semantics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SkipReason(pub u8);

impl SkipReason {
    pub const UNSPECIFIED: Self = Self(0);
    pub const ENCODER_DELAY: Self = Self(1);
    pub const ENCODER_PADDING: Self = Self(2);
    pub const EDIT: Self = Self(3);
}

/// Counts in samples *per channel*, not bytes or sum across channels. A zero
/// count is a real declaration and its reason is still preserved.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SkipSamplesV1 {
    pub leading: u64,
    pub trailing: u64,
    pub leading_reason: SkipReason,
    pub trailing_reason: SkipReason,
}

impl SkipSamplesV1 {
    /// Exactly 18 bytes: leading/trailing u64 little-endian, then two reason bytes.
    pub fn to_payload(self) -> [u8; 18] {
        let mut b = [0; 18];
        b[0..8].copy_from_slice(&self.leading.to_le_bytes());
        b[8..16].copy_from_slice(&self.trailing.to_le_bytes());
        b[16] = self.leading_reason.0;
        b[17] = self.trailing_reason.0;
        b
    }
    fn from_payload(b: &[u8; 18]) -> Self {
        let mut a = [0; 8];
        a.copy_from_slice(&b[0..8]);
        let leading = u64::from_le_bytes(a);
        a.copy_from_slice(&b[8..16]);
        Self { leading, trailing: u64::from_le_bytes(a),
               leading_reason: SkipReason(b[16]), trailing_reason: SkipReason(b[17]) }
    }
}

/// Indices refer to the unchanged original list. Duplicate takes precedence over
/// malformed length; the first two matching positions suffice to prove ambiguity.
#[derive(Debug)]
pub enum SkipLookup<'a> {
    Absent,
    TooManyItems,
    Duplicate { first: usize, second: usize },
    InvalidLength { index: usize, raw: &'a SideData },
    Present { index: usize, raw: &'a SideData, value: SkipSamplesV1 },
}

/// Read only Ferrum v1 entries from the caller's raw side-data list. No
/// allocations, reinterpretation of other namespaces, or side effects.
pub fn inspect_skip_samples_v1(items: &[SideData]) -> SkipLookup<'_> {
    if items.len() > MAX_SIDE_ITEMS { return SkipLookup::TooManyItems; }
    let mut hits = items.iter().enumerate().filter(|(_, s)| s.kind == SKIP_SAMPLES_V1);
    let Some((index, raw)) = hits.next() else { return SkipLookup::Absent; };
    if let Some((second, _)) = hits.next() {
        return SkipLookup::Duplicate { first: index, second };
    }
    let Ok(payload) = <&[u8; 18]>::try_from(raw.data.as_slice()) else {
        return SkipLookup::InvalidLength { index, raw };
    };
    SkipLookup::Present { index, raw, value: SkipSamplesV1::from_payload(payload) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemoryBudget, SharedBytes};

    fn item(kind: SideDataKind, payload: &[u8]) -> SideData {
        SideData { kind, data: SharedBytes::copy_from_slice(&MemoryBudget::new(payload.len()), payload).unwrap() }
    }

    #[test]
    fn golden_payload_preserves_endian_zero_extremes_and_unknown_reasons() {
        let mut b = [255; 18];
        b[..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        b[16] = 3;
        let mut entries = vec![item(SideDataKind::DisplayMatrix, &[]), item(SKIP_SAMPLES_V1, &b)];
        let SkipLookup::Present { index, raw, value } = inspect_skip_samples_v1(&entries) else { panic!("missing v1"); };
        assert_eq!(index, 1);
        assert!(std::ptr::eq(raw, &entries[1]));
        assert_eq!(value.leading, 0x0807060504030201);
        assert_eq!(value.trailing, u64::MAX);
        assert_eq!((value.leading_reason, value.trailing_reason), (SkipReason::EDIT, SkipReason(255)));
        assert_eq!(value.to_payload(), b);
        b[..16].fill(0);
        entries[1] = item(SKIP_SAMPLES_V1, &b);
        let SkipLookup::Present { value, .. } = inspect_skip_samples_v1(&entries) else { panic!("absent zero"); };
        assert_eq!((value.leading, value.trailing), (0, 0));
        assert_eq!(value.to_payload(), b);
    }

    #[test]
    fn foreign_and_unversioned_payloads_are_never_sniffed() {
        let foreign = [SideDataKind::SkipSamples,
            SideDataKind::Opaque { namespace: *b"othr", type_id: 0x0001_0001 },
            SideDataKind::Opaque { namespace: *b"FMSD", type_id: 0x0001_0002 }];
        let items = foreign.map(|kind| item(kind, &[0; 18]));
        assert!(matches!(inspect_skip_samples_v1(&items), SkipLookup::Absent));
        assert!(matches!(inspect_skip_samples_v1(&[]), SkipLookup::Absent));
    }

    #[test]
    fn duplicate_precedes_malformed_and_keeps_both_originals() {
        for len in [0, 17, 19] {
            let entries = [item(SKIP_SAMPLES_V1, &vec![42; len]), item(SideDataKind::SkipSamples, &[]), item(SKIP_SAMPLES_V1, &[1;18])];
            assert!(matches!(inspect_skip_samples_v1(&entries), SkipLookup::Duplicate { first: 0, second: 2 }));
            let SkipLookup::InvalidLength { index, raw } = inspect_skip_samples_v1(&entries[..2]) else { panic!("expected invalid"); };
            assert_eq!(index, 0);
            assert!(std::ptr::eq(raw, &entries[0]));
            assert_eq!(raw.data.as_slice(), vec![42; len].as_slice());
        }
    }

    #[test]
    fn list_limit_is_checked_before_interpretation() {
        let mut entries = vec![item(SideDataKind::DisplayMatrix, &[]); MAX_SIDE_ITEMS];
        assert!(matches!(inspect_skip_samples_v1(&entries), SkipLookup::Absent));
        entries.push(item(SKIP_SAMPLES_V1, &[0;18]));
        assert!(matches!(inspect_skip_samples_v1(&entries), SkipLookup::TooManyItems));
    }
}
