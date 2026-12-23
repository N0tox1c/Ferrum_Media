#![forbid(unsafe_code)]

//! Unqualified draft core contracts. This crate does not implement a codec,
//! a demuxer, a player, or an FFmpeg-compatible runtime.

pub mod error;
pub mod ids;
pub mod time;
pub mod buffer;
pub mod packet;
pub mod frame;
pub mod codec;
pub mod registry;

pub use error::{MediaError, ErrorKind, Result};
pub use ids::{Epoch, StreamId, TrackId, NodeId};
pub use time::{TimeBase, Timestamp, Rounding};
pub use buffer::{BudgetStats, MemoryBudget, SharedBytes};
pub use packet::Packet;
pub use frame::Frame;

pub mod stream;
pub use stream::StreamDesc;

pub mod layout;
pub mod timeline;
pub mod topology;
pub mod provider;
pub mod pool;
pub use pool::{BufferPool, BufferWriter, PoolStats};

pub mod cancellation;
pub mod params;

pub mod subtitle;

pub mod edit;

pub mod options;

pub mod video_meta;

pub mod hardware;

pub mod geometry;

pub mod caps;

pub mod wrap;

pub mod metadata_transform;

pub mod trim;

pub mod session;

pub mod time_math;

pub mod provenance;

pub mod bit_cursor;

pub mod channel_map;

pub mod side_semantics;

pub mod format_desc;

pub mod audio_continuity;

pub mod audio_join;

pub mod packet_queue;
pub mod stream_contract;

pub mod resource_telemetry;
