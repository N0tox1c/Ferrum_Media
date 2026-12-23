mod parser{#[derive(Debug)]pub struct Feed{pub consumed:usize,pub packet_ready:bool}}
#[path="/workspace/scratch/1d9c1485472d/ferrum-media/drafts/r03/src/ac3_parser.rs"] mod ac3_parser;
use ac3_parser::Ac3Parser; use fm_core::{StreamId,Epoch,MemoryBudget,cancellation::CancellationSource,codec::PullOutcome};
fn main(){
for rate in [32000,44100,48000]{
let bytes=std::fs::read(format!("/tmp/fm-ac3/{rate}.ac3")).unwrap();
let sizes=std::fs::read_to_string(format!("/tmp/fm-ac3/{rate}.sizes")).unwrap();
let expected=sizes.lines().map(|x|x.parse::<usize>().unwrap()).collect::<Vec<_>>();
for step in [1,5,7,128,10000]{let mut p=Ac3Parser::new(StreamId(0),Epoch(1),Some(17),MemoryBudget::new(65536));
let t=CancellationSource::new(None).token();let mut offset=0;let mut index=0;
for chunk in bytes.chunks(step){let mut pending=chunk;while !pending.is_empty(){let f=p.feed(pending,&t).unwrap();pending=&pending[f.consumed..];
if f.packet_ready{let PullOutcome::Item(frame)=p.pull(&t).unwrap() else{panic!()};let n=expected[index];assert_eq!((frame.header.frame_bytes,frame.header.sample_rate,frame.header.channels,frame.epoch_byte_offset),(n,rate,2,offset as u64));assert_eq!(frame.packet.payload().as_slice(),&bytes[offset..offset+n]);assert_eq!(frame.packet.pts().unwrap().ticks(),17+1536*index as i64);offset+=n;index+=1;}}}
p.finish(&t).unwrap();assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));assert_eq!((index,offset),(expected.len(),bytes.len()));}println!("{rate} Hz: {} packets x 5 chunkings verified",expected.len());}}
