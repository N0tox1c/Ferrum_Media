//! Immutable encoded payload; explicit timing updates preserve ordered, lossless metadata.
use crate::{Epoch, ErrorKind, MediaError, Result, SharedBytes, StreamId, Timestamp};

pub const MAX_SIDE_ITEMS: usize = 64;
pub const MAX_TAGS: usize = 256;
/// Sum of visible byte lengths of all side data, metadata keys and metadata values.
/// Count every occurrence even if several entries share one allocation.
pub const MAX_ANNOTATION_BYTES: usize = 1 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PacketFlags { pub key: bool, pub corrupt: bool, pub discard: bool }

#[derive(Clone, Copy, Debug, Default)]
pub struct PacketHeader {
    pub pts: Option<Timestamp>,
    pub dts: Option<Timestamp>,
    pub duration: Option<Timestamp>,
    pub position: Option<u64>,
    pub flags: PacketFlags,
}

/// Type of raw side data. An unrecognised data block must retain its source namespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SideDataKind {
    CodecConfiguration, DisplayMatrix, SkipSamples, MasteringDisplay, ContentLight,
    Opaque { namespace: [u8; 4], type_id: u32 },
}
#[derive(Clone, Debug)]
pub struct SideData { pub kind: SideDataKind, pub data: SharedBytes }

/// Namespace scopes original key bytes; values need not be UTF-8. Repeated keys are valid.
#[derive(Clone, Debug)]
pub struct MetadataEntry {
    pub namespace: [u8; 4], pub key: SharedBytes, pub value: SharedBytes,
}

#[derive(Clone, Debug, Default)]
pub struct PacketAnnotations {
    sides: Vec<SideData>, tags: Vec<MetadataEntry>, bytes: usize,
}
fn limit() -> MediaError { MediaError::new(ErrorKind::ResourceLimit, "packet annotation limit") }
impl PacketAnnotations {
    fn next_bytes(&self, n: usize) -> Result<usize> {
        self.bytes.checked_add(n).filter(|v| *v <= MAX_ANNOTATION_BYTES).ok_or_else(limit)
    }
    pub fn push_side(&mut self, entry: SideData) -> Result<()> {
        if self.sides.len() >= MAX_SIDE_ITEMS { return Err(limit()); }
        let next = self.next_bytes(entry.data.len())?;
        self.sides.try_reserve(1).map_err(|_| limit())?;
        self.sides.push(entry); self.bytes = next; Ok(())
    }
    pub fn push_tag(&mut self, entry: MetadataEntry) -> Result<()> {
        if self.tags.len() >= MAX_TAGS { return Err(limit()); }
        let n = entry.key.len().checked_add(entry.value.len()).ok_or_else(limit)?;
        let next = self.next_bytes(n)?;
        self.tags.try_reserve(1).map_err(|_| limit())?;
        self.tags.push(entry); self.bytes = next; Ok(())
    }
    pub fn side_data(&self) -> &[SideData] { &self.sides }
    pub fn metadata(&self) -> &[MetadataEntry] { &self.tags }
    pub fn byte_len(&self) -> usize { self.bytes }
}

#[derive(Clone, Debug)]
pub struct Packet {
    stream: StreamId, epoch: Epoch, payload: SharedBytes,
    header: PacketHeader, annotations: PacketAnnotations,
}
impl Packet {
    /// No guessing of missing timestamps, no assumption that PTS >= DTS,
    /// and no implicit conversion between explicit rational time bases.
    pub fn new(stream: StreamId, epoch: Epoch, payload: SharedBytes,
               header: PacketHeader, annotations: PacketAnnotations) -> Result<Self> {
        if header.duration.is_some_and(|d| d.ticks() < 0) {
            return Err(MediaError::new(ErrorKind::InvalidData, "negative packet duration"));
        }
        Ok(Self { stream, epoch, payload, header, annotations })
    }
    /// Re-express all known header times in the target clock. Unknown fields
    /// stay unknown. Non-integral output ticks are unsupported; an integral
    /// result outside i64 is overflow. Neither error changes any field.
    /// Only the timing header changes: no payload/tag allocation or conversion.
    pub fn rescale_timing_exact(&mut self, target: crate::TimeBase) -> Result<()> {
        let exact = |time: Timestamp| -> Result<Timestamp> {
            // The input magnitude is at most 2^63 * (2^32 - 1)^2 < 2^127.
            let n = i128::from(time.ticks()) * i128::from(time.base().num()) * i128::from(target.den());
            let d = i128::from(time.base().den()) * i128::from(target.num());
            if n % d != 0 {
                return Err(MediaError::new(ErrorKind::Unsupported, "packet timing not integral in target clock"));
            }
            let ticks = i64::try_from(n / d)
                .map_err(|_| MediaError::new(ErrorKind::Overflow, "packet timing exceeds target range"))?;
            Ok(Timestamp::new(ticks, target))
        };
        let pts = self.header.pts.map(&exact).transpose()?;
        let dts = self.header.dts.map(&exact).transpose()?;
        let duration = self.header.duration.map(&exact).transpose()?;
        self.header = PacketHeader { pts, dts, duration, ..self.header };
        Ok(())
    }
    /// Atomically remove only explicitly requested entries and return original
    /// bytes and reasons for the loss. Indices always refer to this pre-edit packet.
    pub fn apply_annotation_drops(&mut self, requests: &[crate::metadata_transform::DropRequest])
        -> Result<Vec<crate::metadata_transform::AuditRecord>> {
        crate::metadata_transform::apply_drops(&mut self.annotations, requests)
    }
    pub fn stream(&self) -> StreamId { self.stream }
    pub fn epoch(&self) -> Epoch { self.epoch }
    pub fn payload(&self) -> &SharedBytes { &self.payload }
    pub fn pts(&self) -> Option<Timestamp> { self.header.pts }
    pub fn dts(&self) -> Option<Timestamp> { self.header.dts }
    pub fn duration(&self) -> Option<Timestamp> { self.header.duration }
    pub fn position(&self) -> Option<u64> { self.header.position }
    pub fn flags(&self) -> PacketFlags { self.header.flags }
    pub fn side_data(&self) -> &[SideData] { self.annotations.side_data() }
    pub fn metadata(&self) -> &[MetadataEntry] { self.annotations.metadata() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemoryBudget, TimeBase};
    fn bytes(data: &[u8]) -> SharedBytes {
        SharedBytes::copy_from_slice(&MemoryBudget::new(data.len()), data).unwrap()
    }
    fn packet(h: PacketHeader) -> Result<Packet> {
        Packet::new(StreamId(7), Epoch(1), bytes(b"a"), h, PacketAnnotations::default())
    }
    #[test]
    fn unknown_zero_and_reordered_signed_times_are_distinct() {
        let a = TimeBase::new(1, 25).unwrap(); let b = TimeBase::new(1, 1000).unwrap();
        let p = packet(PacketHeader::default()).unwrap();
        assert_eq!((p.pts(),p.dts(),p.duration(),p.position()), (None,None,None,None));
        let h = PacketHeader { pts: Some(Timestamp::new(-1,a)), dts: Some(Timestamp::new(0,b)),
            duration: Some(Timestamp::new(0,a)), position: Some(0), flags: PacketFlags::default() };
        let p = packet(h).unwrap();
        assert_eq!((p.pts(),p.dts(),p.duration(),p.position()),(h.pts,h.dts,h.duration,Some(0)));
        assert_eq!(packet(PacketHeader { duration: Some(Timestamp::new(-1,a)), ..h }).unwrap_err().kind, ErrorKind::InvalidData);
    }
    #[test]
    fn side_item_limit_rejects_even_empty_blocks_without_mutating() {
        let mut a = PacketAnnotations::default();
        let item = SideData { kind: SideDataKind::Opaque { namespace: *b"test", type_id: 7 }, data: bytes(b"") };
        for _ in 0..MAX_SIDE_ITEMS { a.push_side(item.clone()).unwrap(); }
        assert_eq!(a.push_side(item).unwrap_err().kind, ErrorKind::ResourceLimit);
        assert_eq!((a.byte_len(),a.side_data().len()), (0,MAX_SIDE_ITEMS));
    }
    #[test]
    fn byte_limit_is_shared_between_side_data_and_tags() {
        let mut a = PacketAnnotations::default();
        let tag = MetadataEntry { namespace: *b"raw ", key: bytes(&[0xff]), value: bytes(&[0, 0x80]) };
        a.push_tag(tag.clone()).unwrap(); a.push_tag(tag).unwrap();
        let block = bytes(&vec![0; MAX_ANNOTATION_BYTES - 6]);
        a.push_side(SideData { kind: SideDataKind::CodecConfiguration, data: block }).unwrap();
        assert_eq!(a.push_side(SideData { kind: SideDataKind::SkipSamples, data: bytes(b"x") }).unwrap_err().kind,ErrorKind::ResourceLimit);
        let p = Packet::new(StreamId(0), Epoch(0), bytes(b""), PacketHeader::default(), a).unwrap();
        assert_eq!(p.metadata().len(),2); assert_eq!(p.metadata()[1].key.as_slice(), &[0xff]);
        assert_eq!(p.metadata()[0].value.as_slice(), &[0,0x80]); assert_eq!(p.side_data().len(),1);
    }
    #[test]
    fn exact_header_rescale_preserves_payload_and_ordered_annotations() {
        let base=TimeBase::new(1,25).unwrap();
        let fine=TimeBase::new(1,1000).unwrap();
        let h=PacketHeader { pts:Some(Timestamp::new(-1,base)), dts:Some(Timestamp::new(15,fine)),
            duration:Some(Timestamp::new(0,base)),position:Some(0),
            flags:PacketFlags{key:true,corrupt:true,discard:false} };
        let mut a=PacketAnnotations::default();
        for v in [2,1] { a.push_tag(MetadataEntry {namespace:*b"test",key:bytes(b"x"), value:bytes(&[v])}).unwrap(); }
        a.push_side(SideData{kind:SideDataKind::Opaque{namespace:*b"test",type_id:3},data:bytes(b"raw")}).unwrap();
        let mut p=Packet::new(StreamId(4),Epoch(2),bytes(&[0x8e,0]),h,a).unwrap();
        let pointers=(p.payload().as_slice().as_ptr(),p.metadata().as_ptr(),p.side_data().as_ptr());
        p.rescale_timing_exact(fine).unwrap();
        assert_eq!((p.pts(),p.dts(),p.duration()),(Some(Timestamp::new(-40,fine)),h.dts,Some(Timestamp::new(0,fine))));
        assert_eq!((p.stream(),p.epoch(),p.flags(),p.position()),(StreamId(4),Epoch(2),h.flags,h.position));
        assert_eq!(pointers,(p.payload().as_slice().as_ptr(),p.metadata().as_ptr(),p.side_data().as_ptr()));
        assert_eq!((p.metadata()[0].value.as_slice()[0],p.metadata()[1].value.as_slice()[0]),(2,1));
    }
    #[test]
    fn late_fraction_and_overflow_never_partially_commit() {
        let b=TimeBase::new(1,2).unwrap();
        let target=TimeBase::new(1,1).unwrap();
        let init=PacketHeader {pts:Some(Timestamp::new(2,b)),dts:Some(Timestamp::new(-2,b)), ..Default::default()};
        for (duration,kind) in [(Timestamp::new(1,b),ErrorKind::Unsupported),
            (Timestamp::new(i64::MAX,TimeBase::new(2,1).unwrap()),ErrorKind::Overflow)] {
            let mut p=packet(PacketHeader{duration:Some(duration),..init}).unwrap();
            assert_eq!(p.rescale_timing_exact(target).unwrap_err().kind,kind);
            assert_eq!((p.pts(),p.dts(),p.duration()),(init.pts,init.dts,Some(duration)));
        }
        let mut p=packet(PacketHeader{dts:Some(Timestamp::new(-1,b)),..init}).unwrap();
        assert_eq!(p.rescale_timing_exact(target).unwrap_err().kind,ErrorKind::Unsupported);
        assert_eq!(p.pts(),init.pts);
    }
    #[test]
    fn rescale_unknown_fields_never_materializes_times_and_accepts_i64_min() {
        let max=TimeBase::new(u32::MAX,u32::MAX-1).unwrap();
        let mut p=packet(PacketHeader{dts:Some(Timestamp::new(i64::MIN,max)), ..Default::default()}).unwrap();
        p.rescale_timing_exact(max).unwrap();
        assert_eq!((p.pts(),p.dts(),p.duration()),(None,Some(Timestamp::new(i64::MIN,max)),None));
    }

}
