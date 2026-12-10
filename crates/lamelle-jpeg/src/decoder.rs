//! The decoder: tables and buffers kept from one image to the next.

use crate::coefficients::{FrameDecoder, Scratch};
use crate::header::Header;
#[cfg(test)]
use crate::header::{Coding, ColorCoding};
use crate::options::{DecodeOptions, PixelFormat};
use crate::output::{Output, Target};
use crate::syntax::frame::{ColorSpace, Process};
use crate::syntax::segments::Segments;
use crate::syntax::tables::Tables;
use crate::{Error, Result};

/// Decodes JPEG images into buffers of the caller. One decoder serves many images in turn (the
/// tiles of a slide): it keeps the tables of a table-specification stream, and its buffers, so
/// that decoding allocates nothing once an image of the same layout has been decoded.
///
/// A `Decoder` is `Send` and `Sync`; give each thread its own.
#[derive(Default)]
pub struct Decoder {
    tables: Tables,
    scratch: Scratch,
}

impl Default for Tables {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// The header of `data`, read as far as the first scan, and its segments at that point.
fn read<'a>(data: &'a [u8], tables: &Tables) -> Result<(Header, FrameDecoder<'a>)> {
    let mut segments = Segments::new(data, tables)?;
    let frame = segments.read_frame()?;
    let first_scan = segments.next_scan(&frame)?.ok_or(Error::MissingScan)?;
    let header = Header::new(&frame, segments.color_space(&frame, Default::default()));
    let frame_decoder = FrameDecoder {
        segments,
        frame,
        first_scan,
    };
    Ok((header, frame_decoder))
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the quantization and Huffman tables of a table-specification ("abbreviated") stream:
    /// SOI, DQT and DHT segments, EOI, as TIFF's JPEGTABLES holds them. Every image decoded
    /// afterwards starts with these tables, and may redefine some. They replace those of an
    /// earlier call.
    pub fn set_tables(&mut self, stream: &[u8]) -> Result<()> {
        self.tables = Segments::new(stream, &Tables::EMPTY)?.read_tables_only()?;
        Ok(())
    }

    /// Forgets the tables of [`Self::set_tables`].
    pub fn clear_tables(&mut self) {
        self.tables = Tables::EMPTY;
    }

    /// Reads the headers of `data` up to its first scan, without decoding or allocating.
    pub fn read_header(&self, data: &[u8]) -> Result<Header> {
        read(data, &self.tables).map(|(header, _)| header)
    }

    /// Decodes `data` into `out`: the rows of the image, scaled as `options` says
    /// ([`Header::scaled_size`]), `stride` bytes apart, each `width * bytes_per_pixel` long. The
    /// bytes between rows are left as they are. Returns the header of the image.
    pub fn decode_into(
        &mut self,
        data: &[u8],
        options: &DecodeOptions,
        out: &mut [u8],
        stride: usize,
    ) -> Result<Header> {
        let (header, mut frame_decoder) = read(data, &self.tables)?;
        let frame = &mut frame_decoder.frame;
        let color_space = frame_decoder
            .segments
            .color_space(frame, options.color_transform);
        let is_lossless = frame.process == Process::Lossless;
        let needs_conversion = !matches!(
            color_space,
            ColorSpace::Rgb | ColorSpace::Cmyk | ColorSpace::Gray
        );
        let cmyk_to_gray = options.format == PixelFormat::Gray
            && matches!(color_space, ColorSpace::Cmyk | ColorSpace::Ycck);
        if frame.precision > 8
            || is_lossless && (frame.is_arithmetic || needs_conversion)
            || cmyk_to_gray
        {
            return Err(Error::Unsupported);
        }

        let eighths = options.scale_eighths.clamp(1, 8);
        let (width, height) = header.scaled_size(eighths);
        let row_len = (width as usize).checked_mul(options.format.bytes_per_pixel());
        let row_len = row_len
            .filter(|&len| len <= stride)
            .ok_or(Error::InvalidBufferSize)?;
        let needed = (height as usize - 1)
            .checked_mul(stride)
            .and_then(|it| it.checked_add(row_len));
        if needed.is_none_or(|needed| needed > out.len()) {
            return Err(Error::InvalidBufferSize);
        }

        let is_only_scan = frame.process != Process::Progressive
            && frame_decoder.first_scan.components().len() == frame.components().len();
        if is_only_scan {
            frame.ignore_lone_sampling();
        }
        let target = Target {
            pixels: out,
            stride,
            format: options.format,
        };
        let planes = core::mem::take(&mut self.scratch.planes);
        let mut output = Output::new(frame, color_space, eighths, planes, target)?;
        let result = frame_decoder.decode(&mut output, &mut self.scratch);
        self.scratch.planes = output.into_planes();
        result.map(|()| header)
    }
}

#[cfg(test)]
mod tests;
