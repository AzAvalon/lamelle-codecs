//! What a decode produces, and the bounds it keeps to.

use crate::types::Rect;

/// The order of the channels of each output pixel. The sample type is that of the buffer:
/// `u8` for [`crate::Decoder::decode_into`], `u16` for [`crate::Decoder::decode_into_u16`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[derive(Default)]
pub enum PixelFormat {
    /// The image's own order: [`crate::Header::format`].
    #[default]
    Native,
    /// One channel.
    Gray,
    /// Gray then alpha.
    GrayAlpha,
    /// Red, green, blue.
    Rgb,
    /// Blue, green, red: the order of Zeiss CZI tiles.
    Bgr,
    /// Red, green, blue, alpha.
    Rgba,
    /// Blue, green, red, alpha.
    Bgra,
}

/// The size of the decoded picture against the full image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Scale {
    /// Every pixel.
    #[default]
    Full,
    /// One pixel of 4 × 4: the DC and low-pass bands only (frequency-mode streams).
    Quarter,
    /// One pixel of 16 × 16: the DC band only (frequency-mode streams).
    Sixteenth,
}

impl Scale {
    /// 1, 4 or 16.
    #[must_use]
    pub const fn denominator(self) -> u32 {
        match self {
            Self::Full => 1,
            Self::Quarter => 4,
            Self::Sixteenth => 16,
        }
    }
}

/// Bounds on what a decode may take, checked from the headers before the decode allocates for the
/// image. Reading the headers takes memory in proportion to the input, before these are checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Most pixels of the full image (width × height).
    pub max_pixels: u64,
    /// Most bytes of each of the two largest needs of a decode, checked one by one: the decoded
    /// picture (the output, and as much again in the [`crate::Decoder`] when the rows of the
    /// caller's buffer are not contiguous), and the coefficients of the tiles the decode reads.
    /// The rows of samples a decode works on, a few for each strip, are not counted.
    pub max_memory: u64,
}

impl Default for Limits {
    /// 1 Gpx and 1 GiB.
    fn default() -> Self {
        Self {
            max_pixels: 1 << 30,
            max_memory: 1 << 30,
        }
    }
}

/// A rectangle of the image, in pixels of the full image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Region {
    /// Left column.
    pub x: u32,
    /// Top row.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl From<Region> for Rect {
    fn from(region: Region) -> Self {
        Self {
            x: region.x,
            y: region.y,
            w: region.width,
            h: region.height,
        }
    }
}

/// How to decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DecodeOptions {
    /// The channels of each output pixel.
    pub format: PixelFormat,
    /// Full size, a quarter or a sixteenth.
    pub scale: Scale,
    /// A part of the image only (full-image coordinates); at a reduced scale, the output covers
    /// the scaled pixels that this rectangle touches.
    pub region: Option<Region>,
    /// The bounds of the decode.
    pub limits: Limits,
}
