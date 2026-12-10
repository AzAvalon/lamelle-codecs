//! Rows of 16-bit samples to pixels (jdcolor.c and jdcolext.c built for 12 and 16 bits), in
//! scalar code: libjpeg-turbo has no vector kernels for them either.

use crate::options::PixelFormat;

const SCALE_BITS: u32 = 16;
const ONE_HALF: i64 = 1 << (SCALE_BITS - 1);
/// `FIX(1.40200)`, `FIX(1.77200)`, `FIX(0.71414)` and `FIX(0.34414)`, as in [`super::ycc`].
const CR_IN_RED: i64 = 91881;
const CB_IN_BLUE: i64 = 116130;
const CR_IN_GREEN: i64 = -46802;
const CB_IN_GREEN: i64 = -22554;
/// `FIX(0.29900)`, `FIX(0.58700)` and `FIX(0.11400)`.
const RED_IN_GRAY: u64 = 19595;
const GREEN_IN_GRAY: u64 = 38470;
const BLUE_IN_GRAY: u64 = 7471;

fn put_rgb(out: &mut [u16], format: PixelFormat, max: u16, pixels: impl Iterator<Item = [u16; 3]>) {
    match format {
        PixelFormat::Rgb => {
            for (to, pixel) in out.as_chunks_mut::<3>().0.iter_mut().zip(pixels) {
                *to = pixel;
            }
        }
        PixelFormat::Rgba => {
            for (to, [r, g, b]) in out.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                *to = [r, g, b, max];
            }
        }
        PixelFormat::Gray => {
            for (to, [r, g, b]) in out.iter_mut().zip(pixels) {
                let sum = RED_IN_GRAY * u64::from(r)
                    + GREEN_IN_GRAY * u64::from(g)
                    + BLUE_IN_GRAY * u64::from(b);
                *to = ((sum + (1 << 15)) >> SCALE_BITS) as u16;
            }
        }
    }
}

/// `max` is 4095: only 12-bit DCT images are converted from YCbCr.
pub(crate) fn ycc(
    y: &[u16],
    cb: &[u16],
    cr: &[u16],
    out: &mut [u16],
    format: PixelFormat,
    max: u16,
) {
    if format == PixelFormat::Gray {
        return gray(y, out, format, max);
    }
    let center = (i64::from(max) + 1) / 2;
    let limit = |it: i64| it.clamp(0, max.into()) as u16;
    let pixels = y.iter().zip(cb).zip(cr).map(|((&y, &cb), &cr)| {
        let (y, cb, cr) = (i64::from(y), i64::from(cb) - center, i64::from(cr) - center);
        let red = y + ((CR_IN_RED * cr + ONE_HALF) >> SCALE_BITS);
        let green = y + ((CB_IN_GREEN * cb + CR_IN_GREEN * cr + ONE_HALF) >> SCALE_BITS);
        let blue = y + ((CB_IN_BLUE * cb + ONE_HALF) >> SCALE_BITS);
        [limit(red), limit(green), limit(blue)]
    });
    put_rgb(out, format, max, pixels);
}

pub(crate) fn rgb(r: &[u16], g: &[u16], b: &[u16], out: &mut [u16], format: PixelFormat, max: u16) {
    let pixels = r.iter().zip(g).zip(b).map(|((&r, &g), &b)| [r, g, b]);
    put_rgb(out, format, max, pixels);
}

pub(crate) fn gray(gray: &[u16], out: &mut [u16], format: PixelFormat, max: u16) {
    match format {
        PixelFormat::Gray => {
            let len = out.len().min(gray.len());
            if let (Some(to), Some(from)) = (out.get_mut(..len), gray.get(..len)) {
                to.copy_from_slice(from);
            }
        }
        _ => rgb(gray, gray, gray, out, format, max),
    }
}
