use fm_core::{Epoch, ErrorKind, Frame, MemoryBudget, Packet, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::codec::{CodecGuard, PullOutcome, PushOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, PcmLayout};
use fm_core::packet::{PacketHeader, PacketAnnotations};

#[test]
fn packet_frame_backpressure_and_reset_preserve_ownership() {
    let budget = MemoryBudget::new(8);
    let stream = StreamId(4);
    let epoch = Epoch(1);
    let pts = Timestamp::new(-2, TimeBase::new(1, 48_000).unwrap());
    let bytes = SharedBytes::copy_from_slice(&budget, &[1,0,2,0]).unwrap();
    let first = Packet::new(stream, epoch, bytes.clone(), PacketHeader{pts:Some(pts),..PacketHeader::default()},PacketAnnotations::default()).unwrap();
    let frame = Frame::Audio(AudioFrame::new(stream,epoch,Some(pts),AudioDesc{rate:48_000,channels:ChannelLayout::Mono,samples_per_channel:2,packing:PcmLayout::Interleaved},bytes).unwrap());
    let mut guard = CodecGuard::new(stream, epoch);
    // Intentional SPI-only simulation: A was accepted before output A becomes available.
    assert!(matches!(guard.push(first, |_|Ok(SubmitStatus::Accepted)).unwrap(),PushOutcome::Accepted));
    let packet=Packet::new(stream,epoch,SharedBytes::copy_from_slice(&budget,&[3,0,4,0]).unwrap(),PacketHeader{pts:Some(pts),..PacketHeader::default()},PacketAnnotations::default()).unwrap();
    let before=packet.payload().as_slice().as_ptr();
    let returned=match guard.push(packet, |_| Ok(SubmitStatus::NeedOutput)).unwrap() {
        PushOutcome::NeedOutput(p)=>p,
        PushOutcome::Accepted=>panic!("input must remain owned"),
    };
    assert_eq!(before,returned.payload().as_slice().as_ptr());
    assert_eq!(returned.pts(),Some(pts));
    let out=match guard.pull(||Ok(PullOutcome::Item(frame))).unwrap() {
        PullOutcome::Item(f)=>f,
        _=>panic!("expected frame"),
    };
    assert_eq!(out.pts(),Some(pts));
    assert_eq!(budget.used(),8);
    assert!(matches!(guard.push(returned, |_|Ok(SubmitStatus::Accepted)).unwrap(),PushOutcome::Accepted));
    assert_eq!(budget.used(),4);
    drop(out);
    assert_eq!(budget.used(),0);
    guard.finish(||Ok(())).unwrap();
    assert!(matches!(guard.pull::<Frame>(||Ok(PullOutcome::Eof)).unwrap(),PullOutcome::Eof));
    guard.reset(epoch.next().unwrap(), |_|Ok(())).unwrap();
    let packet=Packet::new(stream,epoch,SharedBytes::copy_from_slice(&budget,&[]).unwrap(),PacketHeader::default(),PacketAnnotations::default()).unwrap();
    assert_eq!(guard.check_input(&packet).unwrap_err().kind,ErrorKind::InvalidState);
}

#[test]
fn pooled_packet_and_frame_keep_slot_until_last_reader() {
    use fm_core::{BufferPool, StreamDesc};
    use fm_core::registry::MediaKind;
    use fm_core::topology::{ContainerDesc, StreamRef, SetKind};
    let budget=MemoryBudget::new(4);
    let pool=BufferPool::new(&budget,4,1).unwrap();
    let mut writer=pool.acquire(4).unwrap();
    writer.as_mut_slice().copy_from_slice(&[1,0,2,0]);
    let ptr=writer.as_slice().as_ptr();
    let data=writer.freeze();
    let (stream,epoch)=(StreamId(1),Epoch(2));
    let desc=StreamDesc::new(stream,epoch,MediaKind::Audio,"pcm_s16le",Default::default()).unwrap();
    let mut topology=ContainerDesc::new(epoch,None,Default::default()).unwrap();
    let reference=StreamRef::from(&desc);
    topology.add_stream(desc).unwrap();
    topology.add_set(1,SetKind::Program,&[reference],Default::default()).unwrap();
    let packet=Packet::new(stream,epoch,data.clone(),PacketHeader::default(),PacketAnnotations::default()).unwrap();
    let frame=AudioFrame::new(stream,epoch,None,AudioDesc{rate:48_000,channels:ChannelLayout::Mono,samples_per_channel:2,packing:PcmLayout::Interleaved},data).unwrap();
    assert_eq!(frame.bytes().as_ptr(),ptr);
    assert_eq!(frame.sample(0,1).unwrap(),2);
    assert_eq!(packet.payload().as_slice().as_ptr(),ptr);
    drop(packet);assert!(pool.acquire(1).is_err());
    drop(frame);assert_eq!(pool.idle(),1);
    let next=pool.acquire(4).unwrap();
    assert_eq!(next.as_slice(),&[0,0,0,0]);
    drop(pool);assert_eq!(budget.used(),4);
    drop(next);assert_eq!(budget.used(),0);
}

#[test]
fn subtitle_frame_preserves_stream_epoch_and_shared_text(){
    use fm_core::subtitle::{CueText,CueBody,SubtitleCue,TextFormat};
    use fm_core::frame::FrameAnnotations;
    let budget=MemoryBudget::new(5);
    let text=CueText::from_utf8(TextFormat::Plain,&budget,b"hello").unwrap();
    let pts=Timestamp::new(-1,TimeBase::new(1,1000).unwrap());
    let f=Frame::Subtitle(SubtitleCue::new(StreamId(4),Epoch(1),Some(pts),CueBody::Text(text),FrameAnnotations::default()));
    let g=CodecGuard::new(StreamId(4),Epoch(1));assert!(g.check_input(&f).is_ok());
    let alias=f.clone();drop(f);assert_eq!(alias.pts(),Some(pts));assert_eq!(alias.duration(),None);
    assert_eq!(budget.used(),5);drop(alias);assert_eq!(budget.used(),0);
}

#[test]
fn trim_plan_and_actual_audio_subview_share_backing_and_exact_pts(){
    use fm_core::trim::{SampleTrim,TrimResult};
    use fm_core::frame::{AudioSliceTags,FrameAnnotations};
    let budget=MemoryBudget::new(8);
    let data=SharedBytes::copy_from_slice(&budget,&[1,0,2,0,3,0,4,0]).unwrap();
    let base=TimeBase::new(1,48_000).unwrap();let epoch=Epoch(8);
    let annotations=FrameAnnotations::new(Some(Timestamp::new(4,base)),Default::default()).unwrap();
    let frame=AudioFrame::with_annotations(StreamId(1),epoch,Some(Timestamp::new(-1,base)),AudioDesc{rate:48_000,channels:ChannelLayout::Mono,samples_per_channel:4,packing:PcmLayout::Interleaved},data,annotations).unwrap();
    let plan=SampleTrim::new(epoch,48_000,4,Some(1),Some(1),Some(-1)).unwrap();
    let TrimResult::Keep(k)=plan.intersect(epoch,0,4).unwrap() else {panic!("expected retained audio")};
    let first=usize::try_from(k.offset_in_block).unwrap();let last=first+usize::try_from(k.count).unwrap();
    let out=frame.slice_samples(first..last,None,AudioSliceTags::RequireNoTags).unwrap();
    assert_eq!(out.bytes(),&[2,0,3,0]);assert_eq!(out.bytes().as_ptr(),frame.bytes()[2..].as_ptr());
    let out=Frame::Audio(out);
    assert_eq!(out.pts(),k.start_pts);assert_eq!(out.duration(),Some(Timestamp::new(2,base)));
    drop(frame);assert_eq!(budget.used(),8);drop(out);assert_eq!(budget.used(),0);
}

#[test]
fn packet_bit_windows_are_bounded_by_the_visible_shared_payload() {
    use fm_core::bit_cursor::{BitCursor, BitOrder};
    let budget = MemoryBudget::new(4);
    let backing = SharedBytes::copy_from_slice(&budget, &[0xff, 0x05, 0xa0, 0xff]).unwrap();
    let payload = backing.slice(1..3).unwrap();
    drop(backing);
    let packet = Packet::new(StreamId(9), Epoch(1), payload, PacketHeader::default(), PacketAnnotations::default()).unwrap();
    {
        let bytes = packet.payload().as_slice();
        let mut reader = BitCursor::new(bytes, BitOrder::MsbFirst).unwrap();
        assert_eq!(reader.read_bits(5).unwrap(), 0);
        let mut field = reader.take_window(6).unwrap();
        assert_eq!(field.read_bits(6).unwrap(), 45);
        assert!(field.read_bits(1).is_err());
        assert_eq!(reader.remaining_bits(), 5);
        assert!(reader.read_bits(6).is_err());
        assert_eq!(reader.read_bits(5).unwrap(), 0);
        assert_eq!(budget.used(), 4);
    }
    drop(packet);
    assert_eq!(budget.used(), 0);
}

#[test]
fn pooled_planar_audio_view_preserves_source_storage_and_order() {
    use fm_core::BufferPool;
    use fm_core::channel_map::ChannelPermutation;
    use fm_core::frame::Speaker;
    let budget = MemoryBudget::new(8);
    let pool = BufferPool::new(&budget, 8, 1).unwrap();
    let mut lease = pool.acquire(8).unwrap();
    lease.as_mut_slice().copy_from_slice(&[1, 0, 2, 0, 3, 0, 4, 0]);
    let frame = AudioFrame::new(
        StreamId(7), Epoch(1), None,
        AudioDesc { rate: 48000, channels: ChannelLayout::Stereo, samples_per_channel: 2, packing: PcmLayout::Planar },
        lease.freeze(),
    ).unwrap();
    let reversed = ChannelLayout::ordered(&[Speaker::FrontRight, Speaker::FrontLeft]).unwrap();
    let plan = ChannelPermutation::new(ChannelLayout::Stereo, reversed).unwrap();
    {
        let view = plan.view(&frame).unwrap();
        assert_eq!(view.layout(), reversed);
        assert_eq!(view.sample_bytes(0, 1).unwrap(), &[4, 0]);
        assert_eq!(view.sample_bytes(1, 0).unwrap().as_ptr(), frame.bytes().as_ptr());
        assert_eq!(frame.desc().channels, ChannelLayout::Stereo);
        assert_eq!(frame.bytes(), &[1, 0, 2, 0, 3, 0, 4, 0]);
        assert!(pool.acquire(8).is_err());
    }
    drop(frame);
    assert_eq!(pool.idle(), 1);
}

#[test]
fn explicit_skip_sample_annotation_preserves_packet_and_foreign_side_data() {
    use fm_core::packet::{SideData, SideDataKind};
    use fm_core::side_semantics::{SkipSamplesV1, SkipReason, SkipLookup, SKIP_SAMPLES_V1, inspect_skip_samples_v1};
    let budget = MemoryBudget::new(23);
    let known = SkipSamplesV1 { leading: 3, trailing: 2, leading_reason: SkipReason::ENCODER_DELAY, trailing_reason: SkipReason(255) };
    let bytes = SharedBytes::copy_from_slice(&budget, &known.to_payload()).unwrap();
    let raw_ptr = bytes.as_slice().as_ptr();
    let mut annotations = PacketAnnotations::default();
    annotations.push_side(SideData { kind: SideDataKind::SkipSamples, data: SharedBytes::copy_from_slice(&budget, &[7, 8]).unwrap() }).unwrap();
    annotations.push_side(SideData { kind: SKIP_SAMPLES_V1, data: bytes }).unwrap();
    let payload = SharedBytes::copy_from_slice(&budget, &[9, 0, 1]).unwrap();
    let pts = Timestamp::new(-3, TimeBase::new(1, 48000).unwrap());
    let packet = Packet::new(StreamId(3), Epoch(7), payload, PacketHeader { pts: Some(pts), ..PacketHeader::default() }, annotations).unwrap();
    let SkipLookup::Present { index, raw, value } = inspect_skip_samples_v1(packet.side_data()) else { panic!("expected declaration"); };
    assert_eq!(index, 1);
    assert_eq!(value, known);
    assert_eq!(raw.data.as_slice().as_ptr(), raw_ptr);
    assert_eq!(packet.side_data()[0].data.as_slice(), &[7, 8]);
    assert_eq!(packet.payload().as_slice(), &[9, 0, 1]);
    assert_eq!(packet.pts(), Some(pts));
    assert_eq!(budget.used(), 23);
    drop(packet);
    assert_eq!(budget.used(), 0);
}

#[test]
fn format_declaration_never_registers_a_muxer_or_demuxer() {
    use fm_core::format_desc::{FormatDesc, DirectionDecl, TimelineSeekDecl};
    use fm_core::provenance::SeekNeed;
    use fm_core::registry::{Capability, Availability, MediaKind, Operation, Provider, RegistryBuilder};
    let decl = FormatDesc::new("fixture", Some("fragmented"), &["fixture"], &["video/x-fixture"],
        DirectionDecl::Unknown, DirectionDecl::Declared { transport_seek: SeekNeed::NotRequired },
        TimelineSeekDecl::Unknown).unwrap();
    let mut registry = RegistryBuilder::new();
    registry.register(Capability::new("fixture_mux".into(), decl.name().into(), vec![],
        MediaKind::Video, Operation::Mux, Provider::NativeRust, "draft".into(), 1, Availability::Planned).unwrap()).unwrap();
    let registry = registry.freeze();
    assert_eq!(registry.list().len(), 1);
    assert_eq!(decl.timeline_seek(), TimelineSeekDecl::Unknown);
    assert_eq!(registry.select(decl.name(), MediaKind::Video, Operation::Mux, None).unwrap_err().kind, ErrorKind::Unsupported);
    assert_eq!(registry.select(decl.name(), MediaKind::Video, Operation::Demux, None).unwrap_err().kind, ErrorKind::Unsupported);
}

#[test]
fn exact_audio_repack_preserves_timing_boundary_and_pcm() {
    use fm_core::BufferPool;
    use fm_core::audio_continuity::{classify_audio_boundary, SpanBasis, AudioBoundary};
    let budget = MemoryBudget::new(32);
    let pool = BufferPool::new(&budget, 8, 2).unwrap();
    let base = TimeBase::new(1, 48000).unwrap();
    let desc = AudioDesc { rate:48000, channels: ChannelLayout::Stereo, samples_per_channel:2, packing:PcmLayout::Interleaved };
    let mut a = AudioFrame::new(StreamId(8), Epoch(1), Some(Timestamp::new(-2,base)), desc,
        SharedBytes::copy_from_slice(&budget,&[1,0,3,0,2,0,4,0]).unwrap()).unwrap();
    let mut b = AudioFrame::new(StreamId(8), Epoch(1), Some(Timestamp::new(0,base)), desc,
        SharedBytes::copy_from_slice(&budget,&[5,0,7,0,6,0,8,0]).unwrap()).unwrap();
    a.repack(PcmLayout::Planar, Some(&pool)).unwrap();
    b.repack(PcmLayout::Planar, Some(&pool)).unwrap();
    assert_eq!(a.bytes(), &[1,0,2,0,3,0,4,0]);
    assert_eq!(b.bytes(), &[5,0,6,0,7,0,8,0]);
    assert_eq!(pool.idle(),0);
    let (a,b)=(Frame::Audio(a),Frame::Audio(b));
    assert_eq!(classify_audio_boundary(&a,&b,SpanBasis::SampleCount).unwrap(), AudioBoundary::Contiguous);
    assert_eq!(classify_audio_boundary(&a,&b,SpanBasis::DeclaredDuration).unwrap(), AudioBoundary::Unknown);
    assert_eq!(a.pts(),Some(Timestamp::new(-2,base)));
    assert_eq!(a.duration(),None);
    drop((a,b));
    assert_eq!(pool.idle(),2);
    drop(pool);
    assert_eq!(budget.used(),0);
}
