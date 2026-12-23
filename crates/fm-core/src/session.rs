//! Owning public codec sessions over borrowed provider submissions. No codec here.
use crate::{Epoch,StreamId,Frame,Packet,Result};
use crate::codec::{CodecGuard,CodecState,Decoder,Encoder,PushResult,PullOutcome,SubmitStatus};
use crate::cancellation::CancellationToken;
/// Backend may retain a reference-counted buffer only on Accepted.
/// discard must drop prior state before returning success.
pub trait CodecBackend<I,O> {
    fn submit(&mut self, input:&I)->Result<SubmitStatus>;
    fn receive(&mut self)->Result<PullOutcome<O>>;
    fn finish(&mut self)->Result<()>;
    fn discard(&mut self,next:Epoch)->Result<()>;
}
pub type DecodeBackend=dyn CodecBackend<Packet,Frame>;
pub type EncodeBackend=dyn CodecBackend<Frame,Packet>;
macro_rules! guarded {
    ($session:ident,$public:ident,$backend:ident,$input:ty,$output:ty)=>{
        pub struct $session { guard:CodecGuard, backend:Box<$backend> }
        impl $session {
            pub fn new(stream:StreamId,epoch:Epoch,backend:Box<$backend>)->Self{Self{guard:CodecGuard::new(stream,epoch),backend}}
            /// Catalog-bound session: unlike the identity-only constructor, enforce
            /// the declared decoded media kind without guessing a sample/pixel format.
            pub fn for_media(stream:StreamId,epoch:Epoch,kind:crate::registry::MediaKind,backend:Box<$backend>)->Self {
                Self {guard:CodecGuard::for_media(stream,epoch,kind),backend}
            }
            pub fn state(&self)->CodecState{self.guard.state()}
            pub fn epoch(&self)->Epoch{self.guard.epoch()}
            pub fn push_checked(&mut self,item:$input,token:&CancellationToken)->PushResult<$input>{
                let backend=&mut self.backend;self.guard.push_checked(item,token,|x|backend.submit(x))
            }
            pub fn pull_checked(&mut self,token:&CancellationToken)->Result<PullOutcome<$output>>{
                let backend=&mut self.backend;self.guard.pull_checked(token,||backend.receive())
            }
        }
        impl $public for $session {
            fn push(&mut self,item:$input)->PushResult<$input>{let backend=&mut self.backend;self.guard.push(item,|x|backend.submit(x))}
            fn pull(&mut self)->Result<PullOutcome<$output>>{let backend=&mut self.backend;self.guard.pull(||backend.receive())}
            fn finish(&mut self)->Result<()>{let backend=&mut self.backend;self.guard.finish(||backend.finish())}
            fn reset(&mut self,next:Epoch)->Result<()>{let backend=&mut self.backend;self.guard.reset(next,|e|backend.discard(e))}
        }
    }
}
guarded!(GuardedDecoder,Decoder,DecodeBackend,Packet,Frame);
guarded!(GuardedEncoder,Encoder,EncodeBackend,Frame,Packet);
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ErrorKind,MediaError,MemoryBudget,SharedBytes};
    use crate::frame::{AudioFrame,AudioDesc,ChannelLayout,PcmLayout};
    use crate::codec::PushOutcome;
    use std::{cell::Cell,collections::VecDeque,rc::Rc};
    const S:StreamId=StreamId(7);
    fn bytes()->SharedBytes{SharedBytes::copy_from_slice(&MemoryBudget::new(2),&[1,2]).unwrap()}
    fn pkt(e:u64)->Packet{Packet::new(S,Epoch(e),bytes(),Default::default(),Default::default()).unwrap()}
    fn frame(e:u64)->Frame{Frame::Audio(AudioFrame::new(S,Epoch(e),None,AudioDesc{rate:48000,channels:ChannelLayout::Mono,samples_per_channel:1,packing:PcmLayout::Interleaved},bytes()).unwrap())}
    struct Script<O>{submits:VecDeque<Result<SubmitStatus>>,outputs:VecDeque<O>,calls:Rc<Cell<usize>>,ended:bool}
    impl<O> Script<O>{fn new(submits:Vec<Result<SubmitStatus>>,outputs:Vec<O>)->Self{Self{submits:submits.into(),outputs:outputs.into(),calls:Rc::new(Cell::new(0)),ended:false}}}
    impl<I,O> CodecBackend<I,O> for Script<O>{
        fn submit(&mut self,_:&I)->Result<SubmitStatus>{self.submits.pop_front().expect("unexpected fixture submit")}
        fn receive(&mut self)->Result<PullOutcome<O>>{self.calls.set(self.calls.get()+1);Ok(match self.outputs.pop_front(){Some(o)=>PullOutcome::Item(o),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
        fn finish(&mut self)->Result<()>{assert!(!self.ended);self.ended=true;Ok(())}
        fn discard(&mut self,_:Epoch)->Result<()>{self.outputs.clear();self.ended=false;Ok(())}
    }
    #[test] fn decoder_returns_exact_payload_until_accepted(){
        let backend=Script::new(vec![Ok(SubmitStatus::Accepted),Ok(SubmitStatus::NeedOutput),Ok(SubmitStatus::Accepted)],vec![frame(0)]);
        let mut d=GuardedDecoder::new(S,Epoch(0),Box::new(backend));let api:&mut dyn Decoder=&mut d;
        assert!(matches!(api.push(pkt(0)),Ok(PushOutcome::Accepted)));
        let input=pkt(0);let storage=input.payload().as_slice().as_ptr();
        let PushOutcome::NeedOutput(input)=api.push(input).unwrap() else{panic!("input consumed")};
        let PushOutcome::NeedOutput(input)=api.push(input).unwrap() else{panic!("input consumed")};
        assert_eq!(storage,input.payload().as_slice().as_ptr());assert!(matches!(api.pull(),Ok(PullOutcome::Item(_))));
        assert!(matches!(api.push(input),Ok(PushOutcome::Accepted)));
    }
    #[test] fn encoder_drains_once_and_does_not_poll_after_eof(){
        let backend=Script::new(vec![Ok(SubmitStatus::Accepted)],vec![pkt(0)]);let calls=backend.calls.clone();
        let mut e=GuardedEncoder::new(S,Epoch(0),Box::new(backend));let api:&mut dyn Encoder=&mut e;
        assert!(matches!(api.push(frame(0)),Ok(PushOutcome::Accepted)));api.finish().unwrap();assert!(api.finish().is_err());
        assert!(matches!(api.pull(),Ok(PullOutcome::Item(_))));assert!(matches!(api.pull(),Ok(PullOutcome::Eof)));assert!(matches!(api.pull(),Ok(PullOutcome::Eof)));assert_eq!(calls.get(),2);
    }
    #[test] fn real_error_restores_input_and_reset_discards_delayed_output(){
        let backend=Script::new(vec![Ok(SubmitStatus::Accepted),Err(MediaError::new(ErrorKind::Io,"fixture error")),Ok(SubmitStatus::Accepted)],vec![frame(0)]);
        let mut d=GuardedDecoder::new(S,Epoch(0),Box::new(backend));assert!(matches!(d.push(pkt(0)),Ok(PushOutcome::Accepted)));
        let p=pkt(0);let addr=p.payload().as_slice().as_ptr();
        let err=d.push(p).unwrap_err();assert_eq!(err.error.kind,ErrorKind::Io);assert_eq!(err.input.payload().as_slice().as_ptr(),addr);assert_eq!(d.state(),CodecState::Failed);
        d.reset(Epoch(1)).unwrap();assert_eq!(d.epoch(),Epoch(1));assert_eq!(d.push(err.input).unwrap_err().error.kind,ErrorKind::InvalidState);
        assert!(matches!(d.pull(),Ok(PullOutcome::NeedInput)));assert!(matches!(d.push(pkt(1)),Ok(PushOutcome::Accepted)));
    }
    #[test] fn encoder_rejects_foreign_epoch_from_backend(){
        let mut e=GuardedEncoder::new(S,Epoch(0),Box::new(Script::new(vec![Ok(SubmitStatus::Accepted)],vec![pkt(1)])));
        assert!(matches!(e.push(frame(0)),Ok(PushOutcome::Accepted)));
        assert_eq!(e.pull().unwrap_err().kind,ErrorKind::Internal);assert_eq!(e.state(),CodecState::Failed);
    }

    #[test]
    fn typed_encoder_rejects_wrong_kind_before_provider_and_returns_input() {
        use crate::registry::MediaKind;
        let mut e=GuardedEncoder::for_media(S,Epoch(0),MediaKind::Video,
            Box::new(Script::<Packet>::new(vec![],vec![])));
        let f=frame(0);
        let Frame::Audio(a)=&f else {panic!("expect audio")};let ptr=a.bytes().as_ptr();
        let err=e.push(f).unwrap_err();assert_eq!(err.error.kind,ErrorKind::InvalidData);
        let Frame::Audio(a)=err.input else {panic!("lost input")};assert_eq!(a.bytes().as_ptr(),ptr);
        assert_eq!(e.state(),CodecState::Ready);
    }
    #[test]
    fn typed_decoder_wrong_media_output_poisoned_until_new_epoch() {
        use crate::registry::MediaKind;
        let mut d=GuardedDecoder::for_media(S,Epoch(0),MediaKind::Video,
            Box::new(Script::new(vec![Ok(SubmitStatus::Accepted)],vec![frame(0)])));
        assert!(matches!(d.push(pkt(0)),Ok(PushOutcome::Accepted)));
        let err=d.pull().unwrap_err();assert_eq!(err.kind,ErrorKind::Internal);
        assert_eq!(err.context().stage,Some("codec.pull"));assert_eq!(d.state(),CodecState::Failed);
        d.reset(Epoch(1)).unwrap();assert_eq!(d.state(),CodecState::Ready);
    }
}
