//! libjpeg's fancy upsampling of chroma (jdsample.c): each sample becomes two, blended with its
//! nearest neighbours, 16 samples (32 out) per 128 bits.
//! - `h2v1_fancy_upsample()`: `(3 * s + left + 1) >> 2`, `(3 * s + right + 2) >> 2`;
//! - `h2v2_fancy_upsample()`: the same on `3 * near + far` of two rows, with `+ 8` and `+ 7`, `>> 4`.

use super::color::load16;
use super::vector::Simd;

#[inline(always)]
fn thrice<S: Simd<L>, const L: usize>(s: S, a: S::V) -> S::V {
    s.add16(s.add16(a, a), a)
}

/// The 16-bit lanes of the low and of the high 8 bytes of each part.
#[inline(always)]
fn halves<S: Simd<L>, const L: usize>(s: S, bytes: S::V) -> [S::V; 2] {
    [s.zip_low8(bytes, s.zero()), s.zip_high8(bytes, s.zero())]
}

/// Blends the sums of each sample (`this`) with those to its left and right, and writes the 32
/// samples of each part to `out` at `at[part]`.
#[inline(always)]
fn blend<S: Simd<L>, const L: usize, const SHIFT: i32>(
    s: S,
    [left, this, right]: [[S::V; 2]; 3],
    [even_bias, odd_bias]: [i16; 2],
    out: &mut [u8],
    at: [usize; L],
) -> bool {
    let side = |[low, high]: [S::V; 2], bias: i16| {
        let bias = s.splat_i16(bias);
        let blend = |this: S::V, neighbour: S::V| {
            s.shr16::<SHIFT>(s.add16(s.add16(thrice(s, this), neighbour), bias))
        };
        let [this_low, this_high] = this;
        s.pack16(blend(this_low, low), blend(this_high, high))
    };
    let (even, odd) = (side(left, even_bias), side(right, odd_bias));
    let mut chunks = [[[0u8; 16]; L]; 2];
    let [first, second] = &mut chunks;
    s.store8(s.zip_low8(even, odd), first.each_mut());
    s.store8(s.zip_high8(even, odd), second.each_mut());
    for (part, &start) in at.iter().enumerate() {
        let Some(to) = out.get_mut(start..start + 32) else {
            return false;
        };
        let (Some(a), Some(b)) = (first.get(part), second.get(part)) else {
            return false;
        };
        let (to_a, to_b) = to.split_at_mut(16);
        to_a.copy_from_slice(a);
        to_b.copy_from_slice(b);
    }
    true
}

/// `row` starts one sample before the first. Returns how many samples are done.
#[inline(always)]
pub(crate) fn h2v1<S: Simd<L>, const L: usize>(
    s: S,
    row: &[u8],
    width: usize,
    out: &mut [u8],
) -> usize {
    let step = 16 * L;
    let mut x = 0;
    while x + step <= width {
        let at: [usize; L] = core::array::from_fn(|part| x + 16 * part);
        let load = |offset: usize| load16(s, row, at.map(|it| it + offset)).map(|it| halves(s, it));
        let (Some(left), Some(this), Some(right)) = (load(0), load(1), load(2)) else {
            break;
        };
        if !blend::<S, L, 2>(s, [left, this, right], [1, 2], out, at.map(|it| 2 * it)) {
            break;
        }
        x += step;
    }
    x
}

/// `near` and `far` start one sample before the first. Returns how many samples are done.
#[inline(always)]
pub(crate) fn h2v2<S: Simd<L>, const L: usize>(
    s: S,
    near: &[u8],
    far: &[u8],
    width: usize,
    out: &mut [u8],
) -> usize {
    let step = 16 * L;
    let mut x = 0;
    while x + step <= width {
        let at: [usize; L] = core::array::from_fn(|part| x + 16 * part);
        let sums = |offset: usize| {
            let near = halves(s, load16(s, near, at.map(|it| it + offset))?);
            let far = halves(s, load16(s, far, at.map(|it| it + offset))?);
            let ([near_low, near_high], [far_low, far_high]) = (near, far);
            Some([
                s.add16(thrice(s, near_low), far_low),
                s.add16(thrice(s, near_high), far_high),
            ])
        };
        let (Some(left), Some(this), Some(right)) = (sums(0), sums(1), sums(2)) else {
            break;
        };
        if !blend::<S, L, 4>(s, [left, this, right], [8, 7], out, at.map(|it| 2 * it)) {
            break;
        }
        x += step;
    }
    x
}
