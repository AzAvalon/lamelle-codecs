//! One row of pixels from the rows of samples of the components, in the caller's format.

use super::cmyk::mul_div_255;
use super::ycc::ycc_to_rgb;
use crate::options::PixelFormat;
#[cfg(feature = "simd")]
use crate::simd;

/// `FIX(0.29900)`, `FIX(0.58700)` and `FIX(0.11400)`: RGB to luminance (`rgb_gray_convert()`).
const RED_IN_GRAY: u32 = 19595;
const GREEN_IN_GRAY: u32 = 38470;
const BLUE_IN_GRAY: u32 = 7471;

#[inline(always)]
fn put_rgb(out: &mut [u8], format: PixelFormat, pixels: impl Iterator<Item = [u8; 3]>) {
    match format {
        PixelFormat::Rgb => {
            for (to, pixel) in out.as_chunks_mut::<3>().0.iter_mut().zip(pixels) {
                *to = pixel;
            }
        }
        PixelFormat::Rgba => {
            for (to, [r, g, b]) in out.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                *to = [r, g, b, 255];
            }
        }
        PixelFormat::Gray => {
            for (to, [r, g, b]) in out.iter_mut().zip(pixels) {
                let sum = RED_IN_GRAY * u32::from(r)
                    + GREEN_IN_GRAY * u32::from(g)
                    + BLUE_IN_GRAY * u32::from(b);
                *to = ((sum + (1 << 15)) >> 16) as u8;
            }
        }
    }
}

/// A vector kernel: three rows to pixels, returning how many it did.
#[cfg(feature = "simd")]
type RowKernel = fn(&[u8], &[u8], &[u8], &mut [u8]) -> usize;

/// How many pixels the vector kernel `kernel` has done, and the rest of the rows and of `out`.
#[cfg(feature = "simd")]
#[inline(always)]
fn vector_part<'r, 'o>(
    rows: [&'r [u8]; 3],
    out: &'o mut [u8],
    format: PixelFormat,
    [rgb, rgba]: [RowKernel; 2],
) -> ([&'r [u8]; 3], &'o mut [u8]) {
    let [a, b, c] = rows;
    let done = match format {
        PixelFormat::Rgb => rgb(a, b, c, out),
        PixelFormat::Rgba => rgba(a, b, c, out),
        PixelFormat::Gray => 0,
    };
    let rest = |row: &'r [u8]| row.get(done..).unwrap_or_default();
    let out = out
        .get_mut(done * format.bytes_per_pixel()..)
        .unwrap_or_default();
    (rows.map(rest), out)
}

/// YCbCr: Gray takes the Y as it is.
pub(crate) fn ycc(y: &[u8], cb: &[u8], cr: &[u8], out: &mut [u8], format: PixelFormat) {
    if format == PixelFormat::Gray {
        return gray(y, out, format);
    }
    #[cfg(feature = "simd")]
    let ([y, cb, cr], out) = vector_part(
        [y, cb, cr],
        out,
        format,
        [simd::ycc_rgb_row, simd::ycc_rgba_row],
    );
    let pixels = y
        .iter()
        .zip(cb)
        .zip(cr)
        .map(|((&y, &cb), &cr)| ycc_to_rgb(y, cb, cr));
    put_rgb(out, format, pixels);
}

pub(crate) fn rgb(r: &[u8], g: &[u8], b: &[u8], out: &mut [u8], format: PixelFormat) {
    #[cfg(feature = "simd")]
    let ([r, g, b], out) = vector_part([r, g, b], out, format, [simd::rgb_row, simd::rgba_row]);
    put_rgb(
        out,
        format,
        r.iter().zip(g).zip(b).map(|((&r, &g), &b)| [r, g, b]),
    );
}

pub(crate) fn gray(gray: &[u8], out: &mut [u8], format: PixelFormat) {
    match format {
        PixelFormat::Gray => {
            let len = out.len().min(gray.len());
            if let (Some(to), Some(from)) = (out.get_mut(..len), gray.get(..len)) {
                to.copy_from_slice(from);
            }
        }
        _ => rgb(gray, gray, gray, out, format),
    }
}

/// Adobe's inverted CMYK to RGB, as Skia and pdf.js do (libjpeg has no such conversion).
pub(crate) fn cmyk(c: &[u8], m: &[u8], y: &[u8], k: &[u8], out: &mut [u8], format: PixelFormat) {
    let pixels = c.iter().zip(m).zip(y).zip(k);
    let pixels = pixels
        .map(|(((&c, &m), &y), &k)| [mul_div_255(c, k), mul_div_255(m, k), mul_div_255(y, k)]);
    put_rgb(out, format, pixels);
}

/// YCCK: YCbCr to inverted CMY, then as [`cmyk`].
pub(crate) fn ycck(y: &[u8], cb: &[u8], cr: &[u8], k: &[u8], out: &mut [u8], format: PixelFormat) {
    let pixels = y
        .iter()
        .zip(cb)
        .zip(cr)
        .zip(k)
        .map(|(((&y, &cb), &cr), &k)| {
            let [r, g, b] = ycc_to_rgb(y, cb, cr);
            [mul_div_255(!r, k), mul_div_255(!g, k), mul_div_255(!b, k)]
        });
    put_rgb(out, format, pixels);
}
