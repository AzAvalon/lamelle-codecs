//! The 8 by 8 inverse DCT of `jpeg_idct_islow()` (jidctint.c) in the exact arithmetic of
//! libjpeg-turbo's x86 vector code (jidctint-sse2.asm, jidctint-avx2.asm), which every
//! libjpeg-turbo build for x86-64 runs. It differs from the C code only for coefficients that no
//! encoder writes (dequantized values past 16 bits), but there it gives the same bytes too:
//!
//! - coefficients are dequantized in 16 bits, wrapping;
//! - `in0 + in4`, `in0 - in4`, `in7 + in3` and `in5 + in1` are 16-bit sums, wrapping;
//! - every product is a 32-bit sum of two (`pmaddwd`), with the constants combined as below;
//! - pass 1 rounds and shifts by 11 and saturates to 16 bits; pass 2 by 18, saturates to 16 and
//!   then 8 signed bits, and adds 128;
//! - a column whose coefficients 1 to 7 are all zero (in the block: rows 1 to 7) takes
//!   `dequantized row 0 << 2` in 16 bits, wrapping, as pass 1's output.

use crate::coefficients::block::Block;

const CONST_BITS: u32 = 13;
const F_0_298: i32 = 2446;
const F_0_390: i32 = 3196;
const F_0_541: i32 = 4433;
const F_0_765: i32 = 6270;
const F_0_899: i32 = 7373;
const F_1_175: i32 = 9633;
const F_1_501: i32 = 12299;
const F_1_847: i32 = 15137;
const F_1_961: i32 = 16069;
const F_2_053: i32 = 16819;
const F_2_562: i32 = 20995;
const F_3_072: i32 = 25172;

/// Pass 1 and pass 2: the shift, and the rounding added before it.
pub(crate) const PASS1_SHIFT: u32 = 11;
pub(crate) const PASS2_SHIFT: u32 = 18;

/// One pass on 8 inputs (by frequency) to 8 outputs, each rounded, shifted and saturated to 16 bits.
#[inline(always)]
fn pass(input: [i16; 8], shift: u32) -> [i16; 8] {
    let [in0, in1, in2, in3, in4, in5, in6, in7] = input.map(i32::from);
    let wrap = |value: i32| i32::from(value as i16);
    // Even part.
    let tmp3 = in2
        .wrapping_mul(F_0_541 + F_0_765)
        .wrapping_add(in6.wrapping_mul(F_0_541));
    let tmp2 = in2
        .wrapping_mul(F_0_541)
        .wrapping_add(in6.wrapping_mul(F_0_541 - F_1_847));
    let tmp0 = wrap(in0 + in4) << CONST_BITS;
    let tmp1 = wrap(in0 - in4) << CONST_BITS;
    let (tmp10, tmp13) = (tmp0.wrapping_add(tmp3), tmp0.wrapping_sub(tmp3));
    let (tmp11, tmp12) = (tmp1.wrapping_add(tmp2), tmp1.wrapping_sub(tmp2));
    // Odd part.
    let (z3, z4) = (wrap(in7 + in3), wrap(in5 + in1));
    let z3_ = z3
        .wrapping_mul(F_1_175 - F_1_961)
        .wrapping_add(z4.wrapping_mul(F_1_175));
    let z4_ = z3
        .wrapping_mul(F_1_175)
        .wrapping_add(z4.wrapping_mul(F_1_175 - F_0_390));
    let odd0 = in7
        .wrapping_mul(F_0_298 - F_0_899)
        .wrapping_add(in1.wrapping_mul(-F_0_899))
        .wrapping_add(z3_);
    let odd3 = in7
        .wrapping_mul(-F_0_899)
        .wrapping_add(in1.wrapping_mul(F_1_501 - F_0_899))
        .wrapping_add(z4_);
    let odd1 = in5
        .wrapping_mul(F_2_053 - F_2_562)
        .wrapping_add(in3.wrapping_mul(-F_2_562))
        .wrapping_add(z4_);
    let odd2 = in5
        .wrapping_mul(-F_2_562)
        .wrapping_add(in3.wrapping_mul(F_3_072 - F_2_562))
        .wrapping_add(z3_);

    let round = 1 << (shift - 1);
    let out = |sum: i32| {
        (sum.wrapping_add(round) >> shift).clamp(i16::MIN.into(), i16::MAX.into()) as i16
    };
    [
        out(tmp10.wrapping_add(odd3)),
        out(tmp11.wrapping_add(odd2)),
        out(tmp12.wrapping_add(odd1)),
        out(tmp13.wrapping_add(odd0)),
        out(tmp13.wrapping_sub(odd0)),
        out(tmp12.wrapping_sub(odd1)),
        out(tmp11.wrapping_sub(odd2)),
        out(tmp10.wrapping_sub(odd3)),
    ]
}

/// Whether coefficients 1 to 7 of every column (rows 1 to 7 of the block) are zero.
#[inline(always)]
pub(crate) fn rows_after_first_are_zero(block: &Block) -> bool {
    let (_, rest) = block.0.split_at(8);
    rest.iter().fold(0, |all, &it| all | it) == 0
}

/// The sample value of pass 2 for a row whose only input is `first` (the vector code's shortcut).
#[inline(always)]
pub(crate) fn flat_sample(dc: i16, step: i16) -> u8 {
    let first = i32::from(dc.wrapping_mul(step).wrapping_shl(2));
    let value = ((first + 16) >> 5).clamp(i8::MIN.into(), i8::MAX.into());
    (value + 128) as u8
}

/// 8 rows of 8 samples.
#[inline(always)]
pub(super) fn transform(block: &Block, quant: &Block) -> [[u8; 8]; 8] {
    let row = |r: usize| -> [i16; 8] {
        core::array::from_fn(|c| {
            let at = 8 * r + c;
            let (coef, step) = (block.0.get(at).copied(), quant.0.get(at).copied());
            coef.unwrap_or(0).wrapping_mul(step.unwrap_or(0))
        })
    };
    // Pass 1, the columns: `columns[c][y]`.
    let columns: [[i16; 8]; 8] = if rows_after_first_are_zero(block) {
        row(0).map(|first| [first.wrapping_shl(2); 8])
    } else {
        let rows: [[i16; 8]; 8] = core::array::from_fn(row);
        core::array::from_fn(|c| {
            pass(
                rows.map(|row| row.get(c).copied().unwrap_or(0)),
                PASS1_SHIFT,
            )
        })
    };
    // Pass 2, the rows.
    core::array::from_fn(|y| {
        let input = columns.map(|column| column.get(y).copied().unwrap_or(0));
        pass(input, PASS2_SHIFT).map(|it| (it.clamp(i8::MIN.into(), i8::MAX.into()) + 128) as u8)
    })
}
