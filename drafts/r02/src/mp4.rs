//! Bounded non-fragmented, unencrypted ISO BMFF stream-copy trimming draft.
//! No FFmpeg dependency. All times are integral ticks with explicit timescales.
use std::io::{Read,Seek,Write};
pub type Result<T> = std::result::Result<T,String>;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind { Video, Audio }
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sample { pub offset: u64, pub size: u32, pub dts: u64, pub duration: u32, pub cts_offset: i64, pub sync: bool }
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Edit { pub segment_duration: u64, pub media_time: i64 }
#[derive(Clone, Debug)]
pub struct Track { pub id: u32, pub kind: Kind, pub timescale: u32, pub width: u32, pub height: u32, pub stsd: Vec<u8>, pub samples: Vec<Sample>, pub edits: Vec<Edit> }
#[derive(Clone, Debug)]
pub struct Movie { pub timescale: u32, pub duration: u64, pub tracks: Vec<Track> }
#[derive(Clone, Debug)]
pub struct TrackPlan { pub track_index: usize, pub first: usize, pub end: usize, pub media_time: i64, pub empty_duration: u64, pub segment_duration: u64 }
#[derive(Clone, Debug)]
pub struct ClipPlan { pub movie_timescale: u32, pub actual_start: u64, pub duration: u64, pub tracks: Vec<TrackPlan> }
#[path="mp4_parse.rs"] pub mod parse;
#[path="mp4_trim.rs"] pub mod trim;
#[path="mp4_write.rs"] pub mod write;
pub fn clip<R:Read+Seek,W:Write>(input:&mut R,output:&mut W,start_ms:u64,duration_ms:u64)->Result<ClipPlan>{
 let movie=parse::read_movie(input)?;
 let plan=trim::plan(&movie,start_ms,duration_ms)?;
 write::write_clip(input,output,&movie,&plan)?;
 Ok(plan)
}
