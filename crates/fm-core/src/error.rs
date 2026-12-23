use std::fmt;
use crate::ids::{Epoch, NodeId, StreamId};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    InvalidData,
    Unsupported,
    ResourceLimit,
    Overflow,
    InvalidState,
    Cancelled,
    Timeout,
    HardwareLost,
    Io,
    Internal,
}

/// Bounded, allocation-free error context. Missing fields are genuinely unknown.
/// The innermost known location wins when callers attach outer-stage context.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ErrorContext {
    pub stage: Option<&'static str>,
    pub stream: Option<StreamId>,
    pub node: Option<NodeId>,
    pub epoch: Option<Epoch>,
    pub position: Option<u64>,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Recovery {
    #[default]
    Unspecified,
    Retry,
    ResetEpoch,
    Fatal,
}
/// Keep the innermost sites, in propagation order. Full outer layers beyond
/// this limit are counted, not represented as if retained.
pub const MAX_ERROR_CONTEXTS:usize=4;
const EMPTY:ErrorContext=ErrorContext{stage:None,stream:None,node:None,epoch:None,position:None};
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MediaError {
    pub kind: ErrorKind,
    pub message: &'static str,
    context: ErrorContext,
    recovery: Recovery,
    layers:[ErrorContext;MAX_ERROR_CONTEXTS],
    n_layers:u8,
    omitted:u16,
}

impl MediaError {
    pub const fn new(kind: ErrorKind, message: &'static str) -> Self {
        Self { kind, message, context: ErrorContext {
            stage:None,stream:None,node:None,epoch:None,position:None
        }, recovery: Recovery::Unspecified, layers:[EMPTY;MAX_ERROR_CONTEXTS], n_layers:0, omitted:0 }
    }
    pub const fn context(&self) -> ErrorContext { self.context }
    pub fn contexts(&self)->&[ErrorContext]{&self.layers[..usize::from(self.n_layers)]}
    pub const fn omitted_contexts(&self)->u16{self.omitted}
    pub const fn recovery(&self) -> Recovery { self.recovery }
    /// Preserve the original observed location; outer layers fill missing fields.
    pub fn with_context(mut self, outer: ErrorContext) -> Self {
        let n=usize::from(self.n_layers);
        if n<MAX_ERROR_CONTEXTS {self.layers[n]=outer;self.n_layers+=1;}
        else {self.omitted=self.omitted.saturating_add(1);}
        self.context.stage=self.context.stage.or(outer.stage);
        self.context.stream=self.context.stream.or(outer.stream);
        self.context.node=self.context.node.or(outer.node);
        self.context.epoch=self.context.epoch.or(outer.epoch);
        self.context.position=self.context.position.or(outer.position);
        self
    }
    /// A recovery hint is advisory, never authorization to silently retry.
    pub fn with_recovery(mut self, recovery: Recovery) -> Self {
        self.recovery=recovery;
        self
    }
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)?;
        let c=self.context;
        if let Some(stage)=c.stage { write!(f," [stage={stage}]")?; }
        if let Some(stream)=c.stream { write!(f," [stream={}]",stream.0)?; }
        if let Some(node)=c.node { write!(f," [node={}]",node.0)?; }
        if let Some(epoch)=c.epoch { write!(f," [epoch={}]",epoch.0)?; }
        if let Some(position)=c.position { write!(f," [offset={position}]")?; }
        for outer in self.contexts().iter().skip(1) {
            if let Some(stage)=outer.stage {write!(f," [via={stage}]")?;}
        }
        if self.omitted>0 {write!(f," [omitted_contexts={}]",self.omitted)?;}
        if self.recovery!=Recovery::Unspecified { write!(f," [recovery={:?}]",self.recovery)?; }
        Ok(())
    }
}

impl std::error::Error for MediaError {}
pub type Result<T> = std::result::Result<T, MediaError>;


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn context_preserves_original_location_and_zero_offset() {
        let e=MediaError::new(ErrorKind::Io,"read failed")
            .with_context(ErrorContext {stage:Some("read"),position:Some(0),..Default::default()})
            .with_context(ErrorContext {stage:Some("demux"),position:Some(100),stream:Some(StreamId(3)),epoch:Some(Epoch(1)),..Default::default()})
            .with_recovery(Recovery::ResetEpoch);
        assert_eq!(e.kind,ErrorKind::Io);
        assert_eq!(e.context().stage,Some("read"));
        assert_eq!(e.context().position,Some(0));
        assert_eq!(e.context().stream,Some(StreamId(3)));
        assert_eq!(e.recovery(),Recovery::ResetEpoch);
        assert!(e.to_string().contains("[offset=0]"));
    }

    #[test]
    fn trace_keeps_distinct_sites_and_reports_truncation() {
        let mut e=MediaError::new(ErrorKind::Io,"fixture read").with_recovery(Recovery::Retry);
        for i in 0..MAX_ERROR_CONTEXTS+2 {
            e=e.with_context(ErrorContext {stage:Some("read"),position:Some(i as u64),..Default::default()});
        }
        assert_eq!(e.contexts().len(),MAX_ERROR_CONTEXTS);
        assert!(e.contexts().iter().enumerate().all(|(i,c)| c.position==Some(i as u64)));
        assert_eq!(e.context().position,Some(0));assert_eq!(e.omitted_contexts(),2);
        assert_eq!(e.recovery(),Recovery::Retry);
    }
}
