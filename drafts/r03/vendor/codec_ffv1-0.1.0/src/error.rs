use core::fmt;

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    InvalidBitstream(&'static str),
    Truncated,
    Unsupported(&'static str),
    CrcMismatch,
    InvalidArgument(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidBitstream(why) => write!(f, "invalid FFV1 bitstream: {why}"),
            Error::Truncated => write!(f, "FFV1 bitstream ended unexpectedly"),
            Error::Unsupported(what) => write!(f, "unsupported FFV1 feature: {what}"),
            Error::CrcMismatch => write!(f, "FFV1 CRC parity check failed"),
            Error::InvalidArgument(why) => write!(f, "invalid argument: {why}"),
        }
    }
}

impl std::error::Error for Error {}
