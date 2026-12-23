//! Explicit, per-node accounting for resource events reported by the owning
//! operation. Not automatic allocator/device interception or process RSS.
use crate::{Epoch, ErrorKind, MediaError, NodeId, PoolStats, Result};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EventTotals {
    pub events: u64,
    pub bytes: u64,
}
impl EventTotals {
    fn record(&self, bytes: u64) -> Result<Self> {
        let overflow = || MediaError::new(ErrorKind::Overflow, "resource telemetry counter overflow");
        Ok(Self {
            events: self.events.checked_add(1).ok_or_else(overflow)?,
            bytes: self.bytes.checked_add(bytes).ok_or_else(overflow)?,
        })
    }
}

/// Transfer domains are logical; the adapter reports the completed operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceEvent {
    PayloadAllocation { bytes: u64 },
    HostCopy { bytes: u64 },
    Upload { bytes: u64 },
    Download { bytes: u64 },
    DeviceCopy { bytes: u64 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NodeResourceSnapshot {
    pub node: NodeId,
    pub epoch: Epoch,
    pub allocations: EventTotals,
    pub host_copies: EventTotals,
    pub uploads: EventTotals,
    pub downloads: EventTotals,
    pub device_copies: EventTotals,
    /// Latest caller-supplied pool snapshot, not an aggregate or exclusive charge.
    pub pool: Option<PoolStats>,
}

/// The node owner reports successful operations once. No inference from
/// cloning a handle or allocation size, no implicit counter reset.
#[derive(Debug)]
pub struct NodeResourceTelemetry {
    snapshot: NodeResourceSnapshot,
}
impl NodeResourceTelemetry {
    pub fn new(node: NodeId, epoch: Epoch) -> Self {
        Self { snapshot: NodeResourceSnapshot {
            node, epoch, allocations: Default::default(), host_copies: Default::default(),
            uploads: Default::default(), downloads: Default::default(),
            device_copies: Default::default(), pool: None,
        }}
    }
    fn check(&self, epoch: Epoch) -> Result<()> {
        if epoch != self.snapshot.epoch {
            return Err(MediaError::new(ErrorKind::InvalidState, "stale resource telemetry epoch"));
        }
        Ok(())
    }
    pub fn record(&mut self, epoch: Epoch, event: ResourceEvent) -> Result<()> {
        self.check(epoch)?;
        let (counter, bytes) = match event {
            ResourceEvent::PayloadAllocation { bytes } => (&mut self.snapshot.allocations, bytes),
            ResourceEvent::HostCopy { bytes } => (&mut self.snapshot.host_copies, bytes),
            ResourceEvent::Upload { bytes } => (&mut self.snapshot.uploads, bytes),
            ResourceEvent::Download { bytes } => (&mut self.snapshot.downloads, bytes),
            ResourceEvent::DeviceCopy { bytes } => (&mut self.snapshot.device_copies, bytes),
        };
        *counter = counter.record(bytes)?;
        Ok(())
    }
    pub fn observe_pool(&mut self, epoch: Epoch, snapshot: PoolStats) -> Result<()> {
        self.check(epoch)?;
        self.snapshot.pool = Some(snapshot);
        Ok(())
    }
    pub fn snapshot(&self) -> NodeResourceSnapshot { self.snapshot }
    /// Rollover gives the caller the finalized prior snapshot for reporting.
    pub fn reset(&mut self, epoch: Epoch) -> Result<NodeResourceSnapshot> {
        if epoch <= self.snapshot.epoch {
            return Err(MediaError::new(ErrorKind::InvalidState, "telemetry reset needs newer epoch"));
        }
        let prior = self.snapshot;
        *self = Self::new(prior.node, epoch);
        Ok(prior)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BufferPool, MemoryBudget};

    #[test]
    fn separate_categories_pool_and_epochs() {
        let mut t = NodeResourceTelemetry::new(NodeId(8), Epoch(1));
        let pool = BufferPool::new(&MemoryBudget::new(8), 4, 2).unwrap();
        let writer = pool.acquire(4).unwrap();
        t.observe_pool(Epoch(1), pool.stats()).unwrap();
        t.record(Epoch(1), ResourceEvent::PayloadAllocation { bytes: 8 }).unwrap();
        t.record(Epoch(1), ResourceEvent::HostCopy { bytes: 4 }).unwrap();
        t.record(Epoch(1), ResourceEvent::HostCopy { bytes: 2 }).unwrap();
        t.record(Epoch(1), ResourceEvent::Upload { bytes: 6 }).unwrap();
        t.record(Epoch(1), ResourceEvent::Download { bytes: 3 }).unwrap();
        t.record(Epoch(1), ResourceEvent::DeviceCopy { bytes: 5 }).unwrap();
        let s = t.snapshot();
        assert_eq!(s.host_copies, EventTotals { events: 2, bytes: 6 });
        assert_eq!((s.allocations.bytes,s.uploads.bytes,s.downloads.bytes,s.device_copies.bytes),(8,6,3,5));
        assert_eq!(s.pool.unwrap().in_use,1);
        assert!(t.reset(Epoch(1)).is_err());
        assert_eq!(t.reset(Epoch(2)).unwrap(),s);
        assert_eq!(t.snapshot().pool,None);
        assert_eq!(t.snapshot().host_copies,EventTotals::default());
        assert!(t.observe_pool(Epoch(1),pool.stats()).is_err());
        assert!(t.record(Epoch(1),ResourceEvent::HostCopy{bytes:1}).is_err());
        drop(writer);
    }

    #[test]
    fn overflow_preserves_prior_snapshot() {
        let mut t=NodeResourceTelemetry::new(NodeId(0),Epoch(0));
        t.record(Epoch(0),ResourceEvent::HostCopy{bytes:u64::MAX}).unwrap();
        let before=t.snapshot();
        assert_eq!(t.record(Epoch(0),ResourceEvent::HostCopy{bytes:1}).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(t.snapshot(),before);
        // Explicit zero-byte events remain countable.
        t.record(Epoch(0),ResourceEvent::HostCopy{bytes:0}).unwrap();
        assert_eq!(t.snapshot().host_copies,EventTotals{events:2,bytes:u64::MAX});
    }
}
