//! What the frame header and the markers before the first scan say.

use crate::syntax::frame::{ColorSpace, Frame, Process};

/// How the coefficients or samples are coded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Coding {
    /// Baseline or extended sequential DCT.
    Sequential,
    Progressive,
    Lossless,
}

/// The colour coding of the components, as the file declares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ColorCoding {
    Gray,
    YCbCr,
    Rgb,
    Cmyk,
    Ycck,
}

/// A JPEG image as its headers describe it, before any data is decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Header {
    pub width: u32,
    pub height: u32,
    /// Bits per sample: 8 or 12 for DCT, 2 to 16 for lossless.
    pub precision: u8,
    pub components: u8,
    /// Horizontal and vertical sampling factors of each component, from 1 to 4.
    pub sampling: [(u8, u8); 4],
    pub coding: Coding,
    pub arithmetic: bool,
    pub color: ColorCoding,
}

impl Header {
    pub(crate) fn new(frame: &Frame, color: ColorSpace) -> Self {
        let mut sampling = [(0, 0); 4];
        for (to, component) in sampling.iter_mut().zip(frame.components()) {
            *to = (component.h as u8, component.v as u8);
        }
        Self {
            width: frame.width.into(),
            height: frame.height.into(),
            precision: frame.precision,
            components: frame.components().len() as u8,
            sampling,
            coding: match frame.process {
                Process::Sequential => Coding::Sequential,
                Process::Progressive => Coding::Progressive,
                Process::Lossless => Coding::Lossless,
            },
            arithmetic: frame.is_arithmetic,
            color: match color {
                ColorSpace::Gray => ColorCoding::Gray,
                ColorSpace::Ycc => ColorCoding::YCbCr,
                ColorSpace::Rgb => ColorCoding::Rgb,
                ColorSpace::Cmyk => ColorCoding::Cmyk,
                ColorSpace::Ycck => ColorCoding::Ycck,
            },
        }
    }

    /// The size of the image decoded at `eighths / 8` (1 to 8; others are clamped), rounded up
    /// as libjpeg does. A lossless image keeps its size.
    pub fn scaled_size(&self, eighths: u8) -> (u32, u32) {
        let eighths = match self.coding {
            Coding::Lossless => 8,
            _ => u32::from(eighths.clamp(1, 8)),
        };
        (
            (self.width * eighths).div_ceil(8),
            (self.height * eighths).div_ceil(8),
        )
    }
}
