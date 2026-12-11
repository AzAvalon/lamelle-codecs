//! How to decode: the limits, and whether checksums are verified.

use crate::format::WINDOW_LOG_LIMIT_DEFAULT;

/// The most a stream may take, checked from its headers before anything is allocated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Limits {
    /// The largest window, as a power of two, that a frame may declare where the decoder would
    /// keep a copy of the window ([`crate::Decoder::decode_prefix_into`]). 27 (128 MiB) by
    /// default, as in zstd's streaming decoder. [`crate::Decoder::decode_into`] keeps none: the
    /// caller's buffer is the window.
    pub max_window_log: u32,
    /// Bytes of content, whatever room the buffer has: more is
    /// [`crate::Error::DstSizeTooSmall`] for [`crate::Decoder::decode_into`] and
    /// [`crate::Decoder::decode_to_vec`], while [`crate::Decoder::decode_prefix_into`] stops there
    /// as at the end of its buffer. No limit by default.
    pub max_output: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Limits {
    const DEFAULT: Self = Self {
        max_window_log: WINDOW_LOG_LIMIT_DEFAULT,
        max_output: usize::MAX,
    };

    #[must_use]
    pub const fn with_max_window_log(mut self, log: u32) -> Self {
        self.max_window_log = log;
        self
    }

    #[must_use]
    pub const fn with_max_output(mut self, bytes: usize) -> Self {
        self.max_output = bytes;
        self
    }
}

/// How the [`crate::Decoder`] decodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct DecodeOptions {
    /// Frames that have a checksum have it compared with their content. On by default.
    pub verify_checksum: bool,
    pub limits: Limits,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl DecodeOptions {
    /// Checksums verified, the default limits.
    pub const fn new() -> Self {
        Self {
            verify_checksum: true,
            limits: Limits::DEFAULT,
        }
    }

    #[must_use]
    pub const fn with_verify_checksum(mut self, verify: bool) -> Self {
        self.verify_checksum = verify;
        self
    }

    #[must_use]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }
}
