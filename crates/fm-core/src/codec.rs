//! Synchronous codec SPI. No codec or fallback implementation lives here.
use crate::{Epoch, ErrorKind, Frame, MediaError, Packet, Result, StreamId};
use crate::error::ErrorContext;
use crate::cancellation::CancellationToken;

#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub enum PushOutcome<T> { Accepted, NeedOutput(T) }
/// Rejected submissions always return the original ownership. Only Accepted consumes T.
#[must_use]
#[derive(Debug)]
pub struct PushError<T> { pub error: MediaError, pub input: T }
pub type PushResult<T> = std::result::Result<PushOutcome<T>, PushError<T>>;
/// Provider only borrows a submission; the guard retains the exact original
/// until acceptance. A provider must not retain data when reporting NeedOutput.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmitStatus { Accepted, NeedOutput }

#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub enum PullOutcome<T> { Item(T), NeedInput, Eof }

pub trait Decoder {
    fn push(&mut self, input: Packet) -> PushResult<Packet>;
    fn pull(&mut self) -> Result<PullOutcome<Frame>>;
    fn finish(&mut self) -> Result<()>;
    fn reset(&mut self, epoch: Epoch) -> Result<()>;
}
pub trait Encoder {
    fn push(&mut self, input: Frame) -> PushResult<Frame>;
    fn pull(&mut self) -> Result<PullOutcome<Packet>>;
    fn finish(&mut self) -> Result<()>;
    fn reset(&mut self, epoch: Epoch) -> Result<()>;
}

pub trait CodecItem {
    fn origin(&self) -> (StreamId, Epoch);
    /// Encoded packets are untyped; decoded frames supply their actual variant.
    fn decoded_kind(&self) -> Option<crate::registry::MediaKind> { None }
}
impl CodecItem for Packet { fn origin(&self) -> (StreamId, Epoch) { (self.stream(), self.epoch()) } }
impl CodecItem for Frame {
    fn origin(&self) -> (StreamId, Epoch) { (self.stream(), self.epoch()) }
    fn decoded_kind(&self) -> Option<crate::registry::MediaKind> {
        use crate::registry::MediaKind;
        Some(match self { Frame::Audio(_)=>MediaKind::Audio, Frame::Video(_)|Frame::HardwareVideo(_)=>MediaKind::Video,
                          Frame::Subtitle(_)=>MediaKind::Subtitle })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodecState { Ready, Draining, Eof, Failed }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Wait { None, Input, Output }

/// Compose with a provider. Closures perform the real operation once, without
/// timers or implicit buffering. A backend error poisons the epoch, not the next one.
#[derive(Debug)]
pub struct CodecGuard { stream: StreamId, epoch: Epoch, state: CodecState, wait: Wait, media: Option<crate::registry::MediaKind> }
impl CodecGuard {
    pub fn new(stream: StreamId, epoch: Epoch) -> Self {
        Self { stream, epoch, state: CodecState::Ready, wait: Wait::None, media:None }
    }
    pub(crate) fn for_media(stream:StreamId, epoch:Epoch, kind:crate::registry::MediaKind)->Self {
        Self { media:Some(kind), ..Self::new(stream,epoch) }
    }
    fn wrong_kind<T:CodecItem>(&self,item:&T)->bool {
        matches!((self.media,item.decoded_kind()), (Some(expected),Some(actual)) if actual!=expected)
    }
    pub fn state(&self) -> CodecState { self.state }
    pub fn epoch(&self) -> Epoch { self.epoch }
    fn contextual(&self, error: MediaError, stage: &'static str)->MediaError {
        error.with_context(ErrorContext {stage:Some(stage),stream:Some(self.stream),epoch:Some(self.epoch),..Default::default()})
    }
    fn invalid(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidState, msg) }
    fn fail<T>(&mut self, err: MediaError) -> Result<T> {
        self.state = CodecState::Failed; self.wait = Wait::None; Err(err)
    }
    fn violation<T>(&mut self, msg: &'static str) -> Result<T> {
        let e=self.contextual(MediaError::new(ErrorKind::Internal, msg),"codec.pull");self.fail(e)
    }
    /// Non-consuming validation; callers may also submit directly, since PushError returns ownership.
    pub fn check_input<T: CodecItem>(&self, item: &T) -> Result<()> {
        if self.state != CodecState::Ready { return Err(self.contextual(Self::invalid("push outside Ready"),"codec.push")); }
        if item.origin() != (self.stream, self.epoch) { return Err(self.contextual(Self::invalid("wrong stream or stale input epoch"),"codec.push")); }
        if self.wrong_kind(item) {
            return Err(self.contextual(MediaError::new(ErrorKind::InvalidData,"decoded input media kind mismatch"),"codec.push"));
        }
        Ok(())
    }
    pub fn push<T: CodecItem>(&mut self, input: T, f: impl FnOnce(&T) -> Result<SubmitStatus>) -> PushResult<T> {
        if let Err(error) = self.check_input(&input) {
            return Err(PushError { error, input });
        }
        if self.wait == Wait::Output { return Ok(PushOutcome::NeedOutput(input)); }
        match f(&input) {
            Err(error) => {
                self.state = CodecState::Failed;
                self.wait = Wait::None;
                Err(PushError { error:self.contextual(error,"codec.push"), input })
            },
            Ok(SubmitStatus::Accepted) => { self.wait = Wait::None; Ok(PushOutcome::Accepted) },
            Ok(SubmitStatus::NeedOutput) if self.wait == Wait::Input => {
                self.state = CodecState::Failed;
                self.wait = Wait::None;
                Err(PushError { error: self.contextual(MediaError::new(ErrorKind::Internal, "contradictory input/output demand"),"codec.push"), input })
            },
            Ok(SubmitStatus::NeedOutput) => { self.wait = Wait::Output; Ok(PushOutcome::NeedOutput(input)) },
        }
    }
    /// Cooperative cancellation before submission only; the original item and guard state
    /// are preserved. A provider doing long work must poll the token itself.
    pub fn push_checked<T: CodecItem>(&mut self, input:T, token:&CancellationToken,
        f:impl FnOnce(&T)->Result<SubmitStatus>)->PushResult<T> {
        if let Err(error)=token.check() {return Err(PushError{error:self.contextual(error,"codec.push"),input});}
        self.push(input,f)
    }
    /// Cancellation is not EOF or a drain operation; caller decides how to reset.
    pub fn pull_checked<T:CodecItem>(&mut self, token:&CancellationToken,
        f:impl FnOnce()->Result<PullOutcome<T>>)->Result<PullOutcome<T>> {
        token.check().map_err(|e|self.contextual(e,"codec.pull"))?;
        self.pull(f)
    }
    pub fn pull<T: CodecItem>(&mut self, f: impl FnOnce() -> Result<PullOutcome<T>>) -> Result<PullOutcome<T>> {
        match self.state {
            CodecState::Failed => return Err(self.contextual(Self::invalid("codec failed"),"codec.pull")),
            CodecState::Eof => return Ok(PullOutcome::Eof),
            CodecState::Ready if self.wait == Wait::Input => return Ok(PullOutcome::NeedInput),
            _ => (),
        }
        match f() {
            Err(e) => {let e=self.contextual(e,"codec.pull");self.fail(e)},
            Ok(PullOutcome::Item(item)) if item.origin() != (self.stream, self.epoch) => self.violation("foreign output"),
            Ok(PullOutcome::Item(item)) if self.wrong_kind(&item) => self.violation("wrong decoded output media kind"),
            Ok(PullOutcome::Item(item)) => { self.wait = Wait::None; Ok(PullOutcome::Item(item)) },
            Ok(PullOutcome::NeedInput) if self.state == CodecState::Draining || self.wait == Wait::Output => self.violation("unexpected input demand"),
            Ok(PullOutcome::NeedInput) => { self.wait = Wait::Input; Ok(PullOutcome::NeedInput) },
            Ok(PullOutcome::Eof) if self.state == CodecState::Draining => { self.state = CodecState::Eof; Ok(PullOutcome::Eof) },
            Ok(PullOutcome::Eof) => self.violation("EOF before finish"),
        }
    }
    /// Do not finish over a still-backpressured submission. Pull first.
    pub fn finish(&mut self, end: impl FnOnce() -> Result<()>) -> Result<()> {
        if self.state != CodecState::Ready || self.wait == Wait::Output { return Err(self.contextual(Self::invalid("cannot finish now"),"codec.finish")); }
        if let Err(e) = end() { let e=self.contextual(e,"codec.finish");return self.fail(e); }
        self.state = CodecState::Draining; self.wait = Wait::None; Ok(())
    }
    /// Discard delayed data and outstanding demands; never implicitly drains.
    pub fn reset(&mut self, next: Epoch, discard: impl FnOnce(Epoch) -> Result<()>) -> Result<()> {
        if next <= self.epoch { return Err(self.contextual(Self::invalid("reset requires a newer epoch"),"codec.reset")); }
        if let Err(e) = discard(next) { let e=self.contextual(e,"codec.reset");return self.fail(e); }
        self.epoch = next; self.state = CodecState::Ready; self.wait = Wait::None; Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Debug, PartialEq, Eq)]
    struct Owned(StreamId, Epoch, String);
    impl CodecItem for Owned { fn origin(&self) -> (StreamId, Epoch) { (self.0,self.1) } }
    fn data(e: u64) -> Owned { Owned(StreamId(3), Epoch(e), String::from("owned bytes")) }
    fn guard() -> CodecGuard { CodecGuard::new(StreamId(3), Epoch(0)) }

    #[test]
    fn blocked_input_is_returned_and_retry_requires_progress() {
        let mut g=guard(); let x=data(0); let before=x.2.as_ptr();
        let PushOutcome::NeedOutput(x)=g.push(x, |_| Ok(SubmitStatus::NeedOutput)).unwrap() else { panic!("lost input") };
        let PushOutcome::NeedOutput(x)=g.push(x, |_| panic!("retry before progress")).unwrap() else { panic!("consumed input") };
        assert_eq!(before,x.2.as_ptr());
        assert!(g.finish(|| panic!("still blocked")).is_err());
        assert_eq!(g.pull(|| Ok(PullOutcome::Item(data(0)))).unwrap(),PullOutcome::Item(data(0)));
        assert_eq!(g.push(x, |_| Ok(SubmitStatus::Accepted)).unwrap(),PushOutcome::Accepted);
    }
    #[test]
    fn rejected_input_and_backend_failure_preserve_exact_ownership() {
        let mut g=guard();
        let stale=data(99); let ptr=stale.2.as_ptr();
        let err=g.push(stale, |_|panic!("stale must not reach provider")).unwrap_err();
        assert_eq!(err.error.kind,ErrorKind::InvalidState);
        assert_eq!(ptr,err.input.2.as_ptr());
        let next=data(0);let ptr=next.2.as_ptr();
        let err=g.push(next, |_|Err(MediaError::new(ErrorKind::Io,"provider failed"))).unwrap_err();
        assert_eq!(err.error.kind,ErrorKind::Io);
        assert_eq!(ptr,err.input.2.as_ptr());
        assert_eq!(g.state(),CodecState::Failed);
    }
    #[test]
    fn no_reciprocal_stall_in_either_direction() {
        let mut g=guard();
        assert_eq!(g.pull::<Owned>(|| Ok(PullOutcome::NeedInput)).unwrap(),PullOutcome::NeedInput);
        assert_eq!(g.pull::<Owned>(|| panic!("waiting for input")).unwrap(),PullOutcome::NeedInput);
        assert_eq!(g.push(data(0),|_|Ok(SubmitStatus::NeedOutput)).unwrap_err().error.kind,ErrorKind::Internal);
        assert_eq!(g.state(),CodecState::Failed);
        let mut g=guard();
        assert!(matches!(g.push(data(0), |_| Ok(SubmitStatus::NeedOutput)),Ok(PushOutcome::NeedOutput(_))));
        assert_eq!(g.pull::<Owned>(|| Ok(PullOutcome::NeedInput)).unwrap_err().kind,ErrorKind::Internal);
        assert_eq!(g.state(),CodecState::Failed);
    }
    #[test]
    fn drain_delayed_items_then_sticky_eof() {
        let mut g=guard(); g.finish(|| Ok(())).unwrap();
        assert_eq!(g.state(),CodecState::Draining);
        assert!(g.finish(|| panic!("duplicate finish")).is_err());
        assert!(g.push(data(0), |_| panic!("push after finish")).is_err());
        for _ in 0..2 { assert_eq!(g.pull(|| Ok(PullOutcome::Item(data(0)))).unwrap(),PullOutcome::Item(data(0))); }
        assert_eq!(g.pull::<Owned>(|| Ok(PullOutcome::Eof)).unwrap(),PullOutcome::Eof);
        assert_eq!(g.pull::<Owned>(|| panic!("already EOF")).unwrap(),PullOutcome::Eof);
    }
    #[test]
    fn discontinuity_rejects_stale_input_and_output() {
        let mut g=guard(); g.finish(|| Ok(())).unwrap();
        assert!(g.reset(Epoch(0), |_| panic!("not newer")).is_err());
        g.reset(Epoch(1),|e| { assert_eq!(e,Epoch(1)); Ok(()) }).unwrap();
        assert_eq!(g.state(),CodecState::Ready);
        assert!(g.push(data(0), |_| panic!("stale input")).is_err());
        assert!(g.check_input(&Owned(StreamId(9),Epoch(1),String::new())).is_err());
        assert_eq!(g.state(),CodecState::Ready);
        assert_eq!(g.pull(|| Ok(PullOutcome::Item(data(0)))).unwrap_err().kind,ErrorKind::Internal);
        assert_eq!(g.state(),CodecState::Failed);
    }
    #[test]
    fn premature_eof_drain_demand_and_provider_failure_are_not_success() {
        let mut g=guard(); assert_eq!(g.pull::<Owned>(|| Ok(PullOutcome::Eof)).unwrap_err().kind,ErrorKind::Internal);
        assert!(g.pull::<Owned>(|| panic!("failed")).is_err());
        g.reset(Epoch(2), |_| Ok(())).unwrap(); g.finish(|| Ok(())).unwrap();
        assert_eq!(g.pull::<Owned>(|| Ok(PullOutcome::NeedInput)).unwrap_err().kind,ErrorKind::Internal);
        let err=MediaError::new(ErrorKind::Io,"reset backend failed");
        let e=g.reset(Epoch(3), |_| Err(err.clone())).unwrap_err();
        assert_eq!((e.kind,e.message),(err.kind,err.message));
        assert_eq!(e.context().stage,Some("codec.reset"));
        assert_eq!(e.context().stream,Some(StreamId(3)));
        assert_eq!((g.state(),g.epoch()),(CodecState::Failed,Epoch(2)));
    }
    #[test]
    fn cancelled_submission_preserves_exact_input_and_never_calls_provider(){
        use crate::cancellation::CancellationSource;
        let mut g=guard(); let source=CancellationSource::new(None);let token=source.token();source.cancel();
        let data=data(0);let ptr=data.2.as_ptr();
        let rejected=g.push_checked(data,&token,|_|panic!("cancelled submission reached provider")).unwrap_err();
        assert_eq!(rejected.error.kind,ErrorKind::Cancelled);
        assert_eq!(rejected.error.context().stream,Some(StreamId(3)));
        assert_eq!(rejected.error.context().epoch,Some(Epoch(0)));
        assert_eq!(rejected.input.2.as_ptr(),ptr);
        assert_eq!(g.state(),CodecState::Ready);
        assert_eq!(g.pull_checked::<Owned>(&token,||panic!("cancelled pull reached provider")).unwrap_err().kind,ErrorKind::Cancelled);
    }

    #[test]
    fn drain_protocol_and_provider_errors_capture_stage(){
        let mut g=guard();
        let err=g.pull::<Owned>(|| Ok(PullOutcome::Eof)).unwrap_err();
        assert_eq!(err.context().stage,Some("codec.pull"));
        assert_eq!(err.context().stream,Some(StreamId(3)));
        assert_eq!(err.context().epoch,Some(Epoch(0)));
        g.reset(Epoch(1),|_|Ok(())).unwrap();
        let err=g.finish(||Err(MediaError::new(ErrorKind::Io,"drain failure"))).unwrap_err();
        assert_eq!(err.context().stage,Some("codec.finish"));
        assert_eq!(err.context().epoch,Some(Epoch(1)));
    }

}
