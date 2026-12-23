//! Cooperative, bounded-scope cancellation. Poll between units of work.
use crate::{ErrorKind, MediaError, Result};
use std::{sync::{Arc, atomic::{AtomicU8, Ordering}}, time::Instant};

/// Root counts as level one. Each token stores at most this many shared handles.
pub const MAX_CANCEL_DEPTH: usize = 8;
const RUNNING: u8 = 0;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum StopReason { Cancelled = 1, DeadlineExceeded = 2 }
impl StopReason {
    fn decode(value:u8) -> Option<Self> {
        match value {1=>Some(Self::Cancelled),2=>Some(Self::DeadlineExceeded),_=>None}
    }
    pub const fn error(self) -> MediaError {
        match self {
            Self::Cancelled=>MediaError::new(ErrorKind::Cancelled,"operation cancelled"),
            Self::DeadlineExceeded=>MediaError::new(ErrorKind::Timeout,"operation deadline exceeded"),
        }
    }
}

/// Read-only observation. Dropping handles does NOT cancel work.
#[derive(Clone, Debug)]
pub struct CancellationToken {
    own: Arc<AtomicU8>,
    ancestors: [Option<Arc<AtomicU8>>; MAX_CANCEL_DEPTH - 1],
    deadline: Option<Instant>,
}
impl CancellationToken {
    pub fn deadline(&self)->Option<Instant> { self.deadline }
    fn latch(&self, cause:StopReason)->StopReason {
        match self.own.compare_exchange(RUNNING,cause as u8,Ordering::AcqRel,Ordering::Acquire) {
            Ok(_) => cause,
            Err(value) => if value == StopReason::DeadlineExceeded as u8 {StopReason::DeadlineExceeded}else{StopReason::Cancelled},
        }
    }
    fn observe_at(&self, now:Instant)->Option<StopReason> {
        if let Some(reason)=StopReason::decode(self.own.load(Ordering::Acquire)) {return Some(reason);}
        for p in self.ancestors.iter().rev().flatten() {
            if let Some(reason)=StopReason::decode(p.load(Ordering::Acquire)) {return Some(self.latch(reason));}
        }
        if self.deadline.is_some_and(|end| now >= end) {return Some(self.latch(StopReason::DeadlineExceeded));}
        None
    }
    pub fn reason(&self)->Option<StopReason> {self.observe_at(Instant::now())}
    pub fn check(&self)->Result<()> {match self.reason(){None=>Ok(()),Some(r)=>Err(r.error())}}
}

#[derive(Debug)]
pub struct CancellationSource { token: CancellationToken }
impl CancellationSource {
    pub fn new(deadline:Option<Instant>)->Self {
        Self {token:CancellationToken{own:Arc::new(AtomicU8::new(RUNNING)),ancestors:std::array::from_fn(|_|None),deadline}}
    }
    pub fn token(&self)->CancellationToken {self.token.clone()}
    pub fn cancel(&self)->StopReason {
        self.token.reason().unwrap_or_else(||self.token.latch(StopReason::Cancelled))
    }
    /// Effective deadline can only shorten. Cost and retained ancestry are bounded by MAX_CANCEL_DEPTH.
    pub fn child(&self, deadline:Option<Instant>)->Result<Self> {
        let mut ancestors=self.token.ancestors.clone();
        let slot=ancestors.iter_mut().find(|p|p.is_none())
            .ok_or(MediaError::new(ErrorKind::ResourceLimit,"maximum cancellation scope depth"))?;
        *slot=Some(Arc::clone(&self.token.own));
        let deadline=match (self.token.deadline,deadline){(Some(a),Some(b))=>Some(a.min(b)),(a,b)=>a.or(b)};
        Ok(Self{token:CancellationToken{own:Arc::new(AtomicU8::new(RUNNING)),ancestors,deadline}})
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Barrier, thread, time::Duration};
    #[test]
    fn cancel_flows_down_only_and_survives_handle_drop() {
        let root=CancellationSource::new(None);
        let branch=root.child(None).unwrap();let sibling=root.child(None).unwrap();
        let leaf=branch.child(None).unwrap().token();
        assert_eq!(branch.cancel(),StopReason::Cancelled);
        drop(branch);
        assert_eq!(leaf.check().unwrap_err().kind,ErrorKind::Cancelled);
        assert!(root.token().check().is_ok() && sibling.token().check().is_ok());
        assert_eq!(root.cancel(),StopReason::Cancelled);
        let late=root.child(None).unwrap().token();
        drop(root);
        assert_eq!(late.reason(),Some(StopReason::Cancelled));
        assert_eq!(sibling.token().reason(),Some(StopReason::Cancelled));
        let idle=CancellationSource::new(None).token();assert_eq!(idle.reason(),None);
    }
    #[test]
    fn deadlines_inherit_shorten_and_latch_at_the_exact_boundary() {
        let start=Instant::now();let early=start+Duration::from_secs(60);let end=early+Duration::from_secs(60);
        let root=CancellationSource::new(Some(end));
        let branch=root.child(Some(early)).unwrap();let grand=branch.child(Some(end)).unwrap().token();
        assert_eq!(root.child(None).unwrap().token().deadline(),Some(end));
        assert_eq!(grand.deadline(),Some(early));assert_eq!(grand.observe_at(start),None);
        assert_eq!(grand.observe_at(early),Some(StopReason::DeadlineExceeded));
        assert_eq!(grand.observe_at(start),Some(StopReason::DeadlineExceeded));
        assert_eq!(grand.check().unwrap_err().kind,ErrorKind::Timeout);
        assert_eq!(root.token().observe_at(early),None);
        assert_eq!(root.token().observe_at(end),Some(StopReason::DeadlineExceeded));
        assert_eq!(root.cancel(),StopReason::DeadlineExceeded);
    }
    #[test]
    fn depth_is_bounded_even_if_sources_above_are_dropped() {
        let mut scope=CancellationSource::new(None);
        for _ in 1..MAX_CANCEL_DEPTH { scope=scope.child(None).unwrap(); }
        assert_eq!(scope.child(None).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert!(scope.token().check().is_ok());
    }
    #[test]
    fn racing_deadline_and_manual_cancel_have_one_sticky_outcome() {
        let end=Instant::now()+Duration::from_secs(3600);
        let source=CancellationSource::new(Some(end));let token=source.token();let barrier=Barrier::new(2);
        let manual=thread::scope(|s| {
            let observer=s.spawn(|| {barrier.wait();token.observe_at(end).unwrap()});
            barrier.wait();let manual=source.cancel();assert_eq!(observer.join().unwrap(),manual);manual
        });
        assert_eq!(source.cancel(),manual);assert_eq!(token.reason(),Some(manual));
    }
}
