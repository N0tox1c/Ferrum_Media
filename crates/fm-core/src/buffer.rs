//! Immutable host bytes. The budget counts requested backing payload bytes, not
//! RSS, allocator rounding, Arc metadata, or input memory owned by the caller.
use crate::{ErrorKind, MediaError, Result};
use std::{fmt, ops::Range, sync::{Arc, atomic::{AtomicUsize, Ordering}}};

#[derive(Debug)]
struct Accounting {
    limit: usize, used: AtomicUsize, peak: AtomicUsize,
    quota_rejections: AtomicUsize, allocation_rejections: AtomicUsize,
}

/// Local payload accounting shared by clones. Concurrent fields are sampled
/// separately; use this snapshot for telemetry, never for admission decisions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BudgetStats {
    pub limit: usize, pub charged: usize, pub peak_charged: usize,
    /// Failed quota admissions (including whole-pool size preflight).
    pub quota_rejections: usize,
    /// Recoverable try_reserve_exact failures on our vectors, including pool
    /// tables; not a count of all process allocations, RSS or global OOMs.
    pub allocation_rejections: usize,
}

fn saturating_event(counter: &AtomicUsize) {
    let _ = counter.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1));
}

/// Clones share a single limit. No waiting or eviction on exhaustion.
#[derive(Clone, Debug)]
pub struct MemoryBudget(Arc<Accounting>);

impl MemoryBudget {
    pub fn new(limit: usize) -> Self {
        Self(Arc::new(Accounting { limit, used: AtomicUsize::new(0),
            peak: AtomicUsize::new(0), quota_rejections: AtomicUsize::new(0),
            allocation_rejections: AtomicUsize::new(0) }))
    }
    pub fn limit(&self) -> usize { self.0.limit }
    pub fn used(&self) -> usize { self.0.used.load(Ordering::Relaxed) }
    pub fn stats(&self) -> BudgetStats {
        let charged = self.used();
        BudgetStats { limit: self.limit(), charged,
            peak_charged: self.0.peak.load(Ordering::Relaxed).max(charged),
            quota_rejections: self.0.quota_rejections.load(Ordering::Relaxed),
            allocation_rejections: self.0.allocation_rejections.load(Ordering::Relaxed) }
    }
    pub(crate) fn quota_rejection(&self, msg: &'static str) -> MediaError {
        saturating_event(&self.0.quota_rejections);
        MediaError::new(ErrorKind::ResourceLimit, msg)
    }
    pub(crate) fn reserve_vec<T>(&self, v: &mut Vec<T>, n: usize, msg: &'static str) -> Result<()> {
        v.try_reserve_exact(n).map_err(|_| {
            saturating_event(&self.0.allocation_rejections);
            MediaError::new(ErrorKind::ResourceLimit, msg)
        })
    }
    pub(crate) fn reserve(&self, n: usize) -> Result<Reservation> {
        let old = self.0.used.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
            old.checked_add(n).filter(|&next| next <= self.limit())
        }).map_err(|_| self.quota_rejection("host payload budget exceeded"))?;
        // old+n is the successful checked CAS value, not a later sample, so
        // short-lived reservations still contribute to the high-water mark.
        self.0.peak.fetch_max(old+n, Ordering::Relaxed);
        Ok(Reservation { budget: self.clone(), n })
    }
}

pub(crate) struct Reservation { budget: MemoryBudget, n: usize }
impl Reservation {
    /// Transfer part of this already-acquired budget charge. No new admission,
    /// peak event, or gap in accounting. Either half can outlive the other.
    pub(crate) fn split_off(&mut self, n: usize) -> Result<Self> {
        let left = self.n.checked_sub(n)
            .ok_or(MediaError::new(ErrorKind::Internal, "split exceeds reserved charge"))?;
        self.n = left;
        Ok(Self { budget: self.budget.clone(), n })
    }
}
impl Drop for Reservation {
    fn drop(&mut self) { self.budget.0.used.fetch_sub(self.n, Ordering::Relaxed); }
}

enum Backing {
    Owned { bytes: Vec<u8>, _charge: Reservation },
    Pooled(crate::pool::PooledBacking),
}
impl Backing {
    fn bytes_mut(&mut self) -> &mut [u8] {
        match self { Self::Owned { bytes, .. } => bytes.as_mut_slice(), Self::Pooled(p) => p.bytes_mut() }
    }
    fn bytes(&self) -> &[u8] {
        match self { Self::Owned { bytes, .. } => bytes, Self::Pooled(p) => p.bytes() }
    }
}

/// A read-only view. Even an empty subview keeps its entire parent backing alive.
#[derive(Clone)]
pub struct SharedBytes { backing: Arc<Backing>, range: Range<usize> }
impl fmt::Debug for SharedBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedBytes").field("range", &self.range)
            .field("backing_len", &self.backing.bytes().len()).finish()
    }
}
impl SharedBytes {
    pub(crate) fn from_pool(p: crate::pool::PooledBacking, len: usize) -> Self {
        debug_assert!(len <= p.bytes().len());
        Self { backing: Arc::new(Backing::Pooled(p)), range: 0..len }
    }
    pub fn copy_from_slice(budget: &MemoryBudget, bytes: &[u8]) -> Result<Self> {
        let n = bytes.len();
        let charge = budget.reserve(n)?;
        let mut owned = Vec::new();
        budget.reserve_vec(&mut owned, n, "cannot allocate host payload")?;
        owned.extend_from_slice(bytes);
        Ok(Self { backing: Arc::new(Backing::Owned { bytes: owned, _charge: charge }), range: 0..n })
    }
    pub fn len(&self) -> usize { self.range.end - self.range.start }
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    pub fn as_slice(&self) -> &[u8] { &self.backing.bytes()[self.range.clone()] }
    /// Mutate only this visible view. A unique owner reuses its backing, even
    /// for a subview. The supplied budget is used ONLY if a copy is necessary;
    /// the routine does not migrate an already unique backing to that budget.
    /// On quota/allocation errors the original view and all aliases are intact.
    pub fn make_mut_in(&mut self, copy_budget: &MemoryBudget) -> Result<&mut [u8]> {
        self.make_unique_with(|visible| Self::copy_from_slice(copy_budget, visible))
    }

    /// Same COW rule, but detach into one precharged pool slot. There is NO
    /// heap fallback on pool exhaustion/oversize. Freeze may allocate Arc metadata.
    /// An already unique backing needs no free slot in the supplied pool.
    pub fn make_mut_in_pool(&mut self, copy_pool: &crate::pool::BufferPool) -> Result<&mut [u8]> {
        self.make_unique_with(|visible| {
            let mut writer=copy_pool.acquire(visible.len())?;
            writer.as_mut_slice().copy_from_slice(visible);
            Ok(writer.freeze())
        })
    }

    fn make_unique_with<F>(&mut self, copy_view: F) -> Result<&mut [u8]>
    where F: FnOnce(&[u8]) -> Result<Self> {
        if Arc::get_mut(&mut self.backing).is_none() {
            let detached = copy_view(self.as_slice())?;
            *self = detached;
        }
        let span=self.range.clone();
        let exclusive=Arc::get_mut(&mut self.backing).ok_or(MediaError::new(
            ErrorKind::Internal, "new or exclusive host backing unexpectedly shared"))?;
        Ok(&mut exclusive.bytes_mut()[span])
    }

    /// Both endpoints are relative to this view, not to the underlying allocation.
    pub fn slice(&self, range: Range<usize>) -> Result<Self> {
        if range.start > range.end || range.end > self.len() {
            return Err(MediaError::new(ErrorKind::InvalidData, "host payload slice out of bounds"));
        }
        let base = self.range.start;
        Ok(Self { backing: Arc::clone(&self.backing), range: (base + range.start)..(base + range.end) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Barrier, thread};

    #[test]
    fn full_charge_lives_until_last_subview() {
        let b = MemoryBudget::new(4);
        let owner = SharedBytes::copy_from_slice(&b, b"abcd").unwrap();
        let clone = owner.clone();
        let view = clone.slice(1..4).unwrap().slice(1..2).unwrap();
        assert_eq!(view.as_slice(), b"c");
        assert_eq!(view.as_slice().as_ptr(), owner.as_slice()[2..3].as_ptr());
        assert_eq!(b.used(), 4);
        drop(owner); drop(clone);
        assert_eq!(b.used(), 4);
        assert_eq!(SharedBytes::copy_from_slice(&b.clone(), b"!").unwrap_err().kind, ErrorKind::ResourceLimit);
        assert_eq!(b.used(), 4);
        drop(view); assert_eq!(b.used(), 0);
        let all = SharedBytes::copy_from_slice(&b, b"1234").unwrap();
        assert_eq!(all.len(), b.limit());
    }

    #[test]
    fn zero_cost_empty_allocation_but_empty_subview_retains_owner() {
        let zero = MemoryBudget::new(0);
        let empty = SharedBytes::copy_from_slice(&zero, &[]).unwrap();
        assert!(empty.is_empty()); assert!(empty.slice(0..0).unwrap().is_empty());
        assert_eq!(zero.used(), 0);
        assert_eq!(SharedBytes::copy_from_slice(&zero, &[1]).unwrap_err().kind, ErrorKind::ResourceLimit);
        let b = MemoryBudget::new(1);
        let owner = SharedBytes::copy_from_slice(&b, b"a").unwrap();
        let end = owner.slice(1..1).unwrap(); drop(owner);
        assert!(end.is_empty()); assert_eq!(b.used(), 1);
        drop(end); assert_eq!(b.used(), 0);
    }

    #[test]
    fn bounds_checked_against_view() {
        let b = MemoryBudget::new(3);
        let part = SharedBytes::copy_from_slice(&b, b"xyz").unwrap().slice(1..2).unwrap();
        for (start, end) in [(0, 2), (1, 0), (0, usize::MAX), (usize::MAX, usize::MAX)] {
            assert_eq!(part.slice(start..end).unwrap_err().kind, ErrorKind::InvalidData);
        }
        assert_eq!(part.as_slice(), b"y");
    }

    #[test]
    fn concurrent_users_cannot_exceed_one_shared_limit() {
        let b = MemoryBudget::new(2);
        let barrier = Arc::new(Barrier::new(4));
        let threads: Vec<_> = (0..4).map(|_| {
            let b=b.clone(); let barrier=barrier.clone();
            thread::spawn(move || {
                let allocation = SharedBytes::copy_from_slice(&b, &[0]);
                barrier.wait(); allocation.is_ok()
            })
        }).collect();
        let accepted = threads.into_iter().map(|t| t.join().unwrap()).filter(|ok| *ok).count();
        assert_eq!(accepted, 2); assert_eq!(b.used(), 0);
    }

    #[test]
    fn checked_arithmetic_and_reservation_rollback() {
        let b = MemoryBudget::new(usize::MAX);
        let hold = b.reserve(usize::MAX).unwrap();
        assert!(b.reserve(1).is_err()); assert_eq!(b.used(), usize::MAX);
        drop(hold); assert_eq!(b.used(), 0);
    }
}

#[cfg(test)]
mod cow_tests {
    use super::*;
    use crate::pool::BufferPool;
    #[test]
    fn unique_owned_subview_preserves_address_and_source_charge() {
        let source=MemoryBudget::new(5); let no_copy=MemoryBudget::new(0);
        let mut view=SharedBytes::copy_from_slice(&source,b"abcde").unwrap().slice(1..4).unwrap();
        let ptr=view.as_slice().as_ptr();
        let bytes=view.make_mut_in(&no_copy).unwrap();assert_eq!(bytes.as_ptr(),ptr);
        assert_eq!(bytes.len(),3);bytes.copy_from_slice(b"XYZ");
        assert_eq!(view.as_slice(),b"XYZ");assert_eq!((source.used(),no_copy.used()),(5,0));
    }
    #[test]
    fn shared_subview_detaches_only_visible_bytes_and_preserves_old_alias() {
        let src=MemoryBudget::new(5);let dst=MemoryBudget::new(3);
        let root=SharedBytes::copy_from_slice(&src,b"abcde").unwrap();
        let mut view=root.slice(1..4).unwrap();let ptr=view.as_slice().as_ptr();
        let writable=view.make_mut_in(&dst).unwrap();assert_ne!(writable.as_ptr(),ptr);
        writable.copy_from_slice(b"XYZ");assert_eq!(root.as_slice(),b"abcde");
        assert_eq!(view.as_slice(),b"XYZ");assert_eq!((src.used(),dst.used()),(5,3));
        drop(root);assert_eq!(src.used(),0);drop(view);assert_eq!(dst.used(),0);
    }
    #[test]
    fn quota_failure_leaves_pointer_range_alias_and_charges_intact() {
        let src=MemoryBudget::new(4);let root=SharedBytes::copy_from_slice(&src,b"abcd").unwrap();
        let mut view=root.slice(2..4).unwrap();let ptr=view.as_slice().as_ptr();
        assert_eq!(view.make_mut_in(&src).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!(view.as_slice().as_ptr(),ptr);assert_eq!(view.as_slice(),b"cd");
        assert_eq!(root.as_slice(),b"abcd");assert_eq!(src.used(),4);
        drop(root);view.make_mut_in(&src).unwrap()[0]=b'!';assert_eq!(view.as_slice(),b"!d");
    }
    #[test]
    fn pooled_unique_then_aliased_exhaustion_then_successful_detach() {
        let budget=MemoryBudget::new(8);let p=BufferPool::new(&budget,4,1).unwrap();
        let mut w=p.acquire(4).unwrap();w.as_mut_slice().copy_from_slice(b"abcd");
        let mut v=w.freeze().slice(1..3).unwrap();let pointer=v.as_slice().as_ptr();
        let q=v.make_mut_in_pool(&p).unwrap();assert_eq!(q.as_ptr(),pointer);q[0]=b'B';
        let alias=v.clone();assert_eq!(p.idle(),0);
        assert_eq!(v.make_mut_in_pool(&p).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!(v.as_slice().as_ptr(),pointer);assert_eq!(alias.as_slice(),b"Bc");
        let dst=BufferPool::new(&budget,4,1).unwrap();
        let s=v.make_mut_in_pool(&dst).unwrap();assert_ne!(s.as_ptr(),pointer);s[1]=b'C';
        assert_eq!(v.as_slice(),b"BC");assert_eq!(alias.as_slice(),b"Bc");
        assert_eq!((p.idle(),dst.idle()),(0,0));drop(alias);drop(v);
        assert_eq!((p.idle(),dst.idle()),(1,1));assert_eq!(budget.used(),8);
    }
    #[test]
    fn oversize_pool_and_empty_detachment() {
        let budget=MemoryBudget::new(4);let root=SharedBytes::copy_from_slice(&budget,b"abc").unwrap();
        let tiny=BufferPool::new(&budget,1,1).unwrap();let mut two=root.slice(0..2).unwrap();
        assert_eq!(two.make_mut_in_pool(&tiny).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!(tiny.idle(),1);assert_eq!(two.as_slice(),b"ab");
        let mut empty=root.slice(1..1).unwrap();let zero=MemoryBudget::new(0);
        assert!(empty.make_mut_in(&zero).unwrap().is_empty());assert_eq!(zero.used(),0);
        assert_eq!(root.as_slice(),b"abc");
    }
}

#[cfg(test)]
mod telemetry_tests {
    use super::*;
    use std::{sync::Barrier, thread};

    #[test]
    fn charged_peak_survives_release_and_rejections_are_classified() {
        let b=MemoryBudget::new(4);
        let empty=b.stats();
        assert_eq!((empty.charged,empty.peak_charged,empty.quota_rejections),(0,0,0));
        let v=SharedBytes::copy_from_slice(&b,b"abcd").unwrap();
        let other=b.clone();
        let alias=v.slice(1..2).unwrap();
        assert!(SharedBytes::copy_from_slice(&other,b"!").is_err());
        assert_eq!(other.stats().peak_charged,4);
        drop(v); assert_eq!(b.stats().charged,4); drop(alias);
        let mut bytes=Vec::<u8>::new();
        // Capacity overflow is a deterministic recoverable allocator rejection,
        // not an attempt to induce machine-wide OOM.
        assert!(b.reserve_vec(&mut bytes,usize::MAX,"test vector capacity").is_err());
        assert_eq!(b.stats(),BudgetStats {limit:4,charged:0,peak_charged:4,
            quota_rejections:1,allocation_rejections:1});
    }

    #[test]
    fn concurrent_charges_record_true_high_water_mark_after_return() {
        let b=MemoryBudget::new(4);
        let barrier=Arc::new(Barrier::new(4));
        let mut tasks=Vec::new();
        for _ in 0..4 {
            let b=b.clone();let barrier=barrier.clone();
            tasks.push(thread::spawn(move || {
                let v=SharedBytes::copy_from_slice(&b,&[0]).unwrap();
                barrier.wait();
                drop(v);
            }));
        }
        for t in tasks {t.join().unwrap();}
        assert_eq!((b.stats().charged,b.stats().peak_charged,b.stats().quota_rejections),(0,4,0));
    }

    #[test]
    fn rejection_counter_saturates_without_changing_quota() {
        let b=MemoryBudget::new(0);
        b.0.quota_rejections.store(usize::MAX-1,Ordering::Relaxed);
        for _ in 0..3 { assert!(b.reserve(1).is_err()); }
        let s=b.stats();
        assert_eq!((s.quota_rejections,s.charged,s.peak_charged),(usize::MAX,0,0));
        assert!(b.reserve(0).is_ok());
    }
}
