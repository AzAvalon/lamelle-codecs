//! Typed decoded host storage.

use crate::types::{PixelFormat, StorageKind};

/// Mutable caller-owned storage for the supported output representations.
pub enum DecodedSamplesMut<'a> {
    /// Unsigned eight-bit samples.
    U8(&'a mut [u8]),
    /// Unsigned sixteen-bit samples.
    U16(&'a mut [u16]),
}

impl core::fmt::Debug for DecodedSamplesMut<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("DecodedSamplesMut")
            .field("storage_kind", &self.storage_kind())
            .field("elements", &self.len())
            .finish_non_exhaustive()
    }
}

impl DecodedSamplesMut<'_> {
    /// Native storage kind of these samples.
    #[must_use]
    pub const fn storage_kind(&self) -> StorageKind {
        match self {
            Self::U8(_) => StorageKind::U8,
            Self::U16(_) => StorageKind::U16,
        }
    }

    /// Whether this storage variant exactly represents `format`.
    #[must_use]
    pub const fn matches_format(&self, format: PixelFormat) -> bool {
        matches!(
            (self, format),
            (Self::U8(_), PixelFormat::U8(_)) | (Self::U16(_), PixelFormat::U16(_))
        )
    }

    /// Number of samples.
    #[must_use]
    pub const fn len(&self) -> usize {
        match self {
            Self::U8(values) => values.len(),
            Self::U16(values) => values.len(),
        }
    }
}

/// Byte-based description of one output plane within [`DecodedSamples`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlaneDescriptor {
    pub byte_offset: usize,
    pub row_stride_bytes: usize,
    pub width: u32,
    pub height: u32,
    /// Number of channels interleaved within this plane.
    pub channels: u16,
}
