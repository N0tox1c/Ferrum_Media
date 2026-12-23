use fm_core::{StreamId,StreamDesc,Epoch,MemoryBudget,Packet,SharedBytes,TimeBase,Frame};
use fm_core::params::{CodecParams,AudioParams,MediaParams};use fm_core::layout::{SampleId,SamplePacking};
use fm_core::stream::StreamOptions;use fm_core::registry::{MediaKind,Provider};
use fm_core::provider::{CatalogBuilder,OpenConfig,Direction,BackendPolicy,Instance};use fm_core::codec::{Decoder,PushOutcome,PullOutcome};
fn main(){
let v:Vec<_>=std::env::args().collect();let name=&v[1];let rate=v[2].parse::<u32>().unwrap();
let stream=StreamDesc::new(StreamId(3),Epoch(1),MediaKind::Audio,name,StreamOptions{
time_base:Some(TimeBase::new(1,rate).unwrap()),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(2),sample_id:Some(SampleId::F32Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()}).unwrap();
let c=OpenConfig::new(stream,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
let mut b=CatalogBuilder::new();let bud=MemoryBudget::new(32768);fm_r03_draft::mpeg_audio_decode::register(&mut b,&bud).unwrap();
let cat=b.freeze();let Instance::Decode(mut d)=cat.select(&c).unwrap().open().unwrap().instance else{panic!()};
let bytes=std::fs::read(&v[3]).unwrap();let mut data=bytes.as_slice();let mut out=vec![];
while !data.is_empty(){let n=if name=="mp1"{136}else{fm_r03_draft::mpeg_audio::MpegAudioHeader::parse(data).unwrap().frame_bytes};
let p=Packet::new(StreamId(3),Epoch(1),SharedBytes::copy_from_slice(&bud,&data[..n]).unwrap(),Default::default(),Default::default()).unwrap();assert!(matches!(d.push(p),Ok(PushOutcome::Accepted)));
let PullOutcome::Item(Frame::Audio(a))=d.pull().unwrap()else{panic!()};out.extend_from_slice(a.bytes());data=&data[n..];}
std::fs::write(&v[4],out).unwrap();
}
