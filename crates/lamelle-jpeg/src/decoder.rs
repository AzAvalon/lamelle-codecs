//! The decoder: tables and buffers kept from one image to the next.

use crate::coefficients::block::Block;
use crate::coefficients::{FrameDecoder, Scratch};
use crate::header::Header;
#[cfg(test)]
use crate::header::{Coding, ColorCoding};
use crate::options::{DecodeOptions, PixelFormat};
use crate::output::{Output, Sample, Target};
use crate::syntax::frame::{ColorSpace, Frame, Process};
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
    let header = Header::new(
        &frame,
        segments.color_space(&frame, Default::default()),
        segments.tables.restart_interval,
        segments.color_markers(),
    );
    let frame_decoder = FrameDecoder {
        segments,
        frame,
        first_scan,
        strict: true,
    };
    Ok((header, frame_decoder))
}

/// Where the samples go: pixels, or the planes of the components as decoded.
enum Destination<'o, S> {
    Pixels(Target<'o, S>),
    /// The buffer, and the stride of each plane, which follow each other.
    Planes(&'o mut [S], &'o [usize]),
}

/// A bound of the bytes that decoding `frame` allocates, samples of `sample_bytes`.
fn working_memory(frame: &Frame, is_only_scan: bool, sample_bytes: u64) -> u64 {
    let mcus = frame.size_in_mcus();
    let (wide, high) = (mcus.wide as u64, mcus.high as u64);
    let block = frame.block_size() as u64;
    let mut total: u64 = 0;
    for component in frame.components() {
        let (h, v) = (component.h as u64, component.v as u64);
        // a strip of rows, its margins, the row above, and a row upsampled
        let row = (wide * h * block + 64).saturating_mul(sample_bytes);
        total = total.saturating_add(row.saturating_mul(v * block + 3));
        if !is_only_scan {
            let units = (wide * h).saturating_mul(high * v);
            let unit_bytes = match frame.process {
                // the samples of the whole frame
                Process::Lossless => sample_bytes,
                // a block and its nonzero mask
                _ => size_of::<Block>() as u64 + 8,
            };
            total = total.saturating_add(units.saturating_mul(unit_bytes));
        }
    }
    total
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

    /// Reads the headers of `data` up to its first scan, without decoding or allocating: the
    /// size, components, sampling, precision, colour markers, coding and restart interval.
    pub fn read_header(&self, data: &[u8]) -> Result<Header> {
        read(data, &self.tables).map(|(header, _)| header)
    }

    /// Decodes `data`, an image of 8 bits a sample at most, into `out`: the rows of the image,
    /// scaled as `options` says ([`Header::scaled_size`]), `stride` bytes apart, each
    /// `width * bytes_per_pixel` long. The bytes between rows are left as they are. Returns the
    /// header of the image.
    pub fn decode_into(
        &mut self,
        data: &[u8],
        options: &DecodeOptions,
        out: &mut [u8],
        stride: usize,
    ) -> Result<Header> {
        let target = Target {
            pixels: out,
            stride,
            format: options.format,
        };
        self.decode(data, options, Destination::Pixels(target))
    }

    /// [`Self::decode_into`] for images of more than 8 bits a sample: 12-bit DCT images
    /// (baseline, extended, progressive) and lossless images of 9 to 16 bits. A sample is a
    /// `u16`, from 0 to 4095 for up to 12 bits, to 65535 above, as libjpeg-turbo's
    /// `tj3Decompress12()` and `tj3Decompress16()` give it; alpha is that largest value.
    /// `stride` counts samples. These images are decoded at full size only.
    pub fn decode_into_u16(
        &mut self,
        data: &[u8],
        options: &DecodeOptions,
        out: &mut [u16],
        stride: usize,
    ) -> Result<Header> {
        let target = Target {
            pixels: out,
            stride,
            format: options.format,
        };
        self.decode(data, options, Destination::Pixels(target))
    }

    /// Decodes `data` (8 bits a sample at most) into the planes of its components as coded,
    /// without upsampling or colour conversion: YCbCr stays YCbCr, RGB stays RGB, each
    /// component at its own size ([`Header::plane_size`]), as libjpeg's `jpeg_read_raw_data()`
    /// and TurboJPEG's `tj3DecompressToYUV8()` give them. The planes follow each other in `out`:
    /// plane `i` has rows `strides[i]` bytes apart, as many as its height, the next plane starts
    /// after its last row. Full size only; `options.format` is not used.
    pub fn decode_planes_into(
        &mut self,
        data: &[u8],
        options: &DecodeOptions,
        out: &mut [u8],
        strides: &[usize],
    ) -> Result<Header> {
        self.decode(data, options, Destination::Planes(out, strides))
    }

    fn decode<S: Sample>(
        &mut self,
        data: &[u8],
        options: &DecodeOptions,
        destination: Destination<'_, S>,
    ) -> Result<Header> {
        let (header, mut frame_decoder) = read(data, &self.tables)?;
        frame_decoder.strict = options.strict;
        if header.is_wide() != S::IS_WIDE {
            return Err(Error::WrongSampleType);
        }
        if let Some((width, height)) = options.max_frame
            && (header.width > width || header.height > height)
        {
            return Err(Error::FrameTooLarge);
        }
        if u64::from(header.width) * u64::from(header.height) > options.limits.max_pixels {
            return Err(Error::LimitExceeded);
        }
        let frame = &mut frame_decoder.frame;
        let color_space = frame_decoder
            .segments
            .color_space(frame, options.color_transform);
        let is_lossless = frame.process == Process::Lossless;
        let is_raw = matches!(destination, Destination::Planes(..));
        let needs_conversion = !is_raw
            && !matches!(
                color_space,
                ColorSpace::Rgb | ColorSpace::Cmyk | ColorSpace::Gray
            );
        let cmyk_to_gray = options.format == PixelFormat::Gray
            && matches!(color_space, ColorSpace::Cmyk | ColorSpace::Ycck);
        let eighths = options.scale_eighths.clamp(1, 8);
        if is_lossless && (frame.is_arithmetic || needs_conversion)
            || !is_raw && cmyk_to_gray
            || (S::IS_WIDE || is_raw) && eighths != 8 && !is_lossless
            || S::IS_WIDE && matches!(color_space, ColorSpace::Cmyk | ColorSpace::Ycck)
        {
            return Err(Error::Unsupported);
        }

        let (width, height) = header.scaled_size(eighths);
        match &destination {
            Destination::Pixels(target) => {
                let row_len = (width as usize).checked_mul(target.format.bytes_per_pixel());
                let row_len = row_len
                    .filter(|&len| len <= target.stride)
                    .ok_or(Error::InvalidBufferSize)?;
                let needed = (height as usize - 1)
                    .checked_mul(target.stride)
                    .and_then(|it| it.checked_add(row_len));
                if needed.is_none_or(|needed| needed > target.pixels.len()) {
                    return Err(Error::InvalidBufferSize);
                }
            }
            Destination::Planes(out, strides) => {
                if strides.len() != usize::from(header.components) {
                    return Err(Error::InvalidBufferSize);
                }
                let mut needed: usize = 0;
                for (index, &stride) in strides.iter().enumerate() {
                    let (w, h) = header.plane_size(index).ok_or(Error::Internal)?;
                    if (w as usize) > stride {
                        return Err(Error::InvalidBufferSize);
                    }
                    let len = stride.checked_mul(h as usize);
                    needed = len
                        .and_then(|len| needed.checked_add(len))
                        .ok_or(Error::InvalidBufferSize)?;
                }
                if needed > out.len() {
                    return Err(Error::InvalidBufferSize);
                }
            }
        }

        let is_only_scan = frame.process != Process::Progressive
            && frame_decoder.first_scan.components().len() == frame.components().len();
        let memory = working_memory(frame, is_only_scan, size_of::<S>() as u64);
        if memory > options.limits.max_memory {
            return Err(Error::LimitExceeded);
        }
        // Each block of a Huffman-coded scan takes a bit at least: a scan that would need more
        // data than the file has is refused before the coefficients of the frame are allocated.
        if options.strict && !is_only_scan && !frame.is_arithmetic {
            let first_scan = frame_decoder.first_scan.components().iter();
            let blocks = first_scan.fold(0u64, |sum, it| {
                let component = frame.components().get(usize::from(it.index));
                let grid = component.map(|it| frame.size_in_blocks(*it));
                sum + grid.map_or(0, |it| it.wide as u64 * it.high as u64)
            });
            let bits = (frame_decoder.segments.input.len_left() as u64).saturating_mul(8);
            if bits < blocks {
                return Err(Error::TruncatedData);
            }
        }
        if is_only_scan {
            frame.ignore_lone_sampling();
        }
        let planes = core::mem::take(S::planes(&mut self.scratch));
        let mut output = match destination {
            Destination::Pixels(target) => {
                Output::new(frame, color_space, eighths, planes, target, None)?
            }
            Destination::Planes(out, strides) => {
                let target = Target {
                    pixels: out,
                    stride: 0,
                    format: options.format,
                };
                Output::new(frame, color_space, eighths, planes, target, Some(strides))?
            }
        };
        let result = frame_decoder.decode(&mut output, &mut self.scratch);
        *S::planes(&mut self.scratch) = output.into_planes();
        result.map(|()| header)
    }
}

#[cfg(test)]
mod tests;
