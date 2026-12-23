//! Hardware ownership SPI only. A trusted provider supplies real completion;
//! no device is opened, read, mapped or synchronized by this module.
//!
//! # Runtime shutdown contract
//! A backend using this ledger must keep an independent retirement executor
//! alive on a provider-valid thread *before* admitting work. That executor owns
//! the recovery handle outside session/controller lifetime. Seal submissions,
//! recover any handed-off queue, and poll until all host leases disappear and
//! the provider attests terminal quiescence. Only a successful `try_finish`
//! acknowledges shutdown; an empty recovery mailbox does not. After device
//! loss, numeric fence progress, timeout, or dropping handles is not proof.
//!
//! If both controller and recovery handle are destroyed with tracked tokens,
//! in either order, there is no remaining retirement executor. No safe generic
//! destructor can recover an owner-thread-only backend or infer completion.
//! The last-resort path keeps the owner, tokens, and their charges for process
//! lifetime. A backend unable to guarantee that shutdown contract must not
//! enable hardware operation via this ledger. A real adapter still has to
//! demonstrate shutdown, device loss, and reader/fence ordering on its device.
use crate::{ErrorKind, MediaError, Result};
use crate::buffer::{MemoryBudget, Reservation};
use crate::video_meta::VideoPresentation;
use std::sync::{Arc, Weak};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FenceObservation { Pending, CompletedThrough(u64), DeviceLost, Quiesced }

/// One owner instance, one non-resetting timeline/epoch. Token must own the
/// resource (not merely name it). Quiesced means terminal: submission sealed and
/// all work possibly touching any issued token is known finished or impossible.
/// Loss, reset, offline or timeout is NOT evidence of quiescence. observe() is a
/// nonblocking query; the core cannot verify the honesty of an adapter.
pub trait HardwareOwner: 'static {
    type Token: 'static;
    fn owns(&self, token: &Self::Token) -> bool;
    fn observe(&self) -> Result<FenceObservation>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueuePhase { Open, Closing, Quarantined, Quiesced }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetirementReport { pub phase: QueuePhase, pub retired: usize, pub pending: usize }

/// Opaque shareable read lease. No driver resource, pointer, CPU mapping, mutable
/// access or submission API is exposed. Holding any clone prevents retirement.
#[derive(Clone, Debug)]
pub struct HardwareFrameLease { life: Arc<()>, fence: u64 }
impl HardwareFrameLease {
    pub fn retire_after(&self) -> u64 { self.fence }
    pub fn same_frame(&self, other:&Self) -> bool { Arc::ptr_eq(&self.life,&other.life) }
}

/// Declared logical video geometry and timing tied to an opaque retirement
/// lease. Format describes the image, never physical texture storage, host
/// addressability, transfer support or the veracity of a provider declaration.
/// The media epoch is separate from the owner's non-resetting fence timeline.
#[derive(Clone, Debug)]
pub struct HardwareVideoFrame {
    stream: crate::StreamId,
    epoch: crate::Epoch,
    pts: Option<crate::Timestamp>,
    desc: crate::frame::VideoDesc,
    lease: HardwareFrameLease,
    annotations: crate::frame::FrameAnnotations,
    presentation: Option<VideoPresentation>,
}
impl HardwareVideoFrame {
    pub fn new(stream: crate::StreamId, epoch: crate::Epoch, pts: Option<crate::Timestamp>,
               desc: crate::frame::VideoDesc, lease: &HardwareFrameLease,
               annotations: crate::frame::FrameAnnotations) -> Result<Self> {
        desc.validate_geometry()?;
        // There is no host backing span to bound this untrusted declaration.
        // Apply existing draft descriptor intake limits, not GPU capacity claims.
        let w = desc.width as u128;
        let h = desc.height as u128;
        let max_dim = u128::from(crate::params::MAX_DIMENSION);
        if w > max_dim || h > max_dim || w*h > u128::from(crate::params::MAX_PIXELS) {
            return Err(MediaError::new(ErrorKind::ResourceLimit, "hardware video geometry exceeds intake limit"));
        }
        Ok(Self { stream, epoch, pts, desc, lease: lease.clone(), annotations, presentation:None })
    }
    pub fn with_presentation(mut self,p:VideoPresentation)->Result<Self> {
        p.validate_for(self.desc.format)?;
        self.presentation=Some(p);
        Ok(self)
    }
    pub fn presentation(&self)->Option<&VideoPresentation> { self.presentation.as_ref() }
    pub fn stream(&self) -> crate::StreamId { self.stream }
    pub fn epoch(&self) -> crate::Epoch { self.epoch }
    pub fn pts(&self) -> Option<crate::Timestamp> { self.pts }
    pub fn desc(&self) -> &crate::frame::VideoDesc { &self.desc }
    pub fn lease(&self) -> &HardwareFrameLease { &self.lease }
    pub fn annotations(&self) -> &crate::frame::FrameAnnotations { &self.annotations }
    pub(crate) fn annotations_mut(&mut self) -> &mut crate::frame::FrameAnnotations { &mut self.annotations }
}

/// Shared ceiling on bytes declared by providers for tracked resources, not RSS,
/// physical VRAM, or a reservation made with a GPU allocator. Distinct from a
/// host allocation budget. Use one instance across all queues in this domain.
#[derive(Clone, Debug)]
pub struct DeclaredDeviceBudget(MemoryBudget);
impl DeclaredDeviceBudget {
    pub fn new(limit:usize)->Self { Self(MemoryBudget::new(limit)) }
    pub fn limit(&self)->usize { self.0.limit() }
    pub fn charged(&self)->usize { self.0.used() }
}
struct Entry<T> { life: Weak<()>, fence:u64, token:T, charge:Option<Reservation> }
#[must_use = "keep the owner and drive explicit shutdown until all readers and fences have cleared"]
pub struct RetirementQueue<O: HardwareOwner> {
    owner:Arc<O>, entries:Vec<Entry<O::Token>>, limit:usize,
    phase:QueuePhase, submitted:Option<u64>, completed:Option<u64>,
    recovery:Option<SyncSender<RetirementQueue<O>>>, budget:Option<DeclaredDeviceBudget>,
}
/// Maintain this handle in a separate supervisor ownership scope.
#[must_use = "keep the recovery handle until all issued resources have been retired"]
pub struct RecoveryHandle<O: HardwareOwner> {
    rx: Receiver<RetirementQueue<O>>,
    tx: SyncSender<RetirementQueue<O>>,
}
impl<O: HardwareOwner> RecoveryHandle<O> {
    /// None is not completion acknowledgement.
    pub fn try_recover(&mut self) -> Option<RetirementQueue<O>> {
        let mut q = self.rx.try_recv().ok()?;
        q.recovery = Some(self.tx.clone());
        Some(q)
    }
}
impl<O: HardwareOwner> RetirementQueue<O> {
    pub fn new_supervised(owner: Arc<O>, limit: usize) -> Result<(Self, RecoveryHandle<O>)> {
        let mut q = Self::new(owner, limit)?;
        let (tx,rx) = sync_channel(1);
        q.recovery = Some(tx.clone());
        Ok((q, RecoveryHandle { rx, tx }))
    }
    /// Supervised across controller abandonment, with a shared provider-declared byte ceiling.
    pub fn new_supervised_budgeted(owner:Arc<O>, limit:usize, budget:&DeclaredDeviceBudget)
        ->Result<(Self,RecoveryHandle<O>)> {
        let (mut queue, handle)=Self::new_supervised(owner,limit)?;
        queue.budget=Some(budget.clone());
        Ok((queue,handle))
    }
    /// Unbudgeted draft constructors cap token count only, not device bytes.
    /// Pending resources cannot be recovered if an unsupervised controller is abandoned.
    pub fn new(owner:Arc<O>, limit:usize) -> Result<Self> {
        if !(1..=65_536).contains(&limit) { return Err(MediaError::new(ErrorKind::ResourceLimit,"invalid retirement queue limit")); }
        let mut entries=Vec::new(); entries.try_reserve_exact(limit)
            .map_err(|_| MediaError::new(ErrorKind::ResourceLimit,"cannot allocate retirement table"))?;
        Ok(Self { owner,entries,limit,phase:QueuePhase::Open,submitted:None,completed:None,recovery:None,budget:None })
    }
    pub fn phase(&self)->QueuePhase { self.phase }
    pub fn pending(&self)->usize { self.entries.len() }
    /// Register BEFORE submission. On rejection returns the unchanged token to
    /// its owner. On success a fence must cover all consumers' GPU access; no
    /// additional work for the token may be enqueued after that fence. The
    /// opaque lease protects host ownership, not arbitrary future GPU work.
    /// Each tracked owner token must have a strictly increasing fence, even before poll.
    /// If one submission owns multiple resources behind the same fence, the adapter
    /// must group them into one owning token (actual provider batch SPI remains open).
    pub fn track_before_submit(&mut self, fence:u64, token:O::Token)
      -> std::result::Result<HardwareFrameLease,(MediaError,O::Token)> {
        self.track(fence, token, None)
    }
    /// Use only with a budgeted queue. The positive declared charge follows
    /// the token through recovery and retirement. No fence is consumed on rejection.
    pub fn track_with_declared_bytes(&mut self, fence:u64, token:O::Token, bytes:usize)
      ->std::result::Result<HardwareFrameLease,(MediaError,O::Token)> {
        self.track(fence, token, Some(bytes))
    }
    fn track(&mut self, fence:u64, token:O::Token, bytes:Option<usize>)
      ->std::result::Result<HardwareFrameLease,(MediaError,O::Token)> {
        let error = if self.phase != QueuePhase::Open { Some((ErrorKind::InvalidState,"retirement queue sealed")) }
          else if self.entries.len()>=self.limit { Some((ErrorKind::ResourceLimit,"retirement table full")) }
          else if !self.owner.owns(&token) { Some((ErrorKind::InvalidData,"wrong device owner")) }
          else if self.submitted.is_some_and(|p|fence<=p) || self.completed.is_some_and(|p|fence<=p) {
              Some((ErrorKind::InvalidData,"stale or regressing retirement fence"))
          } else {None};
        if let Some((kind,msg))=error {return Err((MediaError::new(kind,msg),token));}
        let charge=match (&self.budget,bytes) {
            (None,None)=>None,
            (Some(_),Some(0))=>return Err((MediaError::new(ErrorKind::InvalidData,"declared byte cost must be positive"),token)),
            (Some(b),Some(n))=>match b.0.reserve(n) {Ok(c)=>Some(c),Err(e)=>return Err((e,token))},
            _=>return Err((MediaError::new(ErrorKind::InvalidState,"wrong retirement charge policy"),token)),
        };
        let lease=HardwareFrameLease { life:Arc::new(()), fence };
        self.entries.push(Entry {life:Arc::downgrade(&lease.life),fence,token,charge});
        self.submitted=Some(fence);Ok(lease)
    }
    pub fn begin_shutdown(&mut self) {
        if self.phase==QueuePhase::Open {self.phase=QueuePhase::Closing;}
    }
    /// Query the provider and retire proven-ready tokens here, never in lease
    /// Drop. Backend token destructors execute on this explicit caller thread.
    pub fn poll(&mut self)->Result<RetirementReport> {
        if self.phase!=QueuePhase::Quiesced {
            let obs=match self.owner.observe() {Ok(x)=>x,Err(e)=>{self.phase=QueuePhase::Quarantined;return Err(e)}};
            match obs {
                FenceObservation::Quiesced => self.phase=QueuePhase::Quiesced,
                FenceObservation::DeviceLost => self.phase=QueuePhase::Quarantined,
                FenceObservation::CompletedThrough(n) if self.phase!=QueuePhase::Quarantined => {
                    if self.completed.is_some_and(|p|n<p) {
                        self.phase=QueuePhase::Quarantined;
                        return Err(MediaError::new(ErrorKind::InvalidState,"provider timeline regressed"));
                    }
                    self.completed=Some(n);
                }
                _=>{},
            }
        }
        let mut retired=0;let mut i=0;
        while i<self.entries.len() {
            let e=&self.entries[i];
            let completed=self.phase==QueuePhase::Quiesced || (self.phase!=QueuePhase::Quarantined && self.completed.is_some_and(|p|p>=e.fence));
            if completed && e.life.upgrade().is_none() {
                drop(self.entries.swap_remove(i));retired+=1;
            } else {i+=1;}
        }
        Ok(RetirementReport {phase:self.phase,retired,pending:self.entries.len()})
    }
    /// Failed explicit shutdown preserves ownership and allows another poll.
    pub fn try_finish(self)->std::result::Result<(),Self> {
        if self.phase==QueuePhase::Quiesced && self.entries.is_empty() {Ok(())} else {Err(self)}
    }
}
impl<O: HardwareOwner> Drop for RetirementQueue<O> {
    fn drop(&mut self) {
        if self.entries.is_empty() { return; }
        if let Some(tx)=self.recovery.take() {
            let phase=match self.phase {QueuePhase::Open=>QueuePhase::Closing, other=>other};
            let abandoned=Self { owner: Arc::clone(&self.owner), entries:std::mem::take(&mut self.entries),
                limit:self.limit, phase, submitted:self.submitted, completed:self.completed, recovery:None, budget:self.budget.take() };
            match tx.try_send(abandoned) {
                Ok(())=>{},
                Err(TrySendError::Full(unsent)) | Err(TrySendError::Disconnected(unsent)) => drop(unsent),
            }
            return;
        }
        // Last-resort fail closed: unsupervised or lost supervisor. Deliberate
        // process-lifetime leak is an operational fault, not normal retirement.
        std::mem::forget(Arc::clone(&self.owner));
        for entry in self.entries.drain(..) {
            std::mem::forget(entry.token);
            // Releasing this charge would admit new work against a token
            // deliberately still held after the supervisor or owner was lost.
            std::mem::forget(entry.charge);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell,sync::atomic::{AtomicUsize,Ordering}};
    #[derive(Debug)]
    struct Token {device:u8,dropped:Arc<AtomicUsize>}
    impl Drop for Token {fn drop(&mut self){self.dropped.fetch_add(1,Ordering::SeqCst);}}
    struct Fake { device:u8, next:Cell<FenceObservation> }
    impl HardwareOwner for Fake {
        type Token=Token;
        fn owns(&self,t:&Token)->bool { t.device==self.device }
        fn observe(&self)->Result<FenceObservation>{Ok(self.next.get())}
    }
    fn env(cap:usize)->(Arc<Fake>,Arc<AtomicUsize>,RetirementQueue<Fake>) {
        let owner=Arc::new(Fake {device:1,next:Cell::new(FenceObservation::Pending)});
        let q=RetirementQueue::new(owner.clone(),cap).unwrap();(owner,Arc::new(AtomicUsize::new(0)),q)
    }
    fn token(c:&Arc<AtomicUsize>,device:u8)->Token {Token {device,dropped:c.clone()}}
    #[test]
    fn hardware_frame_preserves_validated_presentation_and_unknowns() {
        use crate::video_meta::{AlphaMode,ContentLight,SampleAspectRatio,Scan};
        let (owner,c,mut q)=env(1);
        let lease=q.track_before_submit(1,token(&c,1)).unwrap();
        let f=HardwareVideoFrame::new(crate::StreamId(0),crate::Epoch(0),None,hardware_desc(),&lease,Default::default()).unwrap();
        assert!(f.presentation().is_none());
        let present=VideoPresentation {sample_aspect:Some(SampleAspectRatio::new(4,3).unwrap()),
            scan:Some(Scan::Interlaced(None)),content_light:Some(ContentLight::new(Some(0),None).unwrap()),
            ..Default::default()};
        let f=f.with_presentation(present).unwrap();
        assert_eq!(f.clone().presentation(),Some(&present));
        let bad=VideoPresentation{alpha:Some(AlphaMode::Straight),..present};
        assert_eq!(f.clone().with_presentation(bad).unwrap_err().kind,ErrorKind::InvalidData);
        drop(f);drop(lease);owner.next.set(FenceObservation::Quiesced);assert_eq!(q.poll().unwrap().retired,1);
    }
    #[test]
    fn declared_byte_quota_is_shared_atomic_and_survives_recovery() {
        let owner=Arc::new(Fake {device:1,next:Cell::new(FenceObservation::Pending)});
        let drops=Arc::new(AtomicUsize::new(0));
        let budget=DeclaredDeviceBudget::new(5);
        let (mut q,mut supervisor)=RetirementQueue::new_supervised_budgeted(owner.clone(),3,&budget).unwrap();
        let owner2=Arc::new(Fake {device:2,next:Cell::new(FenceObservation::Pending)});
        let (mut other,_supervisor2)=RetirementQueue::new_supervised_budgeted(owner2.clone(),1,&budget).unwrap();
        let (e,t)=q.track_before_submit(1,token(&drops,1)).unwrap_err();
        assert_eq!(e.kind,ErrorKind::InvalidState);
        let (e,t)=q.track_with_declared_bytes(1,t,0).unwrap_err();assert_eq!(e.kind,ErrorKind::InvalidData);
        let a=q.track_with_declared_bytes(1,t,4).unwrap();assert_eq!(budget.charged(),4);
        let (e,retry)=other.track_with_declared_bytes(2,token(&drops,2),2).unwrap_err();
        assert_eq!(e.kind,ErrorKind::ResourceLimit);assert_eq!(drops.load(Ordering::SeqCst),0);
        drop(q);let mut q=supervisor.try_recover().unwrap();
        owner.next.set(FenceObservation::DeviceLost);q.poll().unwrap();drop(a);
        owner.next.set(FenceObservation::CompletedThrough(1));assert_eq!(q.poll().unwrap().retired,0);assert_eq!(budget.charged(),4);
        owner.next.set(FenceObservation::Quiesced);assert_eq!(q.poll().unwrap().retired,1);assert_eq!(budget.charged(),0);
        let b=other.track_with_declared_bytes(2,retry,2).unwrap();assert_eq!(budget.charged(),2);
        owner2.next.set(FenceObservation::Quiesced);assert_eq!(other.poll().unwrap().retired,0);
        drop(b);assert_eq!(other.poll().unwrap().retired,1);assert_eq!(budget.charged(),0);
    }
    #[test]
    fn frame_aliases_hold_opaque_token_after_completion_until_last_reader() {
        let (owner,c,mut q)=env(1);
        let lease=q.track_before_submit(1,token(&c,1)).unwrap();
        let pts=crate::Timestamp::new(-1,crate::TimeBase::new(1,25).unwrap());
        let d=hardware_desc();
        let f=HardwareVideoFrame::new(crate::StreamId(2),crate::Epoch(3),Some(pts),d,&lease,Default::default()).unwrap();
        let other=f.clone();
        assert_eq!((f.stream(),f.epoch(),f.pts(),*f.desc()),(crate::StreamId(2),crate::Epoch(3),Some(pts),d));
        assert!(f.lease().same_frame(other.lease()));drop(lease);drop(f);
        owner.next.set(FenceObservation::CompletedThrough(1));assert_eq!(q.poll().unwrap().retired,0);
        drop(other);assert_eq!(q.poll().unwrap().retired,1);assert_eq!(c.load(Ordering::SeqCst),1);
    }
    fn hardware_desc()->crate::frame::VideoDesc {
        use crate::frame::*;
        VideoDesc { width:3,height:5,visible:Rect{x:0,y:0,width:3,height:5},format:PixelFormat::Nv12,
            color:ColorInfo{matrix:Matrix::Unspecified,range:ColorRange::Unspecified,transfer:Transfer::Unspecified,primaries:Primaries::Unspecified} }
    }
    #[test]
    fn hardware_geometry_failure_never_consumes_the_callers_lease() {
        use crate::frame::Rect;
        let (owner,c,mut q)=env(1);let lease=q.track_before_submit(7,token(&c,1)).unwrap();
        let d=hardware_desc();
        let make=|desc| HardwareVideoFrame::new(crate::StreamId(0),crate::Epoch(2),None,desc,&lease,Default::default());
        let mut bad=d;bad.visible.width=0;assert_eq!(make(bad).unwrap_err().kind,ErrorKind::InvalidData);
        bad=d;bad.visible.x=1;assert_eq!(make(bad).unwrap_err().kind,ErrorKind::InvalidData);
        bad=d;bad.visible=Rect{x:usize::MAX,y:0,width:1,height:1};assert_eq!(make(bad).unwrap_err().kind,ErrorKind::Overflow);
        bad=d;bad.width=crate::params::MAX_DIMENSION as usize + 1;assert_eq!(make(bad).unwrap_err().kind,ErrorKind::ResourceLimit);
        bad=d;bad.width=crate::params::MAX_DIMENSION as usize;bad.height=bad.width;
        assert_eq!(make(bad).unwrap_err().kind,ErrorKind::ResourceLimit);
        let valid=make(d).unwrap();assert_eq!(valid.pts(),None);drop(valid);
        owner.next.set(FenceObservation::CompletedThrough(7));assert_eq!(q.poll().unwrap().retired,0);
        drop(lease);assert_eq!(q.poll().unwrap().retired,1);
    }
    #[test]
    fn both_conditions_in_both_orders_with_distinct_fences() {
        let (o,c,mut q)=env(2);
        let a=q.track_before_submit(5,token(&c,1)).unwrap();let alias=a.clone();
        let b=q.track_before_submit(6,token(&c,1)).unwrap();assert!(a.same_frame(&alias));assert!(!a.same_frame(&b));
        assert_eq!(alias.retire_after(),5);drop(a);drop(b);
        o.next.set(FenceObservation::CompletedThrough(4));assert_eq!(q.poll().unwrap().retired,0);
        o.next.set(FenceObservation::CompletedThrough(6));assert_eq!(q.poll().unwrap().retired,1);
        assert_eq!(c.load(Ordering::SeqCst),1);drop(alias);assert_eq!(c.load(Ordering::SeqCst),1);
        assert_eq!(q.poll().unwrap().retired,1);assert_eq!(c.load(Ordering::SeqCst),2);
        q.begin_shutdown();o.next.set(FenceObservation::Quiesced);q.poll().unwrap();assert!(q.try_finish().is_ok());
    }
    #[test]
    fn loss_quarantines_even_numeric_progress_and_terminal_still_waits_for_refs() {
        let (o,c,mut q)=env(1);let a=q.track_before_submit(7,token(&c,1)).unwrap();
        o.next.set(FenceObservation::DeviceLost);assert_eq!(q.poll().unwrap().phase,QueuePhase::Quarantined);
        o.next.set(FenceObservation::CompletedThrough(u64::MAX));assert_eq!(q.poll().unwrap().retired,0);
        o.next.set(FenceObservation::Quiesced);assert_eq!(q.poll().unwrap().pending,1);
        let mut q=q.try_finish().err().expect("retain controller");assert_eq!(c.load(Ordering::SeqCst),0);
        drop(a);assert_eq!(q.poll().unwrap().retired,1);assert_eq!(c.load(Ordering::SeqCst),1);assert!(q.try_finish().is_ok());
    }
    #[test]
    fn regression_stops_admission_until_terminal_proof() {
        let (o,c,mut q)=env(2);let a=q.track_before_submit(8,token(&c,1)).unwrap();drop(a);
        o.next.set(FenceObservation::CompletedThrough(6));q.poll().unwrap();
        o.next.set(FenceObservation::CompletedThrough(3));assert_eq!(q.poll().unwrap_err().kind,ErrorKind::InvalidState);
        let (err,unsubmitted)=q.track_before_submit(9,token(&c,1)).unwrap_err();assert_eq!(err.kind,ErrorKind::InvalidState);
        assert_eq!(c.load(Ordering::SeqCst),0);drop(unsubmitted);
        o.next.set(FenceObservation::CompletedThrough(9));assert_eq!(q.poll().unwrap().retired,0);
        o.next.set(FenceObservation::Quiesced);assert_eq!(q.poll().unwrap().retired,1);assert!(q.try_finish().is_ok());
    }
    #[test]
    fn capacity_owner_and_monotonic_validation_return_original_token() {
        let (o,c,mut q)=env(1);
        let (e,bad)=q.track_before_submit(1,token(&c,2)).unwrap_err();assert_eq!(e.kind,ErrorKind::InvalidData);assert_eq!(bad.device,2);drop(bad);
        let a=q.track_before_submit(3,token(&c,1)).unwrap();
        let (e,retry)=q.track_before_submit(4,token(&c,1)).unwrap_err();assert_eq!(e.kind,ErrorKind::ResourceLimit);
        drop(a);o.next.set(FenceObservation::CompletedThrough(3));assert_eq!(q.poll().unwrap().retired,1);
        let (e,retry)=q.track_before_submit(3,retry).unwrap_err();assert_eq!(e.kind,ErrorKind::InvalidData);
        let next=q.track_before_submit(4,retry).unwrap();q.begin_shutdown();drop(next);
        o.next.set(FenceObservation::Quiesced);assert_eq!(q.poll().unwrap().retired,1);assert!(q.try_finish().is_ok());
    }
    #[test]
    fn fence_cannot_be_reused_before_completion_is_polled(){
        let (o,c,mut q)=env(2);
        let a=q.track_before_submit(11,token(&c,1)).unwrap();
        let (error,rejected)=q.track_before_submit(11,token(&c,1)).unwrap_err();
        assert_eq!(error.kind,ErrorKind::InvalidData);assert_eq!(c.load(Ordering::SeqCst),0);
        let b=q.track_before_submit(12,rejected).unwrap();
        assert!(!a.same_frame(&b));drop(a);drop(b);
        q.begin_shutdown();o.next.set(FenceObservation::Quiesced);
        assert_eq!(q.poll().unwrap().retired,2);assert!(q.try_finish().is_ok());
    }

    #[test]
    fn abnormal_drop_hands_off_table_and_preserves_both_retirement_conditions() {
        let owner=Arc::new(Fake {device:1,next:Cell::new(FenceObservation::Pending)});
        let drops=Arc::new(AtomicUsize::new(0));
        let (mut q,mut supervisor)=RetirementQueue::new_supervised(owner.clone(),2).unwrap();
        assert!(supervisor.try_recover().is_none());
        let live=q.track_before_submit(4,token(&drops,1)).unwrap();
        let done=q.track_before_submit(5,token(&drops,1)).unwrap();drop(done);
        drop(q);assert_eq!(drops.load(Ordering::SeqCst),0);
        let mut q=supervisor.try_recover().expect("handoff");
        assert_eq!((q.phase(),q.pending()),(QueuePhase::Closing,2));
        assert!(supervisor.try_recover().is_none());
        assert_eq!(q.poll().unwrap().retired,0);
        owner.next.set(FenceObservation::CompletedThrough(5));assert_eq!(q.poll().unwrap().retired,1);
        assert_eq!(drops.load(Ordering::SeqCst),1);
        drop(q);let mut q=supervisor.try_recover().expect("second handoff");
        assert_eq!(q.pending(),1);assert_eq!(q.poll().unwrap().retired,0);
        drop(live);assert_eq!(drops.load(Ordering::SeqCst),1);
        assert_eq!(q.poll().unwrap().retired,1);
        owner.next.set(FenceObservation::Quiesced);q.poll().unwrap();assert!(q.try_finish().is_ok());
        assert_eq!(drops.load(Ordering::SeqCst),2);assert!(supervisor.try_recover().is_none());
    }
    #[test]
    fn loss_of_both_handles_retains_owner_token_and_charge_in_either_order() {
        // This exercises intentional process-lifetime retention. Isolate in
        // a child so it does not leave leaked fixtures in the parent harness.
        const NAME: &str = "hardware::tests::loss_of_both_handles_retains_owner_token_and_charge_in_either_order";
        const CHILD: &str = "FERRUM_TEST_RETIREMENT_BOTH_HANDLES_CHILD";
        const MARKER: &str = "both retirement abandonment orders checked";
        if std::env::var(CHILD).ok().as_deref() != Some(NAME) {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", NAME, "--nocapture"]).env(CHILD, NAME).output().unwrap();
            assert!(child.status.success(), "child test failed: {}", String::from_utf8_lossy(&child.stderr));
            assert!(String::from_utf8_lossy(&child.stdout).contains(MARKER), "child fixture did not run");
            return;
        }

        for controller_first in [true, false] {
            let owner = Arc::new(Fake { device: 1, next: Cell::new(FenceObservation::Pending) });
            let owner_ref = Arc::downgrade(&owner);
            let drops = Arc::new(AtomicUsize::new(0));
            let budget = DeclaredDeviceBudget::new(3);
            let (mut queue, supervisor) =
                RetirementQueue::new_supervised_budgeted(owner.clone(), 1, &budget).unwrap();
            let lease = queue.track_with_declared_bytes(7, token(&drops, 1), 3).unwrap();
            owner.next.set(FenceObservation::DeviceLost);
            assert_eq!(queue.poll().unwrap().phase, QueuePhase::Quarantined);
            drop(owner);
            if controller_first { drop(queue); drop(supervisor); }
            else { drop(supervisor); drop(queue); }
            drop(lease); // even last reader release is not terminal evidence
            assert!(owner_ref.upgrade().is_some(), "unretired token lost its owner");
            assert_eq!(drops.load(Ordering::SeqCst), 0);
            assert_eq!(budget.charged(), 3);
        }
        println!("{MARKER}");
    }

    #[test]
    fn quarantined_handoff_rejects_numeric_completion_and_preserves_capacity() {
        let owner=Arc::new(Fake {device:1,next:Cell::new(FenceObservation::Pending)});
        let drops=Arc::new(AtomicUsize::new(0));
        let (mut q,mut supervisor)=RetirementQueue::new_supervised(owner.clone(),1).unwrap();
        drop(q.track_before_submit(10,token(&drops,1)).unwrap());
        owner.next.set(FenceObservation::DeviceLost);q.poll().unwrap();drop(q);
        owner.next.set(FenceObservation::CompletedThrough(u64::MAX));
        let mut q=supervisor.try_recover().unwrap();assert_eq!(q.phase(),QueuePhase::Quarantined);
        let (e,t)=q.track_before_submit(11,token(&drops,1)).unwrap_err();
        assert_eq!(e.kind,ErrorKind::InvalidState);assert_eq!(drops.load(Ordering::SeqCst),0);drop(t);
        assert_eq!(q.poll().unwrap().retired,0);
        owner.next.set(FenceObservation::Quiesced);assert_eq!(q.poll().unwrap().retired,1);
        assert!(q.try_finish().is_ok());assert_eq!(drops.load(Ordering::SeqCst),2);
    }

}
