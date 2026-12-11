//! What the headers of an image say, read before any decoding.

use crate::error::Result;
use crate::native::{
    ParsedCodestream, image_info, native_pixel_format, output_color, parse_codestream,
};
use crate::options::PixelFormat;
use crate::types::{
    self, AlphaMode, AnnexAPixelFormat, BitstreamMode, ChannelLayout, ChromaSampling, ColorFormat,
    ImageInfo, SampleFormat,
};

/// The sample type of an image, and the decode that takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SampleType {
    /// Unsigned, 8 bits: decoded by [`crate::Decoder::decode_into`].
    U8,
    /// Unsigned, 9 to 16 bits: decoded by [`crate::Decoder::decode_into_u16`].
    U16,
    /// What this decoder reads the headers of but refuses to decode
    /// ([`crate::Error::Unsupported`]): 1-bit, signed, fixed point, half, float, packed RGB,
    /// RGBE, and samples of any type in a colour coding it does not decode (YUV output, CMYK,
    /// n-component).
    Other,
}

/// A colour coding: of the decoded samples ([`Header::color`]) or of the coded ones
/// ([`Header::coded`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ColorSpace {
    /// One luma channel.
    Gray,
    /// RGB (RGBE too, which is not decoded).
    Rgb,
    /// YUV, with its chroma sampling. Not decoded as the output of an image.
    Yuv(Chroma),
    /// CMYK, YUVK, n-component: not decoded.
    Other,
}

/// The chroma sampling of YUV.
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
    /// The image's own channel order (what [`PixelFormat::Native`] gives). For an image of
    /// neither gray nor RGB colour, which is not decoded, the nearest: [`PixelFormat::Rgb`] or
    /// [`PixelFormat::Rgba`].
    pub format: PixelFormat,
    /// The colour coding of the image (`OUTPUT_CLR_FMT`): [`ColorSpace::Gray`] or
    /// [`ColorSpace::Rgb`] for what this decoder decodes.
    pub color: ColorSpace,
    /// The colour coding of the codestream (`INTERNAL_CLR_FMT`): [`ColorSpace::Gray`] (Y only),
    /// [`ColorSpace::Yuv`] with its chroma sampling (an RGB image), or [`ColorSpace::Other`]
    /// (YUVK, n-component).
    pub coded: ColorSpace,
    /// Sample type: [`SampleType::Other`] for whatever this decoder refuses.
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

fn header_of(codestream: &ParsedCodestream, info: &ImageInfo) -> Result<Header> {
    let primary = &info.primary;
    let output = output_color(
        codestream.headers.image.output_color_format,
        codestream.headers.primary.components,
    )?;
    let color = color_space(output);
    let channels = u8::try_from(output.component_count().unwrap_or(0)).unwrap_or(u8::MAX);
    // the colour conversions of a decode: Y only to gray or RGB, YUV of any sampling to RGB
    let converted = matches!(
        (primary.color_format, output),
        (ColorFormat::Luma, ColorFormat::Luma | ColorFormat::Rgb)
            | (ColorFormat::Yuv(_), ColorFormat::Rgb)
    );
    // OUTPUT_BITDEPTH RGB555 and RGB565, and BD10 of an RGB output (RGB101010), are packed
    let packed = match primary.sample_format {
        SampleFormat::Unsigned { bits: 5 | 6 } => true,
        SampleFormat::Unsigned { bits: 10 } => output == ColorFormat::Rgb,
        _ => false,
    };
    let (sample, bits) = match primary.sample_format {
        SampleFormat::Unsigned { bits } if packed || !converted => (SampleType::Other, bits),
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
        coded: color_space(primary.color_format),
        sample,
        bits_per_sample: bits,
        channels,
        alpha,
        tile_widths: info.tiles.column_widths.clone(),
        tile_heights: info.tiles.row_heights.clone(),
        overlap: primary.overlap as u8,
        frequency_mode: primary.bitstream_mode == BitstreamMode::Frequency,
    })
}

const fn color_space(color: ColorFormat) -> ColorSpace {
    match color {
        ColorFormat::Luma => ColorSpace::Gray,
        ColorFormat::Rgb | ColorFormat::Rgbe => ColorSpace::Rgb,
        ColorFormat::Yuv(sampling) => ColorSpace::Yuv(match sampling {
            ChromaSampling::Cs444 => Chroma::Cs444,
            ChromaSampling::Cs422 => Chroma::Cs422,
            ChromaSampling::Cs420 => Chroma::Cs420,
        }),
        ColorFormat::Cmyk | ColorFormat::CmykDirect | ColorFormat::YuvK => ColorSpace::Other,
        ColorFormat::NComponent(_) => ColorSpace::Other,
    }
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
