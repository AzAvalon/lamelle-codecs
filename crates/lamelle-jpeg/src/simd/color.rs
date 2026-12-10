//! YCbCr to RGB, and the interleaving of three rows into pixels, 16 pixels per 128 bits.
//!
//! The constants of `ycc_rgb_convert()` do not fit 16 bits, so each product is split into a part
//! that is a whole multiple of 2^16 and a remainder that `madd` computes exactly, with the
//! rounding term as its second product:
//! - red: `(91881 * cr + 32768) >> 16 = cr + ((26345 * cr + 16384 * 2) >> 16)`
//! - green: `(-22554 * cb - 46802 * cr + 32768) >> 16 = -cr + ((-22554 * cb + 18734 * cr + 32768) >> 16)`
//! - blue: `(116130 * cb + 32768) >> 16 = 2 * cb + ((-14942 * cb + 16384 * 2) >> 16)`
//!
//! where `cb` and `cr` are less 128. The result is the same as the scalar code's, for every input.

use super::vector::Simd;

/// The 16-bit lanes of the low (`HIGH` false) or high 8 bytes of each part, zero-extended.
#[inline(always)]
fn widen<S: Simd<L>, const L: usize, const HIGH: bool>(s: S, bytes: S::V) -> S::V {
    if HIGH {
        s.zip_high8(bytes, s.zero())
    } else {
        s.zip_low8(bytes, s.zero())
    }
}

/// `(madd(a, b) + bias) >> 16` of the low and the high four pairs, as 8 16-bit lanes.
#[inline(always)]
fn weigh<S: Simd<L>, const L: usize>(s: S, a: S::V, b: S::V, weights: S::V, bias: S::V) -> S::V {
    let low = s.shr32::<16>(s.add32(s.madd(s.zip_low16(a, b), weights), bias));
    let high = s.shr32::<16>(s.add32(s.madd(s.zip_high16(a, b), weights), bias));
    s.pack32(low, high)
}

/// Red, green and blue of 8 pixels per part, as 16-bit lanes.
#[inline(always)]
fn convert8<S: Simd<L>, const L: usize>(s: S, y: S::V, cb: S::V, cr: S::V) -> [S::V; 3] {
    let center = s.splat_i16(128);
    let (cb, cr) = (s.sub16(cb, center), s.sub16(cr, center));
    let two = s.splat_i16(2);
    let zero = s.zero();
    let red = weigh(s, cr, two, s.pair(26345, 16384), zero);
    let green = weigh(s, cb, cr, s.pair(-22554, 18734), s.splat_i32(32768));
    let blue = weigh(s, cb, two, s.pair(-14942, 16384), zero);
    [
        s.add16(y, s.add16(cr, red)),
        s.sub16(s.add16(y, green), cr),
        s.add16(y, s.add16(s.add16(cb, cb), blue)),
    ]
}

/// 16 pixels per part: red, green and blue bytes (saturated), each as one vector.
#[inline(always)]
pub(crate) fn ycc16<S: Simd<L>, const L: usize>(s: S, y: S::V, cb: S::V, cr: S::V) -> [S::V; 3] {
    let low = convert8(
        s,
        widen::<S, L, false>(s, y),
        widen::<S, L, false>(s, cb),
        widen::<S, L, false>(s, cr),
    );
    let high = convert8(
        s,
        widen::<S, L, true>(s, y),
        widen::<S, L, true>(s, cb),
        widen::<S, L, true>(s, cr),
    );
    [
        s.pack16(low[0], high[0]),
        s.pack16(low[1], high[1]),
        s.pack16(low[2], high[2]),
    ]
}

/// Writes 16 pixels per part from the bytes of `rgb`, 3 or 4 bytes each (`BYTES`), to `out`
/// at `at[part]`.
#[inline(always)]
pub(crate) fn store16<S: Simd<L>, const L: usize, const BYTES: usize>(
    s: S,
    [r, g, b]: [S::V; 3],
    out: &mut [u8],
    at: [usize; L],
) -> bool {
    let mut halves = [[[0; 32]; L]; 2];
    let [low, high] = &mut halves;
    let (r_high, g_high, b_high) = (s.zip_high64(r, r), s.zip_high64(g, g), s.zip_high64(b, b));
    if BYTES == 3 {
        s.store_rgb(r, g, b, low.each_mut());
        s.store_rgb(r_high, g_high, b_high, high.each_mut());
    } else {
        s.store_rgba(r, g, b, low.each_mut());
        s.store_rgba(r_high, g_high, b_high, high.each_mut());
    }
    for (part, &start) in at.iter().enumerate() {
        for (half, pixels) in halves.iter().enumerate() {
            let from = pixels
                .get(part)
                .and_then(|it| it.first_chunk::<{ 8 * 4 }>());
            let start = start + half * 8 * BYTES;
            let Some(to) = out.get_mut(start..start + 8 * BYTES) else {
                return false;
            };
            let Some(from) = from.and_then(|it| it.get(..8 * BYTES)) else {
                return false;
            };
            to.copy_from_slice(from);
        }
    }
    true
}

/// 16 bytes per part from `row`, from `at[part]`.
#[inline(always)]
pub(crate) fn load16<S: Simd<L>, const L: usize>(s: S, row: &[u8], at: [usize; L]) -> Option<S::V> {
    let mut chunks = [&[0u8; 16]; L];
    for (chunk, start) in chunks.iter_mut().zip(at) {
        *chunk = row.get(start..)?.first_chunk::<16>()?;
    }
    Some(s.load8(chunks))
}
