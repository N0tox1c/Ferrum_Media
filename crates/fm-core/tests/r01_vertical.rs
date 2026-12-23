//! An R01 contract fixture, not an installed codec, demuxer or media pipeline.
//! A two-byte record represents one stereo pair repeated twice. The fixture
//! sink serializes the explicitly requested planar layout without a container.
use fm_core::{BufferPool, Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet,
              Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::audio_join::join_audio_frames;
use fm_core::codec::{CodecState, Decoder, Encoder, PullOutcome, PushOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout, SampleId};
use fm_core::layout::SamplePacking;
use fm_core::packet::PacketHeader;
use fm_core::packet_queue::PacketQueue;
use fm_core::params::{AudioParams, CodecParams, MediaParams};
use fm_core::registry::MediaKind;
use fm_core::session::{CodecBackend, GuardedDecoder, GuardedEncoder};
use fm_core::stream::StreamOptions;
use fm_core::stream_contract::validate_frame_against_stream;

const S: StreamId = StreamId(17);
const E: Epoch = Epoch(4);
fn tb(rate: u32) -> TimeBase { TimeBase::new(1, rate).unwrap() }
fn stamp(n: i64, rate: u32) -> Option<Timestamp> { Some(Timestamp::new(n,tb(rate))) }
fn record(b: &MemoryBudget, epoch: Epoch, start: i64, pair: &[u8]) -> Packet {
    Packet::new(S, epoch, SharedBytes::copy_from_slice(b,pair).unwrap(),
        PacketHeader { pts:stamp(start,24000), duration:stamp(1,24000), ..Default::default() },
        Default::default()).unwrap()
}
fn stream(packing: SamplePacking) -> StreamDesc {
    let params = CodecParams {
        media: MediaParams::Audio(AudioParams { sample_rate_hz:Some(48000),channels:Some(2),
            sample_id:Some(SampleId::U8),packing:Some(packing) }), coding:Default::default()
    };
    StreamDesc::new(S,E,MediaKind::Audio,"r01_fixture",
        StreamOptions { params:Some(params), ..Default::default() }).unwrap()
}

// Exactly one pending output. NeedOutput never runs map or retains the input.
struct One<I,O> { map:fn(&I,&MemoryBudget)->Result<O>, budget:MemoryBudget, pending:Option<O>, ended:bool }
impl<I,O> One<I,O> {
    fn new(map:fn(&I,&MemoryBudget)->Result<O>, budget:&MemoryBudget)->Self {
        Self {map,budget:budget.clone(),pending:None,ended:false}
    }
}
impl<I,O> CodecBackend<I,O> for One<I,O> {
    fn submit(&mut self, input:&I)->Result<SubmitStatus> {
        if self.ended { return Err(MediaError::new(ErrorKind::InvalidState,"fixture ended")); }
        if self.pending.is_some() { return Ok(SubmitStatus::NeedOutput); }
        self.pending=Some((self.map)(input,&self.budget)?);
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<O>> {
        Ok(match self.pending.take() {
            Some(x)=>PullOutcome::Item(x), None if self.ended=>PullOutcome::Eof, None=>PullOutcome::NeedInput
        })
    }
    fn finish(&mut self)->Result<()> { self.ended=true; Ok(()) }
    fn discard(&mut self,_:Epoch)->Result<()> { self.pending=None; self.ended=false; Ok(()) }
}
fn expand(p:&Packet,budget:&MemoryBudget)->Result<Frame> {
    let &[l,r]=p.payload().as_slice() else { return Err(MediaError::new(ErrorKind::InvalidData,"expected stereo pair")); };
    let bytes=SharedBytes::copy_from_slice(budget,&[l,r,l,r])?;
    Ok(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),p.pts(),
        AudioDesc {rate:48000,channels:ChannelLayout::Stereo,samples_per_channel:2,packing:PcmLayout::Interleaved},
        SampleId::U8,bytes,FrameAnnotations::new(p.duration(),Default::default())?)?))
}
fn serialize(f:&Frame,budget:&MemoryBudget)->Result<Packet> {
    let Frame::Audio(a)=f else {return Err(MediaError::new(ErrorKind::Unsupported,"fixture expects audio"));};
    if a.desc().packing!=PcmLayout::Planar {return Err(MediaError::new(ErrorKind::InvalidData,"fixture expects planar lanes"));}
    Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(budget,a.bytes())?,
        PacketHeader{pts:f.pts(),duration:f.duration(),..Default::default()},Default::default())
}
#[test]
fn guarded_stereo_route_preserves_ownership_bytes_and_exact_timing() {
    let budget=MemoryBudget::new(64);
    let pool=BufferPool::new(&budget,8,2).unwrap();
    let mut dec=GuardedDecoder::new(S,E,Box::new(One::new(expand,&budget)));
    let mut enc=GuardedEncoder::new(S,E,Box::new(One::new(serialize,&budget)));
    let mut input=PacketQueue::new(S,E,1,2).unwrap();
    let mut output=PacketQueue::new(S,E,1,8).unwrap();
    let mut a=record(&budget,E,-1,&[1,10]);
    let mut b=record(&budget,E,0,&[2,20]);
    a.rescale_timing_exact(tb(48000)).unwrap();
    b.rescale_timing_exact(tb(48000)).unwrap();
    assert_eq!(a.pts(),stamp(-2,48000));
    let b_ptr=b.payload().as_slice().as_ptr();
    assert!(matches!(input.push(a).unwrap(),PushOutcome::Accepted));
    let PushOutcome::NeedOutput(b)=input.push(b).unwrap() else {panic!("queue lost backpressure")};
    assert_eq!(b.payload().as_slice().as_ptr(),b_ptr);
    assert!(matches!(dec.push(input.pop().unwrap()).unwrap(),PushOutcome::Accepted));
    assert!(matches!(input.push(b).unwrap(),PushOutcome::Accepted));
    input.close().unwrap();
    let PushOutcome::NeedOutput(b)=dec.push(input.pop().unwrap()).unwrap() else {panic!("decoder lost backpressure")};
    assert!(input.is_drained());
    assert_eq!(b.payload().as_slice().as_ptr(),b_ptr);
    let PullOutcome::Item(first)=dec.pull().unwrap() else {panic!("lost first frame")};
    assert!(matches!(dec.push(b).unwrap(),PushOutcome::Accepted));
    dec.finish().unwrap();
    let PullOutcome::Item(second)=dec.pull().unwrap() else {panic!("lost delayed frame")};
    assert!(matches!(dec.pull().unwrap(),PullOutcome::Eof));
    let packed=stream(SamplePacking::Interleaved);
    validate_frame_against_stream(&packed,&first).unwrap();
    validate_frame_against_stream(&packed,&second).unwrap();
    let mut joined=join_audio_frames(&first,&second,&pool).unwrap();
    drop((first,second));
    assert_eq!(joined.pts(),stamp(-2,48000));
    assert_eq!(joined.duration().unwrap().cmp_time(stamp(4,48000).unwrap()),std::cmp::Ordering::Equal);
    let Frame::Audio(j)=&mut joined else {panic!("not audio")};
    assert_eq!(j.bytes(),&[1,10,1,10,2,20,2,20]);
    j.repack(PcmLayout::Planar,Some(&pool)).unwrap();
    validate_frame_against_stream(&stream(SamplePacking::Planar),&joined).unwrap();
    assert!(validate_frame_against_stream(&packed,&joined).is_err());
    assert!(matches!(enc.push(joined).unwrap(),PushOutcome::Accepted));
    enc.finish().unwrap();
    let PullOutcome::Item(mut p)=enc.pull().unwrap() else {panic!("lost encoded packet")};
    assert!(matches!(enc.pull().unwrap(),PullOutcome::Eof));
    p.rescale_timing_exact(tb(24000)).unwrap();
    assert!(matches!(output.push(p).unwrap(),PushOutcome::Accepted));
    output.close().unwrap();
    let p=output.pop().unwrap();
    assert!(output.is_drained());
    assert_eq!(p.payload().as_slice(),&[1,1,2,2,10,10,20,20]);
    assert_eq!((p.pts(),p.dts(),p.duration()),(stamp(-1,24000),None,stamp(2,24000)));
    assert_eq!(pool.idle(),2);
    drop(p);
    for state in [dec.state(),enc.state()] {assert_eq!(state,CodecState::Eof);}
    dec.reset(Epoch(5)).unwrap(); enc.reset(Epoch(5)).unwrap();
    input.reset(Epoch(5)).unwrap(); output.reset(Epoch(5)).unwrap();
    assert_eq!((dec.state(),enc.state()),(CodecState::Ready,CodecState::Ready));
    let old=record(&budget,E,1,&[0,0]);
    let addr=old.payload().as_slice().as_ptr();
    let error=dec.push(old).unwrap_err();
    assert_eq!(error.error.kind,ErrorKind::InvalidState);
    assert_eq!(error.input.payload().as_slice().as_ptr(),addr);
    drop(error);
    drop(pool);
    assert_eq!(budget.used(),0);
}

#[test]
fn failed_paths_neither_commit_header_nor_consume_packet() {
    let budget=MemoryBudget::new(16);
    let mut queue=PacketQueue::new(S,E,1,2).unwrap();
    let mut bad=record(&budget,E,1,&[9,8,7]);
    let addr=bad.payload().as_slice().as_ptr();
    assert!(bad.rescale_timing_exact(tb(1)).is_err());
    assert_eq!((bad.pts(),bad.duration()),(stamp(1,24000),stamp(1,24000)));
    let error=queue.push(bad).unwrap_err();
    assert_eq!(error.error.kind,ErrorKind::ResourceLimit);
    assert_eq!(error.input.payload().as_slice().as_ptr(),addr);
    assert!(queue.pop().is_none());
    let mut dec=GuardedDecoder::new(S,E,Box::new(One::new(expand,&budget)));
    let error=dec.push(error.input).unwrap_err();
    assert_eq!(error.error.kind,ErrorKind::InvalidData);
    assert_eq!(error.input.payload().as_slice().as_ptr(),addr);
    assert_eq!(dec.state(),CodecState::Failed);
    drop(error);
    dec.reset(Epoch(5)).unwrap();
    assert!(matches!(dec.pull().unwrap(),PullOutcome::NeedInput));
    assert_eq!(budget.used(),0);
}
