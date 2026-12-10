//! From the planes of the components to rows of pixels in the caller's buffer (jdsample.c,
//! jdcolor.c), one strip (a row of MCUs) at a time.

use super::plane::{JPEG_PIXEL_GROUP, JPEG_ROW_SLACK, LEFT_MARGIN, Plane, Upsampling};
use crate::color::rows;
use crate::options::PixelFormat;
#[cfg(feature = "simd")]
use crate::simd;
use crate::slices::fill_up;
use crate::syntax::frame::{ColorSpace, Component, Frame};
use crate::{Error, Result};

/// Where the pixels go: `height` rows of `width` pixels, `stride` bytes apart.
pub(crate) struct Target<'o> {
    pub(crate) pixels: &'o mut [u8],
    pub(crate) stride: usize,
    pub(crate) format: PixelFormat,
}

pub(crate) struct Output<'o> {
    pub(crate) width: usize,
    pub(crate) height: usize,
    color_space: ColorSpace,
    pub(crate) planes: Vec<Plane>,
    strip_height: usize,
    /// Whether the last row of pixels of a strip needs samples of the next strip.
    looks_ahead: bool,
    strips_done: usize,
    rows_done: usize,
    target: Target<'o>,
}

impl<'o> Output<'o> {
    /// The planes have room for one strip. A lossless frame ignores `eighths`. `planes` lends
    /// its buffers, which [`Self::into_planes`] gives back.
    pub(crate) fn new(
        frame: &Frame,
        color_space: ColorSpace,
        eighths: u8,
        mut planes: Vec<Plane>,
        target: Target<'o>,
    ) -> Result<Self> {
        let scale = frame.block_size().min(eighths.into());
        let (mcu_width, mcu_height) = (frame.max_h() * scale, frame.max_v() * scale);
        let mcus_wide = frame.size_in_mcus().wide;
        let image = frame.size_in_units(mcu_width, mcu_height);
        let (width, height) = (image.wide, image.high);
        let padded_width = width.next_multiple_of(JPEG_PIXEL_GROUP);

        let count = frame.components().len();
        while planes.len() < count {
            planes.try_reserve(1)?;
            planes.push(Plane::default());
        }
        for (&Component { h, v, .. }, plane) in frame.components().iter().zip(&mut planes) {
            // A subsampled component gets a larger IDCT instead of upsampling where it can (jdmaster.c).
            let mut size = scale;
            let fits =
                |size| mcu_width.is_multiple_of(h * size) && mcu_height.is_multiple_of(v * size);
            while size < frame.block_size() && fits(2 * size) {
                size *= 2;
            }
            if !fits(size) {
                return Err(Error::Unsupported);
            }
            let grid = frame.size_in_units(h * size, v * size);
            let upsampling = match (mcu_width / (h * size), mcu_height / (v * size)) {
                (2, 1) if scale > 1 && grid.wide > 2 => Upsampling::BlendH2V1,
                (1, 2) if scale > 1 => Upsampling::BlendH1V2,
                (2, 2) if scale > 1 && grid.wide > 2 => Upsampling::BlendH2V2,
                (h, v) => Upsampling::Repeat { h, v },
            };
            let stride = LEFT_MARGIN
                + (mcus_wide * h * size).next_multiple_of(JPEG_PIXEL_GROUP)
                + JPEG_ROW_SLACK;
            let upsampled_len = match upsampling {
                Upsampling::Repeat { h: 1, .. } => 0,
                // Rounded up to whole triples.
                _ => padded_width + 2,
            };
            let (mut samples, mut upsampled) = (
                core::mem::take(&mut plane.samples),
                core::mem::take(&mut plane.upsampled),
            );
            samples.clear();
            fill_up(&mut samples, (1 + v * size) * stride, 0)?;
            upsampled.clear();
            fill_up(&mut upsampled, upsampled_len, 0)?;
            *plane = Plane {
                block_size: size,
                width: grid.wide,
                height: grid.high,
                upsampling,
                stride,
                strip_height: v * size,
                samples,
                top: 0,
                upsampled,
            };
        }
        planes.truncate(count);

        Ok(Self {
            width,
            height,
            color_space,
            looks_ahead: planes.iter().any(|plane| {
                matches!(
                    plane.upsampling,
                    Upsampling::BlendH1V2 | Upsampling::BlendH2V2
                )
            }),
            planes,
            strip_height: mcu_height,
            strips_done: 0,
            rows_done: 0,
            target,
        })
    }

    /// The planes, for the next image.
    pub(crate) fn into_planes(self) -> Vec<Plane> {
        self.planes
    }

    /// Converts the strip in the planes, and makes room for the next.
    pub(crate) fn finish_strip(&mut self) -> Result<()> {
        self.convert_strips(1)?;
        for plane in &mut self.planes {
            plane.advance(self.looks_ahead);
        }
        Ok(())
    }

    /// Converts the `count` strips in the planes.
    pub(crate) fn convert_strips(&mut self, count: usize) -> Result<()> {
        self.strips_done += count;
        let end = match self.strips_done * self.strip_height {
            end if end < self.height => end - usize::from(self.looks_ahead),
            _ => self.height,
        };
        self.planes.iter_mut().for_each(Plane::fill_margins);
        while self.rows_done < end {
            self.convert_row(self.rows_done)?;
            self.rows_done += 1;
        }
        Ok(())
    }

    /// Whether every row has been written.
    pub(crate) fn is_complete(&self) -> bool {
        self.rows_done == self.height
    }

    fn convert_row(&mut self, y: usize) -> Result<()> {
        let Target {
            pixels,
            stride,
            format,
        } = &mut self.target;
        let len = self.width * format.bytes_per_pixel();
        let start = y * *stride;
        let out = pixels.get_mut(start..start + len).ok_or(Error::Internal)?;
        let format = *format;
        let width = self.width;
        fn row(plane: &mut Plane, y: usize, width: usize) -> Result<&[u8]> {
            plane.full_row(y).get(..width).ok_or(Error::Internal)
        }
        match (self.color_space, self.planes.as_mut_slice()) {
            (ColorSpace::Gray, [gray]) => rows::gray(row(gray, y, width)?, out, format),
            (ColorSpace::Rgb, [r, g, b]) => rows::rgb(
                row(r, y, width)?,
                row(g, y, width)?,
                row(b, y, width)?,
                out,
                format,
            ),
            (ColorSpace::Ycc, [luma, cb, cr]) => {
                #[cfg(feature = "simd")]
                if fused(row(luma, y, width)?, cb, cr, y, out, format) {
                    return Ok(());
                }
                rows::ycc(
                    row(luma, y, width)?,
                    row(cb, y, width)?,
                    row(cr, y, width)?,
                    out,
                    format,
                );
            }
            (ColorSpace::Cmyk, [c, m, yellow, k]) => {
                rows::cmyk(
                    row(c, y, width)?,
                    row(m, y, width)?,
                    row(yellow, y, width)?,
                    row(k, y, width)?,
                    out,
                    format,
                );
            }
            (ColorSpace::Ycck, [luma, cb, cr, k]) => {
                rows::ycck(
                    row(luma, y, width)?,
                    row(cb, y, width)?,
                    row(cr, y, width)?,
                    row(k, y, width)?,
                    out,
                    format,
                );
            }
            _ => return Err(Error::Internal),
        }
        Ok(())
    }
}

/// Upsampled chroma and colour conversion in one pass (vector kernels): true if the whole row is
/// done. Gray takes the luma alone; other upsamplings take the planes' rows.
#[cfg(feature = "simd")]
fn fused(
    luma: &[u8],
    cb: &Plane,
    cr: &Plane,
    y: usize,
    out: &mut [u8],
    format: PixelFormat,
) -> bool {
    let (Some((cb, two_rows)), Some((cr, two_rows_too))) = (cb.chroma_rows(y), cr.chroma_rows(y))
    else {
        return false;
    };
    let kernel = match (format, two_rows, two_rows_too) {
        (PixelFormat::Rgb, true, true) => simd::ycc_h2v2_rgb_row,
        (PixelFormat::Rgba, true, true) => simd::ycc_h2v2_rgba_row,
        (PixelFormat::Rgb, false, false) => simd::ycc_h2v1_rgb_row,
        (PixelFormat::Rgba, false, false) => simd::ycc_h2v1_rgba_row,
        _ => return false,
    };
    kernel(luma, cb, cr, out) == luma.len()
}
