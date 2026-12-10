//! What can go wrong.

use core::fmt;

use crate::types::{JxrError, JxrErrorKind};

/// Why a decode failed. Every input, however malformed, gives one of these, never a panic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// Not a JPEG XR file: no TIFF-like container (`II\xBC`) nor `WMPHOTO` codestream.
    InvalidSignature,
    /// The data ends before what its headers announce.
    TruncatedData,
    /// The headers or the coded data break the syntax of T.832.
    CorruptData,
    /// A valid stream this decoder does not decode (pixel format, profile, output asked for).
    Unsupported,
    /// The options ask for what the image cannot give (a region outside it, a sample type that
    /// does not match the image).
    InvalidRequest,
    /// The output buffer or its stride is too small.
    InvalidBufferSize,
    /// The image is larger than [`crate::Limits`] allows.
    LimitExceeded,
    /// A size or an offset does not fit the arithmetic of the target.
    Overflow,
    /// An allocation failed.
    OutOfMemory,
    /// A bug: an invariant of the decoder does not hold.
    Internal,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidSignature => "not a JPEG XR file",
            Self::TruncatedData => "data ends early",
            Self::CorruptData => "corrupt data",
            Self::Unsupported => "unsupported kind of JPEG XR",
            Self::InvalidRequest => "invalid decode request",
            Self::InvalidBufferSize => "invalid buffer size",
            Self::LimitExceeded => "image larger than the limits",
            Self::Overflow => "arithmetic overflow",
            Self::OutOfMemory => "out of memory",
            Self::Internal => "internal error",
        })
    }
}

impl std::error::Error for Error {}

/// The result of the functions of this crate.
pub type Result<T> = core::result::Result<T, Error>;

impl From<JxrError> for Error {
    fn from(error: JxrError) -> Self {
        match error.kind {
            JxrErrorKind::Truncated => Self::TruncatedData,
            JxrErrorKind::InvalidSyntax => Self::CorruptData,
            JxrErrorKind::Unsupported
            | JxrErrorKind::BackendUnavailable
            | JxrErrorKind::DeviceFailure => Self::Unsupported,
            JxrErrorKind::LimitExceeded { .. } => Self::LimitExceeded,
            JxrErrorKind::ArithmeticOverflow => Self::Overflow,
            JxrErrorKind::BufferTooSmall { .. } => Self::InvalidBufferSize,
            JxrErrorKind::InvalidRequest => Self::InvalidRequest,
            JxrErrorKind::InternalInvariant => {
                #[cfg(debug_assertions)]
                eprintln!("internal: {}", error.operation);
                Self::Internal
            }
        }
    }
}

impl From<std::collections::TryReserveError> for Error {
    fn from(_: std::collections::TryReserveError) -> Self {
        Self::OutOfMemory
    }
}

impl From<crate::native::NativeError> for Error {
    fn from(error: crate::native::NativeError) -> Self {
        use crate::native::NativeError as N;
        match error {
            N::InvalidSignature => Self::InvalidSignature,
            N::Truncated { .. } | N::RangeOutsideInput { .. } => Self::TruncatedData,
            N::Unsupported { .. } => Self::Unsupported,
            N::IntegerOverflow { .. } => Self::Overflow,
            _ => Self::CorruptData,
        }
    }
}
