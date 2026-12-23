//! MPEG-2 video subset of the `dump_extra` packet filter. Fixed sequence
//! header + sequence extension only (Main Profile, Main Level, 4:2:0, no
//! custom matrices); this is header framing, not a picture syntax validator.
//! Demuxer supplies one packet and its key flag. A different leading sequence
//! header or in-band config side datum needs an explicitly re-opened session.
//! Neither packet positions nor timestamps are recomputed by this BSF.
use fm_core::packet::{PacketAnnotations, PacketHeader, SideDataKind};
use fm_core::{BufferPool, Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frequency {
    Keyframes,
    All,
}

fn invalid(s: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, s) }
fn unsupported(s: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, s) }
fn state(s: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidState, s) }

fn validate_extra(extra: &[u8]) -> Result<()> {
    if !extra.starts_with(&[0, 0, 1, 0xb3]) || extra.len() < 12 {
        return Err(invalid("expected MPEG-2 sequence header"));
    }
    // Header's last two flag bits select optional 64-entry quant matrices.
    // Inspect the intra flag first: non-intra flag is at bit 63 only if intra=0.
    if extra[11] & 3 != 0 {
        return Err(unsupported("MPEG-2 custom quant matrices not supported"));
    }
    if extra.len() != 22 || extra[12..16] != [0, 0, 1, 0xb5] || extra[16] >> 4 != 1 {
        return Err(unsupported("expected exactly one MPEG-2 sequence extension"));
    }
    let width = (u16::from(extra[4]) << 4) | u16::from(extra[5] >> 4);
    let height = (u16::from(extra[5] & 15) << 8) | u16::from(extra[6]);
    let bit_rate_base = (u32::from(extra[8]) << 10) | (u32::from(extra[9]) << 2) | u32::from(extra[10] >> 6);
    let vbv_base = (u16::from(extra[10] & 31) << 5) | u16::from(extra[11] >> 3);
    let aspect = extra[7] >> 4;
    let rate = extra[7] & 15;
    if width == 0 || height == 0 || !(1..=4).contains(&aspect) || !(1..=8).contains(&rate)
        || extra[10] & 0x20 == 0 || extra[19] & 1 == 0 || extra[11] & 4 != 0 {
        return Err(invalid("invalid MPEG-2 sequence dimensions, aspect, rate or marker"));
    }
    let bit_rate_extension = (u16::from(extra[18] & 31) << 7) | u16::from(extra[19] >> 1);
    if (bit_rate_base == 0 && bit_rate_extension == 0) || (vbv_base == 0 && extra[20] == 0) {
        return Err(invalid("zero MPEG-2 bit rate or VBV capacity"));
    }
    let profile_level = (extra[16] << 4) | (extra[17] >> 4);
    let chroma_format = (extra[17] >> 1) & 3;
    if profile_level != 0x48 || chroma_format != 1 || extra[17] & 1 != 0 || extra[18] & 0xe0 != 0 {
        return Err(unsupported("requires MPEG-2 Main@Main 4:2:0 and unextended dimensions"));
    }
    Ok(())
}

// Linear walk over start-code units, including slices. Inspect just the
// envelope: no VLC parsing, quantizer interpretation or decoding. A packet
// cannot smuggle a new sequence header/config or a second picture after the
// initial unit. The narrow profile allows one picture coding extension.
fn validate_picture(body: &[u8]) -> Result<()> {
    let mut at = 0;
    let (mut picture, mut extension, mut slice) = (false, false, false);
    while at < body.len() {
        let header = body.get(at..at + 4)
            .filter(|h| h[..3] == [0, 0, 1])
            .ok_or(invalid("truncated or missing MPEG-2 start code"))?;
        let data = at + 4;
        let end = body[data..].windows(3).position(|w| w == [0, 0, 1])
            .map_or(body.len(), |i| data + i);
        let unit = &body[data..end];
        match header[3] {
            0xb8 if at == 0 && unit.len() >= 4 => (),
            0x00 if !picture && unit.len() >= 4 => picture = true,
            0xb5 if picture && !extension && !slice && unit.len() >= 5 && unit[0] >> 4 == 8 => extension = true,
            0xb2 if !slice => (),
            0x01..=0xaf if extension && !unit.is_empty() => slice = true,
            0xb7 if slice && data == body.len() => (),
            0xb3 | 0xb5 => return Err(unsupported("unexpected MPEG-2 sequence or extension")),
            _ => return Err(invalid("unexpected MPEG-2 start-code order or extent")),
        }
        at = end;
    }
    if !slice { return Err(invalid("missing complete MPEG-2 picture framing")); }
    Ok(())
}

pub struct DumpExtra {
    extra: SharedBytes,
    frequency: Frequency,
    budget: MemoryBudget,
    stream: StreamId,
    epoch: Epoch,
    closed: bool,
}
impl DumpExtra {
    pub fn new(extra: &[u8], frequency: Frequency, budget: MemoryBudget, stream: StreamId, epoch: Epoch) -> Result<Self> {
        validate_extra(extra)?;
        Ok(Self { extra: SharedBytes::copy_from_slice(&budget, extra)?, frequency, budget, stream, epoch, closed: false })
    }

    pub fn transform(&mut self, input: &Packet) -> Result<Packet> {
        if self.closed || input.stream() != self.stream || input.epoch() != self.epoch {
            return Err(state("closed MPEG-2 dump_extra or stale stream/epoch"));
        }
        let bytes = input.payload().as_slice();
        if bytes.len() > crate::MAX_CODED_VIDEO_BYTES {
            return Err(MediaError::new(ErrorKind::ResourceLimit, "MPEG-2 packet too large"));
        }
        if input.flags().corrupt || input.flags().discard {
            return Err(unsupported("corrupt/discard MPEG-2 packet"));
        }
        let prefix = self.extra.as_slice();
        let body = bytes.strip_prefix(prefix).unwrap_or(bytes);
        if body.starts_with(&[0, 0, 1, 0xb3]) {
            return Err(unsupported("unmatched or repeated MPEG-2 sequence header"));
        }
        if body.len() < 8 || body[..3] != [0, 0, 1] || !matches!(body[3], 0x00 | 0xb8) {
            return Err(invalid("expected MPEG-2 picture or GOP start"));
        }
        validate_picture(body)?;
        // Codec config may change the meaning of the prefix. Unknown side
        // data can contain byte offsets. Never silently relocate either.
        let mut annotations = PacketAnnotations::default();
        for entry in input.side_data() {
            match entry.kind {
                SideDataKind::DisplayMatrix | SideDataKind::MasteringDisplay | SideDataKind::ContentLight => annotations.push_side(entry.clone())?,
                _ => return Err(unsupported("MPEG-2 BSF cannot certify this packet side data")),
            }
        }
        for tag in input.metadata() { annotations.push_tag(tag.clone())?; }

        let insert = matches!(self.frequency, Frequency::All) || input.flags().key;
        let payload = if !insert || body.len() != bytes.len() {
            input.payload().clone()
        } else {
            let length = prefix.len().checked_add(bytes.len()).filter(|&n| n <= crate::MAX_CODED_VIDEO_BYTES)
                .ok_or(MediaError::new(ErrorKind::ResourceLimit, "prefixed MPEG-2 packet too large"))?;
            // One quota-admitted backing, no second payload-sized staging Vec.
            let pool = BufferPool::new(&self.budget, length, 1)?;
            let mut writer = pool.acquire(length)?;
            let (head, tail) = writer.as_mut_slice().split_at_mut(prefix.len());
            head.copy_from_slice(prefix);
            tail.copy_from_slice(bytes);
            writer.freeze()
        };
        let header = PacketHeader { pts: input.pts(), dts: input.dts(), duration: input.duration(),
            position: input.position(), flags: input.flags() };
        Packet::new(self.stream, self.epoch, payload, header, annotations)
    }

    pub fn finish(&mut self) -> Result<()> {
        if self.closed { return Err(state("MPEG-2 BSF already finished")); }
        self.closed = true;
        Ok(())
    }

    /// Keep the fixed config and start a strictly newer epoch. New sequence
    /// configuration needs a new session, not a guessed in-place mutation.
    pub fn reset(&mut self, epoch: Epoch) -> Result<()> {
        if epoch.0 <= self.epoch.0 { return Err(state("MPEG-2 BSF reset requires newer epoch")); }
        self.epoch = epoch;
        self.closed = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::{TimeBase, Timestamp};
    use fm_core::packet::{MetadataEntry, PacketFlags, SideData};
    const EXTRA: [u8; 22] = [0, 0, 1, 0xb3, 0x02, 0, 0x20, 0x13, 0xff, 0xff, 0xe0, 0x18,
        0, 0, 1, 0xb5, 0x14, 0x8a, 0, 1, 0, 0];
    const PIC: [u8; 22] = [0, 0, 1, 0, 0, 0x57, 0xff, 0xfb,
        0, 0, 1, 0xb5, 0x81, 0x1f, 0xf3, 0x41, 0x80, 0, 0, 1, 1, 0x10];
    fn bytes(data: &[u8]) -> SharedBytes { SharedBytes::copy_from_slice(&MemoryBudget::new(data.len()), data).unwrap() }
    fn sample(raw: &[u8], key: bool, a: PacketAnnotations) -> Packet {
        let clock = TimeBase::new(1, 25).unwrap();
        Packet::new(StreamId(3), Epoch(1), bytes(raw), PacketHeader {
            pts: Some(Timestamp::new(4, clock)), dts: Some(Timestamp::new(-1, clock)),
            duration: Some(Timestamp::new(1, clock)), position: Some(19),
            flags: PacketFlags { key, ..Default::default() } }, a).unwrap()
    }
    fn session(frequency: Frequency, limit: usize) -> DumpExtra {
        DumpExtra::new(&EXTRA, frequency, MemoryBudget::new(limit), StreamId(3), Epoch(1)).unwrap()
    }

    #[test]
    fn both_modes_insert_once_and_preserve_alias_when_unmodified() {
        let with_prefix = [&EXTRA[..], &PIC].concat();
        for key in [false, true] {
            for frequency in [Frequency::Keyframes, Frequency::All] {
                for prefixed in [false, true] {
                    let src = if prefixed { &with_prefix[..] } else { &PIC };
                    let input = sample(src, key, Default::default());
                    let mut b = session(frequency, 100);
                    let out = b.transform(&input).unwrap();
                    let insert = !prefixed && (key || frequency == Frequency::All);
                    assert_eq!(out.payload().as_slice(), if insert { &with_prefix[..] } else { src });
                    assert_eq!(out.payload().as_slice().as_ptr() == input.payload().as_slice().as_ptr(), !insert);
                    assert_eq!(input.payload().as_slice(), src);
                }
            }
        }
    }

    #[test]
    fn preserves_packet_timings_flags_side_data_and_duplicate_tags() {
        let mut a = PacketAnnotations::default();
        for k in [b"alpha", b"alpha"] {
            a.push_tag(MetadataEntry { namespace: *b"test", key: bytes(k), value: bytes(&[0xff]) }).unwrap();
        }
        a.push_side(SideData { kind: SideDataKind::ContentLight, data: bytes(&[0, 0, 0, 1]) }).unwrap();
        let p = sample(&PIC, true, a);
        let q = session(Frequency::All, 100).transform(&p).unwrap();
        assert_eq!((q.pts(),q.dts(),q.duration(),q.flags(),q.position()),(p.pts(),p.dts(),p.duration(),p.flags(),p.position()));
        assert_eq!((q.stream(),q.epoch()),(p.stream(),p.epoch()));
        assert_eq!(q.metadata().len(),2);
        for (x,y) in q.metadata().iter().zip(p.metadata()) {
            assert_eq!(x.namespace,y.namespace);
            assert_eq!(x.key.as_slice().as_ptr(),y.key.as_slice().as_ptr());
            assert_eq!(x.value.as_slice().as_ptr(),y.value.as_slice().as_ptr());
        }
        assert_eq!(q.side_data()[0].kind,SideDataKind::ContentLight);
        assert_eq!(q.side_data()[0].data.as_slice().as_ptr(),p.side_data()[0].data.as_slice().as_ptr());
    }

    #[test]
    fn bounded_failure_and_epoch_transitions() {
        let budget = MemoryBudget::new(EXTRA.len() + EXTRA.len() + PIC.len() - 1);
        let mut b = DumpExtra::new(&EXTRA, Frequency::Keyframes, budget.clone(), StreamId(3), Epoch(1)).unwrap();
        let p = sample(&PIC, true, Default::default());
        assert_eq!(b.transform(&p).unwrap_err().kind, ErrorKind::ResourceLimit);
        assert_eq!(p.payload().as_slice(), &PIC);
        assert_eq!(budget.used(), EXTRA.len());
        let p = sample(&PIC, false, Default::default());
        b.transform(&p).unwrap(); b.finish().unwrap();
        assert!(b.finish().is_err()); assert!(b.transform(&p).is_err());
        assert!(b.reset(Epoch(1)).is_err()); b.reset(Epoch(2)).unwrap(); assert!(b.transform(&p).is_err());
        let fresh = Packet::new(StreamId(3), Epoch(2), bytes(&PIC), Default::default(), Default::default()).unwrap();
        b.transform(&fresh).unwrap();
        drop(b); assert_eq!(budget.used(), 0);
    }

    #[test]
    fn packet_and_alloc_bounds_are_applied_before_insertion() {
        let n = crate::MAX_CODED_VIDEO_BYTES;
        let mut raw = vec![0; n + 1];
        raw[..PIC.len()].copy_from_slice(&PIC);
        let source = bytes(&raw);
        drop(raw);
        let mut b = session(Frequency::All, 100);
        for size in [n, n + 1] {
            let input = Packet::new(StreamId(3), Epoch(1), source.slice(0..size).unwrap(),
                Default::default(), Default::default()).unwrap();
            assert_eq!(b.transform(&input).unwrap_err().kind, ErrorKind::ResourceLimit);
            assert_eq!(input.payload().len(), size);
            assert_eq!(b.budget.used(), EXTRA.len());
        }
    }

    #[test]
    fn refuses_unsupported_config_and_ambiguous_packet_input() {
        for n in 0..EXTRA.len() { assert!(validate_extra(&EXTRA[..n]).is_err()); }
        for (at, mask) in [(0,1),(3,1),(7,0x10),(10,0x20),(11,1),(15,1),(16,0x10),(17,0x04),(19,1)] {
            let mut bad = EXTRA; bad[at] ^= mask;
            assert!(validate_extra(&bad).is_err(),"{at}");
        }
        let mut b = session(Frequency::All, 100);
        for bad in [&[][..], &PIC[..6], &EXTRA, &[0,0,1,1,1,2,3,4], &[0,0,1,0xb3,0,0,0,0]] {
            assert!(b.transform(&sample(bad,true,Default::default())).is_err());
        }
        for suffix in [&EXTRA[..], &EXTRA[12..], &PIC, &[0,0,1,0xb8,0,8,0,0x40], &[0,0,1]] {
            let bad = [&PIC[..],suffix].concat();
            assert!(b.transform(&sample(&bad,true,Default::default())).is_err());
        }
        assert!(b.transform(&sample(&[0,0,1,0xb8,0,8,0,0x40],true,Default::default())).is_err());
        let mut a = PacketAnnotations::default();
        a.push_side(SideData { kind: SideDataKind::CodecConfiguration, data: bytes(&EXTRA) }).unwrap();
        assert!(b.transform(&sample(&PIC,true,a)).is_err());
    }
}
