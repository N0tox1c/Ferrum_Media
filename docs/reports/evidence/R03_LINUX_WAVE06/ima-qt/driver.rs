use fm_core::{Epoch,Frame,MemoryBudget,Packet,SharedBytes,StreamDesc,StreamId,TimeBase,Timestamp};
use fm_core::codec::{Decoder,Encoder,PullOutcome,PushOutcome};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::provider::{CatalogBuilder,BackendPolicy,Direction,Instance,OpenConfig};
use fm_core::registry::{MediaKind,Provider};
use fm_core::stream::StreamOptions;
use std::io::{self,Read,Write};
fn main(){
 let args:Vec<_>=std::env::args().skip(1).collect();let channels:u16=args[1].parse().unwrap();let rate=8000;let ch=channels as usize;
 let base=TimeBase::new(1,rate).unwrap();let ts=|v|Some(Timestamp::new(v,base));let id=StreamId(0);let e=Epoch(0);
 let desc=StreamDesc::new(id,e,MediaKind::Audio,"adpcm_ima_qt",StreamOptions{time_base:Some(base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(channels),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()}).unwrap();
 let dir=if args[0]=="encode"{Direction::Encode}else{Direction::Decode};
 let budget=MemoryBudget::new(1024);
 let mut b=CatalogBuilder::new();ima_qt_check::ima_qt::register(&mut b,&budget).unwrap();
 let cfg=OpenConfig::new(desc,dir,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
 let cat=b.freeze();let open=cat.select(&cfg).unwrap().open().unwrap();
 let mut input=vec![];io::stdin().read_to_end(&mut input).unwrap();let mut out=vec![];
 match open.instance{
  Instance::Decode(mut d)=>{assert_eq!(input.len()%(34*ch),0); for (i,p) in input.chunks_exact(34*ch).enumerate(){
    let pkt=Packet::new(id,e,SharedBytes::copy_from_slice(&budget,p).unwrap(),PacketHeader{pts:ts(i as i64*64),duration:ts(64),..Default::default()},Default::default()).unwrap();assert!(matches!(d.push(pkt),Ok(PushOutcome::Accepted)));
    let PullOutcome::Item(frame)=d.pull().unwrap()else{panic!()};assert_eq!(frame.pts(),ts(i as i64*64));assert_eq!(frame.duration(),ts(64));
    let Frame::Audio(a)=frame else{panic!()};out.extend_from_slice(a.bytes());
  }d.finish().unwrap();assert!(matches!(d.pull().unwrap(),PullOutcome::Eof));}
  Instance::Encode(mut enc)=>{assert_eq!(input.len()%(128*ch),0);for (i,p) in input.chunks_exact(128*ch).enumerate(){
    let a=AudioFrame::with_typed_annotations(id,e,ts(i as i64*64),AudioDesc{rate,channels:if ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:64,packing:PcmLayout::Interleaved},SampleId::S16Le,SharedBytes::copy_from_slice(&budget,p).unwrap(),FrameAnnotations::new(ts(64),Default::default()).unwrap()).unwrap();
    assert!(matches!(enc.push(Frame::Audio(a)),Ok(PushOutcome::Accepted)));let PullOutcome::Item(pkt)=enc.pull().unwrap()else{panic!()};assert_eq!(pkt.duration(),ts(64));assert_eq!(pkt.pts(),ts(i as i64*64));out.extend_from_slice(pkt.payload().as_slice());
  }enc.finish().unwrap();assert!(matches!(enc.pull().unwrap(),PullOutcome::Eof));}
 }
 assert_eq!(budget.used(),0);io::stdout().write_all(&out).unwrap()
}
