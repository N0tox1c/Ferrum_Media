#![forbid(unsafe_code)]

pub mod error;

pub(crate) mod bitstream;
pub(crate) mod colorspace;
pub(crate) mod config;
pub(crate) mod crc;
pub(crate) mod decoder;
pub(crate) mod encoder;
pub(crate) mod frame;
pub(crate) mod geometry;
pub(crate) mod golomb;
pub mod params;
pub(crate) mod predict;
pub(crate) mod quant;
pub(crate) mod range;
pub(crate) mod slice;

pub use decoder::Decoder;
pub use encoder::{Encoder, SliceTermination};
pub use error::{Error, Result};
pub use frame::{Frame, Plane};
pub use params::{Format, Parameters};
