use core::fmt;
use std::collections::TryReserveError;

/// Why a frame could not be decoded. The names follow zstd's `ZSTD_ErrorCode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Error {
    /// The data starts with no frame and no skippable frame.
    PrefixUnknown,
    /// A reserved bit is set in a frame header, or a skippable frame is too long.
    FrameParameterUnsupported,
    /// The window of a frame is over the limit ([`crate::Limits::max_window_log`]).
    WindowTooLarge,
    /// The frame is damaged.
    CorruptionDetected,
    /// The content does not match the checksum of the frame, or the data ends inside the checksum.
    ChecksumWrong,
    LiteralsHeaderWrong,
    /// A block repeats a Huffman table that no block before it had.
    DictionaryCorrupted,
    /// The frame needs a dictionary, which this decoder does not take.
    DictionaryWrong,
    /// Memory was refused.
    MemoryAllocation,
    /// The content is longer than the output buffer, or than [`crate::Limits::max_output`].
    DstSizeTooSmall,
    /// The data ends inside a frame (inside its checksum: [`Error::ChecksumWrong`], as in
    /// libzstd), or the frame is longer than its blocks say.
    SrcSizeWrong,
    /// For what the types allow and the code rules out.
    Internal,
}

impl Error {
    /// zstd's name for the error, such as `ZSTD_error_corruption_detected`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::PrefixUnknown => "ZSTD_error_prefix_unknown",
            Self::FrameParameterUnsupported => "ZSTD_error_frameParameter_unsupported",
            Self::WindowTooLarge => "ZSTD_error_frameParameter_windowTooLarge",
            Self::CorruptionDetected => "ZSTD_error_corruption_detected",
            Self::ChecksumWrong => "ZSTD_error_checksum_wrong",
            Self::LiteralsHeaderWrong => "ZSTD_error_literals_headerWrong",
            Self::DictionaryCorrupted => "ZSTD_error_dictionary_corrupted",
            Self::DictionaryWrong => "ZSTD_error_dictionary_wrong",
            Self::MemoryAllocation => "ZSTD_error_memory_allocation",
            Self::DstSizeTooSmall => "ZSTD_error_dstSize_tooSmall",
            Self::SrcSizeWrong => "ZSTD_error_srcSize_wrong",
            Self::Internal => "ZSTD_error_GENERIC",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::PrefixUnknown => "unknown frame descriptor",
            Self::FrameParameterUnsupported => "unsupported frame parameter",
            Self::WindowTooLarge => "frame requires too much memory for decoding",
            Self::CorruptionDetected => "data corruption detected",
            Self::ChecksumWrong => "restored data doesn't match checksum",
            Self::LiteralsHeaderWrong => {
                "header of literals' block doesn't respect format specification"
            }
            Self::DictionaryCorrupted => "dictionary is corrupted",
            Self::DictionaryWrong => "dictionary mismatch",
            Self::MemoryAllocation => "allocation error: not enough memory",
            Self::DstSizeTooSmall => "destination buffer is too small",
            Self::SrcSizeWrong => "src size is incorrect",
            Self::Internal => "internal error",
        })
    }
}

impl core::error::Error for Error {}

impl From<TryReserveError> for Error {
    fn from(_: TryReserveError) -> Self {
        Self::MemoryAllocation
    }
}

pub type Result<T, E = Error> = core::result::Result<T, E>;
