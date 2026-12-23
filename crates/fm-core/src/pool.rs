//! Fixed-size host payload pool. Charged bytes = block_len * block_count;
//! allocator overhead, temporary setup allocations and Arc/Vec metadata are excluded.
use crate::buffer::{MemoryBudget, Reservation, SharedBytes};
use crate::{ErrorKind, MediaError, Result};
use std::sync::{Arc, Mutex, Weak};

const MAX_SLOTS: usize = 65_536;
struct Slot { bytes: Vec<u8>, _charge: Reservation, used_once: bool }
/// One coherent snapshot under this pool's free-list mutex. Event counters
/// saturate; reused counts actual second/subsequent checkouts of a given slot.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PoolStats {
    pub idle: usize, pub in_use: usize, pub peak_in_use: usize,
    pub checkouts: usize, pub reused_checkouts: usize,
    pub exhausted: usize, pub oversized: usize,
}
struct FreeList { slots: Vec<Slot>, stats: PoolStats }
struct State { free: Mutex<FreeList>, count: usize, block_len: usize }

/// The pool owns only idle slots. Writers/readers can outlive every pool handle.
#[derive(Clone)]
pub struct BufferPool(Arc<State>);
impl BufferPool {
    pub fn new(budget: &MemoryBudget, block_len: usize, block_count: usize) -> Result<Self> {
        if block_len == 0 || block_count == 0 {
            return Err(MediaError::new(ErrorKind::InvalidData, "pool dimensions must be positive"));
        }
        if block_count > MAX_SLOTS {
            return Err(MediaError::new(ErrorKind::ResourceLimit, "too many pool slots"));
        }
        let total=block_len.checked_mul(block_count).ok_or(MediaError::new(ErrorKind::Overflow,"pool size overflow"))?;
        // Admit all payload bytes before allocating the slot table or any blocks.
        // On any later error the remainder and already assigned slot charges
        // independently roll back, including concurrently shared budgets.
        let mut batch = budget.reserve(total)?;
        let mut free=Vec::new();
        budget.reserve_vec(&mut free, block_count, "cannot allocate pool table")?;
        for _ in 0..block_count {
            let charge=batch.split_off(block_len)?;
            let mut v=Vec::new();
            budget.reserve_vec(&mut v, block_len, "cannot allocate pool block")?;
            v.resize(block_len,0u8);
            free.push(Slot { bytes: v, _charge: charge, used_once:false });
        }
        Ok(Self(Arc::new(State { free: Mutex::new(FreeList { slots:free, stats:PoolStats::default() }), count:block_count, block_len })))
    }
    pub fn block_len(&self) -> usize { self.0.block_len }
    pub fn block_count(&self) -> usize { self.0.count }
    /// A snapshot only; another thread can acquire or return a slot immediately.
    pub fn idle(&self) -> usize { self.stats().idle }
    pub fn stats(&self) -> PoolStats {
        let list=self.0.free.lock().unwrap_or_else(|e| e.into_inner());
        let idle=list.slots.len();
        PoolStats { idle, in_use:self.0.count-idle, ..list.stats }
    }
    /// No waiting for capacity; the short free-list mutex can contend. Returned
    /// visible bytes are always zeroed, including after a previous writer.
    pub fn acquire(&self, len: usize) -> Result<BufferWriter> {
        let slot={
            let mut list=self.0.free.lock().unwrap_or_else(|e| e.into_inner());
            if len>self.block_len() {
                list.stats.oversized=list.stats.oversized.saturating_add(1);
                return Err(MediaError::new(ErrorKind::ResourceLimit,"requested span exceeds pool block"));
            }
            let Some(mut slot)=list.slots.pop() else {
                list.stats.exhausted=list.stats.exhausted.saturating_add(1);
                return Err(MediaError::new(ErrorKind::ResourceLimit,"no idle pool block"));
            };
            list.stats.checkouts=list.stats.checkouts.saturating_add(1);
            if slot.used_once {list.stats.reused_checkouts=list.stats.reused_checkouts.saturating_add(1);}
            slot.used_once=true;
            list.stats.peak_in_use=list.stats.peak_in_use.max(self.0.count-list.slots.len());
            slot
        };
        let mut pooled=PooledBacking { slot: Some(slot), home:Arc::downgrade(&self.0) };
        pooled.slot.as_mut().expect("live slot").bytes[..len].fill(0);
        Ok(BufferWriter { pooled, len })
    }
}

pub(crate) struct PooledBacking { slot: Option<Slot>, home: Weak<State> }
impl PooledBacking {
    pub(crate) fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.slot.as_mut().expect("live slot").bytes
    }
    pub(crate) fn bytes(&self) -> &[u8] { &self.slot.as_ref().expect("live slot").bytes }
}
impl Drop for PooledBacking {
    fn drop(&mut self) {
        if let (Some(slot),Some(home))=(self.slot.take(), self.home.upgrade()) {
            let mut free=home.free.lock().unwrap_or_else(|e| e.into_inner());
            if free.slots.len()<home.count && free.slots.len()<free.slots.capacity() { free.slots.push(slot); }
        }
    }
}

/// Unique writable lease; not Clone. No access to spare bytes outside len.
/// Dropping returns the block; freezing moves it into a read-only SharedBytes.
pub struct BufferWriter { pooled: PooledBacking, len: usize }
impl BufferWriter {
    pub fn len(&self)->usize { self.len }
    pub fn is_empty(&self)->bool { self.len==0 }
    pub fn as_mut_slice(&mut self)->&mut [u8] {
        &mut self.pooled.slot.as_mut().expect("live slot").bytes[..self.len]
    }
    pub fn as_slice(&self)->&[u8] { &self.pooled.bytes()[..self.len] }
    pub fn freeze(self)->SharedBytes { SharedBytes::from_pool(self.pooled,self.len) }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn freeze_no_copy_last_reader_returns_same_slot_zeroed() {
        let b=MemoryBudget::new(8); let p=BufferPool::new(&b,8,1).unwrap();
        assert_eq!((p.block_len(),p.block_count(),b.used()),(8,1,8));
        let mut w=p.acquire(4).unwrap(); w.as_mut_slice().copy_from_slice(b"data");
        let ptr=w.as_slice().as_ptr(); let frozen=w.freeze();
        assert_eq!(frozen.as_slice().as_ptr(),ptr); assert_eq!(frozen.as_slice(),b"data");
        let sub=frozen.slice(1..3).unwrap(); let alias=sub.clone(); drop(frozen);drop(sub);
        assert_eq!(alias.as_slice(),b"at"); assert_eq!(p.idle(),0);
        assert_eq!(p.acquire(1).err().unwrap().kind,ErrorKind::ResourceLimit);
        drop(alias); let next=p.acquire(8).unwrap(); assert_eq!(next.as_slice(),&[0;8]);
        assert_eq!(next.as_slice().as_ptr(),ptr); drop(next);assert_eq!((p.idle(),b.used()),(1,8));
        drop(p);assert_eq!(b.used(),0);
    }
    #[test]
    fn pool_drop_releases_only_idle_blocks_until_frozen_view_dies() {
        let b=MemoryBudget::new(8);let p=BufferPool::new(&b,4,2).unwrap();
        let alias=p.clone();let mut w=p.acquire(3).unwrap();w.as_mut_slice().copy_from_slice(b"abc");
        drop(p);assert_eq!(b.used(),8);drop(alias);assert_eq!(b.used(),4);
        let frozen=w.freeze();assert_eq!(frozen.as_slice(),b"abc");drop(frozen);assert_eq!(b.used(),0);
    }
    #[test]
    fn constructor_rollback_limits_and_empty_writer() {
        let b=MemoryBudget::new(8);let initial=SharedBytes::copy_from_slice(&b,b"123").unwrap();
        assert_eq!(BufferPool::new(&b,4,2).err().unwrap().kind,ErrorKind::ResourceLimit);
        assert_eq!(b.used(),3);drop(initial);
        assert_eq!(BufferPool::new(&b,1,0).err().unwrap().kind,ErrorKind::InvalidData);
        assert_eq!(BufferPool::new(&b,0,1).err().unwrap().kind,ErrorKind::InvalidData);
        assert_eq!(BufferPool::new(&b,usize::MAX,2).err().unwrap().kind,ErrorKind::Overflow);
        let p=BufferPool::new(&b,4,1).unwrap();assert!(p.acquire(5).is_err());assert_eq!(p.idle(),1);
        let w=p.acquire(0).unwrap();assert!(w.is_empty());let e=w.freeze();assert!(e.as_slice().is_empty());
        assert_eq!(p.idle(),0);drop(e);assert_eq!(p.idle(),1);
    }
    #[test]
    fn pool_admission_does_not_consume_partial_quota_on_failure() {
        let b=MemoryBudget::new(8);
        let existing=SharedBytes::copy_from_slice(&b,b"abc").unwrap();
        let before=b.stats();
        assert_eq!(BufferPool::new(&b, 4, 2).err().unwrap().kind, ErrorKind::ResourceLimit);
        let after=b.stats();
        assert_eq!((after.charged,after.peak_charged),(before.charged,before.peak_charged));
        assert_eq!(after.quota_rejections,before.quota_rejections+1);
        assert_eq!(after.allocation_rejections,before.allocation_rejections);
        drop(existing);
        let pool=BufferPool::new(&b,4,2).unwrap();
        let a=pool.acquire(1).unwrap().freeze();
        let c=pool.acquire(0).unwrap().freeze();
        drop(pool); assert_eq!(b.used(),8);
        drop(c); assert_eq!(b.used(),4);
        drop(a); assert_eq!(b.used(),0);
    }
    #[test]
    fn precharged_pool_allocation_error_releases_complete_batch() {
        let b=MemoryBudget::new(usize::MAX);
        // Capacity overflow is deterministic on Rust Vec<u8>, not a real OOM.
        let err=BufferPool::new(&b,usize::MAX,1).err().unwrap();
        assert_eq!(err.kind,ErrorKind::ResourceLimit);
        let stats=b.stats();
        assert_eq!((stats.charged,stats.peak_charged),(0,usize::MAX));
        assert_eq!((stats.quota_rejections,stats.allocation_rejections),(0,1));
    }
    #[test]
    fn return_from_other_thread_and_abandon_writer() {
        let b=MemoryBudget::new(4);let p=BufferPool::new(&b,4,1).unwrap();
        let a=p.clone(); let f=std::thread::spawn(move || {
            let mut w=a.acquire(2).unwrap();w.as_mut_slice().copy_from_slice(b"ok");w.freeze()
        }).join().unwrap();
        assert!(p.acquire(1).is_err());std::thread::spawn(move ||drop(f)).join().unwrap();
        let w=p.acquire(2).unwrap();assert_eq!(w.as_slice(),&[0,0]);drop(w);assert_eq!(p.idle(),1);
    }
}

#[cfg(test)]
mod telemetry_tests {
    use super::*;

    #[test]
    fn stats_count_real_slot_reuse_and_classify_rejections() {
        let b=MemoryBudget::new(8);
        let p=BufferPool::new(&b,4,2).unwrap();
        assert_eq!(p.stats(),PoolStats {idle:2,..PoolStats::default()});
        let a=p.acquire(4).unwrap().freeze();
        let hold=a.clone();drop(a);
        let second=p.acquire(0).unwrap();
        assert!(p.acquire(1).is_err()); assert!(p.acquire(5).is_err());
        drop(hold);
        let again=p.clone().acquire(1).unwrap();
        assert_eq!(p.stats(),PoolStats { idle:0,in_use:2,peak_in_use:2,
            checkouts:3,reused_checkouts:1,exhausted:1,oversized:1 });
        drop(again);drop(second);
        assert_eq!((p.stats().idle,p.stats().in_use,b.stats().charged),(2,0,8));
        assert_eq!(b.stats().quota_rejections,0);
        drop(p);assert_eq!((b.stats().charged,b.stats().peak_charged),(0,8));
        assert!(BufferPool::new(&b,8,2).is_err()); assert_eq!(b.stats().quota_rejections,1);
    }

    #[test]
    fn pool_counters_saturate_without_stopping_checkout() {
        let b=MemoryBudget::new(1);let p=BufferPool::new(&b,1,1).unwrap();
        {
            let mut list=p.0.free.lock().unwrap();
            list.stats.checkouts=usize::MAX;list.stats.reused_checkouts=usize::MAX;
            list.stats.oversized=usize::MAX;list.stats.exhausted=usize::MAX;
        }
        drop(p.acquire(1).unwrap());let w=p.acquire(1).unwrap();
        assert!(p.acquire(2).is_err());assert!(p.acquire(1).is_err());drop(w);
        assert_eq!(p.stats(),PoolStats { idle:1,in_use:0,peak_in_use:1,
            checkouts:usize::MAX,reused_checkouts:usize::MAX,exhausted:usize::MAX,oversized:usize::MAX });
    }

    #[test]
    fn cross_thread_checkout_and_return_preserve_per_pool_counts() {
        let b=MemoryBudget::new(1);let p=BufferPool::new(&b,1,1).unwrap();
        let other=p.clone();
        let w=std::thread::spawn(move || other.acquire(1).unwrap()).join().unwrap();
        assert_eq!(p.stats().in_use,1);
        std::thread::spawn(move || drop(w)).join().unwrap();
        drop(p.acquire(1).unwrap());
        let s=p.stats();assert_eq!((s.checkouts,s.reused_checkouts,s.idle,s.peak_in_use),(2,1,1,1));
    }
}
