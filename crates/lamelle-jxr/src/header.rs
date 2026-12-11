//! What the headers of an image say, read before any decoding.

use crate::error::Result;
use crate::native::{ParsedCodestream, image_info, native_pixel_format, parse_codestream};
use crate::options::PixelFormat;
use crate::types::{
    self, AlphaMode, AnnexAPixelFormat, BitstreamMode, ChannelLayout, ChromaSampling, ColorFormat,
    ImageInfo, SampleFormat,
};

/// The sample type of a decodable image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SampleType {
    /// Unsigned, 8 bits: decoded by [`crate::Decoder::decode_into`].
    U8,
    /// Unsigned, 9 to 16 bits: decoded by [`crate::Decoder::decode_into_u16`].
    U16,
    /// Anything else (1-bit, signed, fixed point, half, float, packed RGB, RGBE): this decoder
    /// reads the headers but refuses to decode it ([`crate::Error::Unsupported`]).
    Other,
}

/// The colour coding of the image's samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ColorSpace {
    /// One luma channel.
    Gray,
    /// RGB (coded as YUV 4:4:4 internally).
    Rgb,
    /// YUV kept as YUV, with its chroma sampling.
    Yuv(Chroma),
    /// CMYK, n-component and the like: not decoded.
    Other,
}

/// The chroma sampling of a YUV image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chroma {
    /// Full resolution.
    Cs444,
    /// Half width.
    Cs422,
    /// Half width and height.
    Cs420,
}

/// The headers of a JPEG XR image.
///
/// Orientation is neither reported nor applied: the codestream's `ORIENTATION` and the
/// container's spatial transformation (rotations, flips) are read and left out, and the decoders
/// give the pixels in coded order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The image's own channel order (what [`PixelFormat::Native`] gives).
    pub format: PixelFormat,
    /// The colour coding.
    pub color: ColorSpace,
    /// Sample type.
    pub sample: SampleType,
    /// Bits a sample of the codestream (8 for BGR24, 16 for BGR48).
    pub bits_per_sample: u8,
    /// Colour channels of [`Self::format`], alpha not counted (3 for a BGR image coded as Y only).
    pub channels: u8,
    /// Whether the image has an alpha plane (interleaved or separate).
    pub alpha: bool,
    /// The widths of the tile columns, left to right (one for an untiled image).
    pub tile_widths: Vec<u32>,
    /// The heights of the tile rows, top to bottom.
    pub tile_heights: Vec<u32>,
    /// Overlap filtering: 0, 1 (one stage) or 2 (two stages).
    pub overlap: u8,
    /// Frequency mode (`true`) or spatial mode: reduced scales need the frequency mode.
    pub frequency_mode: bool,
}

impl Header {
    /// The size of the picture `scale` gives of the whole image.
    #[must_use]
    pub const fn scaled_size(&self, scale: crate::Scale) -> (u32, u32) {
        let d = scale.denominator();
        (self.width.div_ceil(d), self.height.div_ceil(d))
    }

    /// Channels of each output pixel of `format`.
    #[must_use]
    pub const fn channels_of(&self, format: PixelFormat) -> usize {
        match format {
            PixelFormat::Native => {
                let alpha = if self.alpha { 1 } else { 0 };
                self.channels as usize + alpha
            }
            PixelFormat::Gray => 1,
            PixelFormat::GrayAlpha => 2,
            PixelFormat::Rgb | PixelFormat::Bgr => 3,
            PixelFormat::Rgba | PixelFormat::Bgra => 4,
        }
    }
}

/// The parsed stream and what it says.
pub(crate) struct Parsed {
    pub(crate) codestream: ParsedCodestream,
    pub(crate) header: Header,
}

/// Reads the headers of `data`: the container (if any), the image and plane headers and the
/// index table. Nothing of the coded data is decoded.
pub fn read_header(data: &[u8]) -> Result<Header> {
    parse(data).map(|parsed| parsed.header)
}

pub(crate) fn parse(data: &[u8]) -> Result<Parsed> {
    let codestream = parse_codestream(data)?;
    let info = image_info(&codestream)?;
    let header = header_of(&codestream, &info)?;
    Ok(Parsed { codestream, header })
}

/// `OUTPUT_CLR_FMT` of RGB.
const OUTPUT_RGB: u8 = 7;

fn header_of(codestream: &ParsedCodestream, info: &ImageInfo) -> Result<Header> {
    let primary = &info.primary;
    let (color, channels) = match primary.color_format {
        ColorFormat::Luma => (ColorSpace::Gray, 1),
        ColorFormat::Rgb => (ColorSpace::Rgb, 3),
        ColorFormat::Yuv(sampling) => (
            ColorSpace::Yuv(match sampling {
                ChromaSampling::Cs444 => Chroma::Cs444,
                ChromaSampling::Cs422 => Chroma::Cs422,
                ChromaSampling::Cs420 => Chroma::Cs420,
            }),
            3,
        ),
        other => (
            ColorSpace::Other,
            u8::try_from(other.component_count().unwrap_or(0)).unwrap_or(u8::MAX),
        ),
    };
    // OUTPUT_BITDEPTH RGB555 and RGB565, and BD10 of an RGB output (RGB101010), are packed
    let packed = match primary.sample_format {
        SampleFormat::Unsigned { bits: 5 | 6 } => true,
        SampleFormat::Unsigned { bits: 10 } => {
            codestream.headers.image.output_color_format == OUTPUT_RGB
        }
        _ => false,
    };
    let (sample, bits) = match primary.sample_format {
        SampleFormat::Unsigned { bits } if packed => (SampleType::Other, bits),
        SampleFormat::Unsigned { bits } if bits <= 8 => (SampleType::U8, bits),
        SampleFormat::Unsigned { bits } if bits <= 16 => (SampleType::U16, bits),
        SampleFormat::Bit1 => (SampleType::Other, 1),
        SampleFormat::Unsigned { bits } | SampleFormat::Signed { bits } => {
            (SampleType::Other, bits)
        }
        SampleFormat::Float16 => (SampleType::Other, 16),
        SampleFormat::Float32 => (SampleType::Other, 32),
    };
    let alpha = info.alpha_mode != AlphaMode::None;
    let layout = native_layout(info);
    let format = match layout {
        Some(ChannelLayout::Luma) => PixelFormat::Gray,
        Some(ChannelLayout::LumaAlpha) => PixelFormat::GrayAlpha,
        Some(ChannelLayout::Rgb) => PixelFormat::Rgb,
        Some(ChannelLayout::Bgr) => PixelFormat::Bgr,
        Some(ChannelLayout::Rgba) => PixelFormat::Rgba,
        Some(ChannelLayout::Bgra) => PixelFormat::Bgra,
        _ => match (color, alpha) {
            (ColorSpace::Gray, false) => PixelFormat::Gray,
            (ColorSpace::Gray, true) => PixelFormat::GrayAlpha,
            (_, false) => PixelFormat::Rgb,
            (_, true) => PixelFormat::Rgba,
        },
    };
    Ok(Header {
        width: info.width,
        height: info.height,
        format,
        color,
        sample,
        bits_per_sample: bits,
        channels: match format {
            PixelFormat::Gray | PixelFormat::GrayAlpha => 1,
            _ if color == ColorSpace::Other => channels,
            _ => 3,
        },
        alpha,
        tile_widths: info.tiles.column_widths.clone(),
        tile_heights: info.tiles.row_heights.clone(),
        overlap: primary.overlap as u8,
        frequency_mode: primary.bitstream_mode == BitstreamMode::Frequency,
    })
}

/// The channel order of the container's pixel format, if it names one.
fn native_layout(info: &ImageInfo) -> Option<ChannelLayout> {
    match info.metadata.annex_a_pixel_format {
        Some(AnnexAPixelFormat::Known(descriptor)) => {
            native_pixel_format(&descriptor).and_then(types::PixelFormat::channel_layout)
        }
        _ => None,
    }
}
