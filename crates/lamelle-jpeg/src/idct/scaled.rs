//! The other sizes: `N` by `N` samples from the 8 by 8 coefficients, as sums of weighted
//! coefficients ([`super::weights`]), in the arithmetic of the libjpeg-turbo code that runs
//! each size on x86-64, so that every input gives libjpeg-turbo's bytes:
//!
//! - 4 and 2 ([`reduced`]): its vector code (jidctred-sse2.asm). Coefficients dequantized in 16
//!   bits, pass 1 rounded and saturated to 16 bits, pass 2 to 16 then 8 signed bits, plus 128. For
//!   4, a column whose coefficients 1, 2, 3, 5, 6 and 7 are zero takes `dequantized row 0 << 2`,
//!   wrapping in 16 bits. For 2, column 0 of pass 1 stays 32 bits (not saturated), and pass 2
//!   takes it shifted left by 15, wrapping.
//! - 1, 3, 5, 6, 7, 10, 12 and 14 ([`exact`]): its C code (jidctred.c, jidctint.c). Exact sums;
//!   the result is limited by its `range_limit` table, which wraps it to 10 bits first.

use super::weights::Basis;
use crate::coefficients::block::Block;

/// libjpeg's `range_limit[x & RANGE_MASK]` of an IDCT output: `x` wrapped to 10 bits, clamped, and
/// shifted by 128.
#[inline(always)]
pub(crate) fn range_limit(x: i64) -> u8 {
    let wrapped = ((x & 1023) ^ 512) - 512;
    (wrapped.clamp(-128, 127) + 128) as u8
}

/// The coefficients times their quantization steps: in 16 bits, wrapping (`WRAP`), or exactly.
#[inline(always)]
fn dequantize<const WRAP: bool>(block: &Block, quant: &Block) -> [[i64; 8]; 8] {
    core::array::from_fn(|y| {
        core::array::from_fn(|x| {
            let at = 8 * y + x;
            let (coef, step) = (
                block.0.get(at).copied().unwrap_or(0),
                quant.0.get(at).copied().unwrap_or(0),
            );
            if WRAP {
                i64::from(coef.wrapping_mul(step))
            } else {
                i64::from(coef) * i64::from(step)
            }
        })
    })
}

/// The sum of the weighted `inputs`, in 32 bits wrapping (`WRAP`) or exactly.
#[inline(always)]
fn weigh<const WRAP: bool>(inputs: impl Iterator<Item = i64>, weights: &[i32; 8]) -> i64 {
    let mut sum = 0i64;
    for (input, &weight) in inputs.zip(weights) {
        sum += input * i64::from(weight);
    }
    if WRAP { i64::from(sum as i32) } else { sum }
}

/// Sizes 4 and 2, as libjpeg-turbo's SSE2 code: `N` rows, in the first `N` of each.
#[inline(always)]
pub(super) fn reduced<const N: usize>(
    basis: &Basis<N>,
    block: &Block,
    quant: &Block,
) -> [[u8; 16]; N] {
    let input = dequantize::<true>(block, quant);
    let (shift1, shift2) = (11 + basis.extra_bits, 18 + basis.extra_bits);
    let round = |sum: i64, shift: u32| (sum as i32).wrapping_add(1 << (shift - 1)) >> shift;
    let saturate = |sum: i64, shift: u32| round(sum, shift).clamp(i16::MIN.into(), i16::MAX.into());
    // libjpeg-turbo's shortcut of 4 by 4: rows 1, 2, 3, 5, 6 and 7 zero (row 4 has no weight).
    let shortcut = N == 4
        && [1, 2, 3, 5, 6, 7].iter().all(|&r| {
            block
                .0
                .get(8 * r..8 * r + 8)
                .is_some_and(|row| row.iter().all(|&it| it == 0))
        });
    // Pass 1, the columns: `rows[y][x]`.
    let rows: [[i32; 8]; N] = core::array::from_fn(|y| {
        let weights = basis.weights.get(y).copied().unwrap_or_default();
        core::array::from_fn(|x| {
            if shortcut {
                let first = input
                    .first()
                    .and_then(|row| row.get(x))
                    .copied()
                    .unwrap_or(0);
                return i32::from((first as i16).wrapping_shl(2));
            }
            let sum = weigh::<true>(
                input.iter().map(|row| row.get(x).copied().unwrap_or(0)),
                &weights,
            );
            if N == 2 && x == 0 {
                round(sum, shift1)
            } else {
                saturate(sum, shift1)
            }
        })
    });
    // Pass 2, the rows.
    rows.map(|row| {
        core::array::from_fn(|x| {
            let weights = basis.weights.get(x).copied().unwrap_or_default();
            // (for 2, column 0's weight is 1 << 15: the 32-bit sum is its shift, wrapping)
            let value = saturate(
                weigh::<true>(row.iter().map(|&it| i64::from(it)), &weights),
                shift2,
            );
            (value.clamp(i8::MIN.into(), i8::MAX.into()) + 128) as u8
        })
    })
}

/// The C sizes: `N` rows, in the first `N` of each.
#[inline(always)]
pub(super) fn exact<const N: usize>(
    basis: &Basis<N>,
    block: &Block,
    quant: &Block,
) -> [[u8; 16]; N] {
    let input = dequantize::<false>(block, quant);
    let (shift1, shift2) = (11 + basis.extra_bits, 18 + basis.extra_bits);
    // Pass 1, rounded; pass 2 rounds through what it adds to column 0 (`+ (1 << 4)`).
    let rows: [[i64; 8]; N] = core::array::from_fn(|y| {
        let weights = basis.weights.get(y).copied().unwrap_or_default();
        core::array::from_fn(|x| {
            let sum = weigh::<false>(
                input.iter().map(|row| row.get(x).copied().unwrap_or(0)),
                &weights,
            );
            i64::from(((sum + (1 << (shift1 - 1))) >> shift1) as i32)
        })
    });
    rows.map(|row| {
        core::array::from_fn(|x| {
            let weights = basis.weights.get(x).copied().unwrap_or_default();
            let sum = weigh::<false>(row.iter().copied(), &weights);
            range_limit((sum + (1 << (shift2 - 1))) >> shift2)
        })
    })
}

/// Size 1 (`jpeg_idct_1x1()`): the rounded mean.
#[inline(always)]
pub(crate) fn one(dc: i16, step: i16) -> u8 {
    range_limit((i64::from(dc) * i64::from(step) + 4) >> 3)
}
