#![forbid(unsafe_code)]
//! Isolated R03 native-codec preparation. No release or parity claim.
use fm_core::{MemoryBudget, Result};
use fm_core::provider::{Catalog,CatalogBuilder};
pub mod pcm;
pub mod g711;
pub mod ima;
pub mod adts;
pub mod parser;
pub const MAX_PACKET_BYTES:usize=4096;
pub fn catalog(budget:&MemoryBudget)->Result<Catalog>{
    let mut b=CatalogBuilder::new();
    pcm::register(&mut b,budget)?;
    g711::register(&mut b,budget)?;
    ima::register(&mut b,budget)?;
    ima_encode::register(&mut b,budget)?;
    flac::register(&mut b,budget)?;
    msadpcm::register(&mut b,budget)?;
    tta::register(&mut b,budget)?;
    ima_qt::register(&mut b,budget)?;
    alac::register(&mut b,budget)?;
    text_subtitle::register(&mut b,budget)?;
    mpeg_audio_decode::register(&mut b,budget)?;
    aac_decode::register(&mut b,budget)?;
    vorbis_decode::register(&mut b,budget)?;
    rawvideo::register(&mut b,budget)?;
    video::register_images(&mut b,budget)?;
    Ok(b.freeze())
}

pub mod bsf;
pub mod video;
pub mod rawvideo;
pub mod pnm;
pub mod bmp;
pub mod qoi;
pub mod h264;
pub const MAX_VIDEO_BYTES:usize=16*1024*1024;
pub const MAX_CODED_VIDEO_BYTES:usize=24*1024*1024;
pub mod zlib;
pub mod png;
pub mod flac;
pub mod flac_decode;
pub mod flac_encode;
pub mod ima_encode;
pub const MAX_FLAC_FRAME_BYTES:usize=64*1024;
pub const MAX_FLAC_BLOCK_FRAMES:usize=4096;
pub mod msadpcm;
pub mod tga;
pub mod gif;
pub mod tiff;
pub mod hevc;
pub mod sgi;
pub mod pcx;
pub mod mpeg_audio;
pub mod mpeg2_extra;
pub mod tta;
pub mod jpeg_encode;
pub mod jpeg_decode;
pub mod ima_qt;
pub mod alac;
pub mod text_subtitle;
pub mod mpeg_audio_decode;
pub mod aac_decode;
pub mod vorbis_decode;
pub mod ac3_parser;
