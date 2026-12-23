//! Single-owner FIFO of immutable packets; no scheduler, I/O or codec behavior.
//! Byte quotas count the *visible* payload, side-data bytes and tag key/value
//! bytes for each entry independently, not retained backing/RSS or namespace
//! and descriptor storage. Payload allocation is governed by its own budget.
use std::collections::VecDeque;
use crate::{Epoch, ErrorKind, MediaError, Packet, Result, StreamId};
use crate::codec::{PushError, PushOutcome, PushResult};

pub const MAX_PACKET_SLOTS: usize = 4096;

fn visible(packet: &Packet) -> Option<usize> {
    let n = packet.side_data().iter().try_fold(packet.payload().len(), |s, e| s.checked_add(e.data.len()))?;
    packet.metadata().iter().try_fold(n, |s, e| s.checked_add(e.key.len())?.checked_add(e.value.len()))
}

#[derive(Debug)]
pub struct PacketQueue {
    stream: StreamId,
    epoch: Epoch,
    slots: usize,
    byte_limit: usize,
    used: usize,
    closed: bool,
    items: VecDeque<(Packet, usize)>,
}

impl PacketQueue {
    /// Reserve bounded descriptor storage once. A zero-byte budget admits
    /// only zero-visible-byte packets, still subject to the packet-count limit.
    pub fn new(stream: StreamId, epoch: Epoch, max_packets: usize, max_bytes: usize) -> Result<Self> {
        if max_packets == 0 {
            return Err(MediaError::new(ErrorKind::InvalidData, "packet queue requires a positive slot count"));
        }
        if max_packets > MAX_PACKET_SLOTS {
            return Err(MediaError::new(ErrorKind::ResourceLimit, "packet queue slot cap exceeded"));
        }
        let mut items = VecDeque::new();
        items.try_reserve_exact(max_packets)
             .map_err(|_| MediaError::new(ErrorKind::ResourceLimit, "cannot reserve packet queue slots"))?;
        Ok(Self { stream, epoch, slots: max_packets, byte_limit: max_bytes, used: 0, closed: false, items })
    }
    pub fn stream(&self) -> StreamId { self.stream }
    pub fn epoch(&self) -> Epoch { self.epoch }
    pub fn len(&self) -> usize { self.items.len() }
    pub fn is_empty(&self) -> bool { self.items.is_empty() }
    pub fn visible_bytes(&self) -> usize { self.used }
    pub fn is_closed(&self) -> bool { self.closed }
    pub fn is_drained(&self) -> bool { self.closed && self.is_empty() }

    /// Accepted transfers ownership. NeedOutput is transient; oversize, wrong
    /// origin and closed queues return errors with the original packet intact.
    pub fn push(&mut self, packet: Packet) -> PushResult<Packet> {
        let reject = |input, kind, message| PushError { error: MediaError::new(kind, message), input };
        if self.closed || packet.epoch() != self.epoch || packet.stream() != self.stream {
            return Err(reject(packet, ErrorKind::InvalidState, "closed packet queue or incorrect origin"));
        }
        let Some(n) = visible(&packet) else {
            return Err(reject(packet, ErrorKind::Overflow, "packet visible size overflow"));
        };
        if n > self.byte_limit {
            return Err(reject(packet, ErrorKind::ResourceLimit, "packet exceeds entire queue byte limit"));
        }
        if self.len() >= self.slots || n > self.byte_limit - self.used {
            return Ok(PushOutcome::NeedOutput(packet));
        }
        self.items.push_back((packet, n));
        self.used += n;
        Ok(PushOutcome::Accepted)
    }

    /// None means no packet is currently held, not a codec EOF signal.
    pub fn pop(&mut self) -> Option<Packet> {
        let (packet, n) = self.items.pop_front()?;
        self.used -= n;
        Some(packet)
    }

    /// Seal ingress; all previously accepted packets remain available in order.
    pub fn close(&mut self) -> Result<()> {
        if self.closed { return Err(MediaError::new(ErrorKind::InvalidState, "packet queue already closed")); }
        self.closed = true;
        Ok(())
    }

    /// Reopen empty storage in a newer epoch. No implicit eviction, including
    /// on reset. To discard, pop/drop explicitly or drop the entire owner.
    pub fn reset(&mut self, epoch: Epoch) -> Result<()> {
        if epoch <= self.epoch || !self.is_empty() {
            return Err(MediaError::new(ErrorKind::InvalidState, "packet queue reset requires empty storage and newer epoch"));
        }
        self.epoch = epoch;
        self.closed = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemoryBudget, SharedBytes};
    use crate::packet::{MetadataEntry, PacketAnnotations, PacketHeader, SideData, SideDataKind};

    fn bytes(b: &[u8]) -> SharedBytes { SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()), b).unwrap() }
    fn pkt(stream: u32, epoch: u64, pos: u64, raw: SharedBytes, ann: PacketAnnotations) -> Packet {
        Packet::new(StreamId(stream), Epoch(epoch), raw, PacketHeader { position: Some(pos), ..Default::default() }, ann).unwrap()
    }
    fn p(pos: u64, raw: &[u8]) -> Packet { pkt(2, 1, pos, bytes(raw), Default::default()) }

    #[test]
    fn fifo_and_transient_pressure_return_the_original_input() {
        let mut q = PacketQueue::new(StreamId(2), Epoch(1), 2, 4).unwrap();
        assert!(matches!(q.push(p(17, &[1,2,3])).unwrap(), PushOutcome::Accepted));
        let next = p(3, &[4,5]); let ptr = next.payload().as_slice().as_ptr();
        let PushOutcome::NeedOutput(next) = q.push(next).unwrap() else { panic!("no byte pressure"); };
        assert_eq!(next.payload().as_slice().as_ptr(), ptr);
        assert_eq!((q.len(), q.visible_bytes()), (1, 3));
        assert_eq!(q.pop().unwrap().position(), Some(17));
        assert!(matches!(q.push(next).unwrap(), PushOutcome::Accepted));
        assert!(matches!(q.push(p(2, &[6])).unwrap(), PushOutcome::Accepted));
        assert!(matches!(q.push(p(0, &[])).unwrap(), PushOutcome::NeedOutput(_)));
        assert_eq!(q.pop().unwrap().position(), Some(3));
        assert_eq!(q.pop().unwrap().position(), Some(2));
        assert!(q.pop().is_none()); assert!(!q.is_drained());
    }

    #[test]
    fn charges_each_annotation_occurrence_and_rejects_permanent_oversize() {
        let raw = bytes(&[1,2]);
        let mut ann = PacketAnnotations::default();
        for _ in 0..2 {
            ann.push_tag(MetadataEntry { namespace: *b"test", key: raw.clone(), value: raw.clone() }).unwrap();
        }
        ann.push_side(SideData { kind: SideDataKind::SkipSamples, data: raw.clone() }).unwrap();
        let packet = pkt(2, 1, 0, raw.clone(), ann);
        let mut small = PacketQueue::new(StreamId(2), Epoch(1), 1, 11).unwrap();
        let e = small.push(packet).unwrap_err();
        assert_eq!(e.error.kind, ErrorKind::ResourceLimit);
        assert_eq!(e.input.payload().as_slice().as_ptr(), raw.as_slice().as_ptr());
        let mut q = PacketQueue::new(StreamId(2), Epoch(1), 1, 12).unwrap();
        assert!(matches!(q.push(e.input).unwrap(), PushOutcome::Accepted));
        assert_eq!(q.visible_bytes(), 12);
        assert!(q.pop().is_some()); assert_eq!(q.visible_bytes(), 0);
    }

    #[test]
    fn close_drains_and_reset_never_discards_or_accepts_a_stale_epoch() {
        let mut q = PacketQueue::new(StreamId(2), Epoch(1), 1, 0).unwrap();
        assert!(matches!(q.push(p(0, &[])).unwrap(), PushOutcome::Accepted));
        q.close().unwrap(); assert!(!q.is_drained()); assert!(q.close().is_err());
        assert_eq!(q.push(p(2,&[])).unwrap_err().input.position(), Some(2));
        assert!(q.reset(Epoch(2)).is_err());
        assert_eq!(q.pop().unwrap().position(), Some(0)); assert!(q.is_drained());
        assert!(q.reset(Epoch(1)).is_err()); assert!(q.is_closed());
        q.reset(Epoch(2)).unwrap(); assert!(!q.is_closed());
        assert_eq!(q.push(p(3,&[])).unwrap_err().error.kind,ErrorKind::InvalidState);
        assert!(q.push(pkt(3,2,1,bytes(&[]),Default::default())).is_err());
        assert!(matches!(q.push(pkt(2,2,2,bytes(&[]),Default::default())).unwrap(),PushOutcome::Accepted));
    }

    #[test]
    fn refuses_excessive_or_empty_slot_reservations() {
        assert_eq!(PacketQueue::new(StreamId(0),Epoch(0),usize::MAX,0).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!(PacketQueue::new(StreamId(0),Epoch(0),0,usize::MAX).unwrap_err().kind,ErrorKind::InvalidData);
    }
}
