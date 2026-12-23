#![forbid(unsafe_code)]
use fm_core::{StreamId,Epoch,MemoryBudget,codec::PullOutcome,cancellation::CancellationSource};
use std::io::Read;
pub const MAX_PACKET_BYTES:usize=4096;
#[path="/workspace/scratch/1d9c1485472d/ferrum-media/drafts/r03/src/parser.rs"] mod parser;
#[path="/workspace/scratch/1d9c1485472d/ferrum-media/drafts/r03/src/mpeg_audio.rs"] mod mpeg_audio;
fn main(){
 let mut input=Vec::new();std::io::stdin().read_to_end(&mut input).unwrap();
 let t=CancellationSource::new(None).token();
 let mut p=mpeg_audio::MpegAudioParser::new(StreamId(3),Epoch(17),Some(0),MemoryBudget::new(4096));
 for mut chunk in input.chunks(7) {while !chunk.is_empty(){let f=p.feed(chunk,&t).unwrap();chunk=&chunk[f.consumed..];
 if f.packet_ready{let PullOutcome::Item(v)=p.pull(&t).unwrap() else{panic!()};let h=v.header;
 print!("{} {} {} {} {} {} {} {} {:?} ",v.epoch_byte_offset,h.frame_bytes,h.sample_rate,h.channels,
    h.samples_per_frame,v.packet.pts().unwrap().ticks(),v.packet.duration().unwrap().ticks(),h.bitrate_kbps,h.version);
 for b in v.packet.payload().as_slice(){print!("{:02x}",b);}println!();}}}
 p.finish(&t).unwrap();assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
}
