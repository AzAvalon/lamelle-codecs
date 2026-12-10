//! How to decode: the pixel format, the scale, and the colour transform.

/// The layout of the pixels written to the caller's buffer, 8 bits per sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PixelFormat {
    /// Red, green, blue.
    #[default]
    Rgb,
    /// Red, green, blue, and alpha 255.
    Rgba,
    /// Luminance (L): the Y of YCbCr, or computed from RGB as libjpeg does.
    Gray,
}

impl PixelFormat {
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgb => 3,
            Self::Rgba => 4,
            Self::Gray => 1,
        }
    }
}

/// How three (or four) components are taken: as coded in the file, or as the caller knows them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ColorTransform {
    /// As libjpeg decides: from the JFIF and Adobe markers, then the component identifiers.
    #[default]
    Auto,
    /// The components are R, G and B (C, M, Y and K): no colour transform. Aperio's RGB tiles,
    /// for example, need this when they carry no Adobe marker.
    None,
    /// The components are Y, Cb and Cr (Y, Cb, Cr and K).
    YCbCr,
}

/// What [`Decoder::decode_into`](crate::Decoder::decode_into) produces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct DecodeOptions {
    pub format: PixelFormat,
    /// The image is `scale_eighths / 8` of its size, rounded up, for 1 to 8 (libjpeg's scaled
    /// decoding). A lossless image keeps its size.
    pub scale_eighths: u8,
    pub color_transform: ColorTransform,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        Self::new(PixelFormat::Rgb)
    }
}

impl DecodeOptions {
    /// Full size, the colour transform of the file.
    pub const fn new(format: PixelFormat) -> Self {
        Self {
            format,
            scale_eighths: 8,
            color_transform: ColorTransform::Auto,
        }
    }

    /// `eighths / 8` of the size, from 1 to 8.
    #[must_use]
    pub const fn with_scale(mut self, eighths: u8) -> Self {
        self.scale_eighths = eighths;
        self
    }

    #[must_use]
    pub const fn with_color_transform(mut self, transform: ColorTransform) -> Self {
        self.color_transform = transform;
        self
    }
}
