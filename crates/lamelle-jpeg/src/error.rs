use core::fmt;
use std::collections::TryReserveError;

/// Why a file could not be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The data does not start with an SOI marker.
    InvalidSignature,
    UnknownMarker,
    MarkerOutOfPlace,
    InvalidLength,
    InvalidFrame,
    InvalidScan,
    InvalidTable,
    MissingTable,
    InvalidRestartInterval,
    InvalidCoefficient,
    MissingScan,
    TooManyScans,
    /// A valid JPEG file of a kind this decoder does not read (12-bit, some sampling factors).
    Unsupported,
    InvalidSize,
    InvalidBufferSize,
    /// Memory was refused.
    OutOfMemory,
    /// For what the types allow and the code rules out.
    Internal,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidSignature => "not a JPEG file",
            Self::UnknownMarker => "unknown marker",
            Self::MarkerOutOfPlace => "marker out of place",
            Self::InvalidLength => "invalid segment length",
            Self::InvalidFrame => "invalid frame header",
            Self::InvalidScan => "invalid scan header",
            Self::InvalidTable => "invalid table",
            Self::MissingTable => "missing table",
            Self::InvalidRestartInterval => "invalid restart interval",
            Self::InvalidCoefficient => "coefficient out of range",
            Self::MissingScan => "component without a scan",
            Self::TooManyScans => "too many scans",
            Self::Unsupported => "unsupported kind of JPEG",
            Self::InvalidSize => "invalid image size",
            Self::InvalidBufferSize => "invalid buffer size",
            Self::OutOfMemory => "out of memory",
            Self::Internal => "internal error",
        })
    }
}

impl core::error::Error for Error {}

impl From<TryReserveError> for Error {
    fn from(_: TryReserveError) -> Self {
        Self::OutOfMemory
    }
}

pub type Result<T, E = Error> = core::result::Result<T, E>;
