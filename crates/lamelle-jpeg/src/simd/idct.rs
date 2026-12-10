//! The inverse DCT for 8 and 4 samples a side, in the arithmetic of libjpeg-turbo's x86 vector code
//! (jidctint-avx2.asm, jidctred-sse2.asm), as the scalar code ([`crate::idct`]) computes it, so
//! the same bytes for every input.

use super::vector::Simd;
use crate::coefficients::block::Block;

const F_0_298: i16 = 2446;
const F_0_390: i16 = 3196;
const F_0_541: i16 = 4433;
const F_0_765: i16 = 6270;
const F_0_899: i16 = 7373;
const F_1_175: i16 = 9633;
const F_1_501: i16 = 12299;
const F_1_847: i16 = 15137;
const F_1_961: i16 = 16069;
const F_2_053: i16 = 16819;
const F_2_562: i16 = 20995;
const F_3_072: i16 = 25172;

/// Transposes 8 rows of 8 16-bit lanes.
#[inline(always)]
fn transpose<S: Simd<L>, const L: usize>(s: S, r: [S::V; 8]) -> [S::V; 8] {
    let a = [
        s.zip_low16(r[0], r[1]),
        s.zip_high16(r[0], r[1]),
        s.zip_low16(r[2], r[3]),
        s.zip_high16(r[2], r[3]),
        s.zip_low16(r[4], r[5]),
        s.zip_high16(r[4], r[5]),
        s.zip_low16(r[6], r[7]),
        s.zip_high16(r[6], r[7]),
    ];
    let b = [
        s.zip_low32(a[0], a[2]),
        s.zip_high32(a[0], a[2]),
        s.zip_low32(a[1], a[3]),
        s.zip_high32(a[1], a[3]),
        s.zip_low32(a[4], a[6]),
        s.zip_high32(a[4], a[6]),
        s.zip_low32(a[5], a[7]),
        s.zip_high32(a[5], a[7]),
    ];
    [
        s.zip_low64(b[0], b[4]),
        s.zip_high64(b[0], b[4]),
        s.zip_low64(b[1], b[5]),
        s.zip_high64(b[1], b[5]),
        s.zip_low64(b[2], b[6]),
        s.zip_high64(b[2], b[6]),
        s.zip_low64(b[3], b[7]),
        s.zip_high64(b[3], b[7]),
    ]
}

/// The rows of `L` blocks, dequantized in 16 bits.
#[inline(always)]
#[expect(clippy::indexing_slicing, reason = "constant indices, below 8")]
fn dequantize<S: Simd<L>, const L: usize>(s: S, blocks: [&Block; L], quant: &Block) -> [S::V; 8] {
    let quant_rows = quant.0.as_chunks::<8>().0;
    core::array::from_fn(|r| {
        let coefficients = blocks.map(|block| &block.0.as_chunks::<8>().0[r]);
        s.mul16(s.load16(coefficients), s.load16([&quant_rows[r]; L]))
    })
}

/// The 8 rows of 16-bit samples less 128 to bytes: saturated to signed 8 bits, plus 128.
#[inline(always)]
#[expect(clippy::indexing_slicing, reason = "y is below 8")]
fn to_bytes<S: Simd<L>, const L: usize>(s: S, rows: [S::V; 8], size: usize) -> [[[u8; 8]; 8]; L] {
    let center = s.splat_i16(0x8080_u16.cast_signed());
    let mut out = [[[0; 8]; 8]; L];
    for (y, row) in rows.into_iter().enumerate().take(size) {
        let bytes = s.xor(s.pack16_signed(row, row), center);
        s.store_low8(bytes, out.each_mut().map(|it| &mut it[y]));
    }
    out
}

/// One pass of jidctint-avx2.asm's `DODCT`: 8 rows in (16-bit, by frequency), 8 out, rounded,
/// shifted by `SHIFT` and saturated to 16 bits.
#[inline(always)]
#[expect(clippy::indexing_slicing, reason = "constant indices, below 8 and 2")]
fn islow_pass<S: Simd<L>, const L: usize, const SHIFT: i32>(s: S, rows: &[S::V; 8]) -> [S::V; 8] {
    let [in0, in1, in2, in3, in4, in5, in6, in7] = *rows;
    let zip = |a: S::V, b: S::V| [s.zip_low16(a, b), s.zip_high16(a, b)];
    let round = s.splat_i32(1 << (SHIFT - 1));
    let zero = s.zero();
    let (sum04, difference04) = (s.add16(in0, in4), s.sub16(in0, in4));
    let (z3, z4) = (s.add16(in7, in3), s.add16(in5, in1));
    let (in26, in71, in53, z34) = (zip(in2, in6), zip(in7, in1), zip(in5, in3), zip(z3, z4));
    let (shifted_sum, shifted_difference) = (zip(zero, sum04), zip(zero, difference04));
    let half = |h: usize| {
        // Even part: `in0 ± in4` in 16 bits, then shifted left by 13 (`<< 16 >> 3`).
        let tmp3 = s.madd(in26[h], s.pair(F_0_541 + F_0_765, F_0_541));
        let tmp2 = s.madd(in26[h], s.pair(F_0_541, F_0_541 - F_1_847));
        let tmp0 = s.shr32::<3>(shifted_sum[h]);
        let tmp1 = s.shr32::<3>(shifted_difference[h]);
        let (tmp10, tmp13) = (s.add32(tmp0, tmp3), s.sub32(tmp0, tmp3));
        let (tmp11, tmp12) = (s.add32(tmp1, tmp2), s.sub32(tmp1, tmp2));
        // Odd part.
        let z3 = s.madd(z34[h], s.pair(F_1_175 - F_1_961, F_1_175));
        let z4 = s.madd(z34[h], s.pair(F_1_175, F_1_175 - F_0_390));
        let odd0 = s.add32(s.madd(in71[h], s.pair(F_0_298 - F_0_899, -F_0_899)), z3);
        let odd3 = s.add32(s.madd(in71[h], s.pair(-F_0_899, F_1_501 - F_0_899)), z4);
        let odd1 = s.add32(s.madd(in53[h], s.pair(F_2_053 - F_2_562, -F_2_562)), z4);
        let odd2 = s.add32(s.madd(in53[h], s.pair(-F_2_562, F_3_072 - F_2_562)), z3);
        let out = |sum: S::V| s.shr32::<SHIFT>(s.add32(sum, round));
        [
            out(s.add32(tmp10, odd3)),
            out(s.add32(tmp11, odd2)),
            out(s.add32(tmp12, odd1)),
            out(s.add32(tmp13, odd0)),
            out(s.sub32(tmp13, odd0)),
            out(s.sub32(tmp12, odd1)),
            out(s.sub32(tmp11, odd2)),
            out(s.sub32(tmp10, odd3)),
        ]
    };
    let (low, high) = (half(0), half(1));
    core::array::from_fn(|y| s.pack32(low[y], high[y]))
}

/// `L` blocks of 8 by 8 (jidctint-avx2.asm). With `SHORTCUT`, blocks whose rows 1 to 7 are zero:
/// pass 1 is `dequantized row 0 << 2` in 16 bits.
#[inline(always)]
pub(crate) fn islow<S: Simd<L>, const L: usize, const SHORTCUT: bool>(
    s: S,
    blocks: [&Block; L],
    quant: &Block,
) -> [[[u8; 8]; 8]; L] {
    let rows = dequantize(s, blocks, quant);
    let first = if SHORTCUT {
        [s.shl16::<2>(rows[0]); 8]
    } else {
        islow_pass::<S, L, 11>(s, &rows)
    };
    let columns = transpose(s, first);
    to_bytes(s, transpose(s, islow_pass::<S, L, 18>(s, &columns)), 8)
}

/// Per output sample `y` of the first half of 4: the weights of rows (0, 4), (2, 6), (1, 3), (5, 7)
/// (jidctred.c multiplied out; row 4 has none).
const REDUCED_4: [[[i16; 2]; 4]; 2] = [
    [[16384, 0], [15137, -6270], [20995, 7373], [-4926, -4176]],
    [[16384, 0], [-15137, 6270], [8697, -17799], [11893, -1730]],
];

/// One pass of the reduced transform to 4: 8 rows in, 4 out (then zeros), rounded, shifted by
/// `SHIFT` and saturated to 16 bits (jidctred-sse2.asm).
#[inline(always)]
#[expect(clippy::indexing_slicing, reason = "constant indices, below 8 and 4")]
fn reduced_pass<S: Simd<L>, const L: usize, const SHIFT: i32>(s: S, rows: &[S::V; 8]) -> [S::V; 8] {
    let pair = |a: usize, b: usize| {
        [
            s.zip_low16(rows[a], rows[b]),
            s.zip_high16(rows[a], rows[b]),
        ]
    };
    let inputs = [pair(0, 4), pair(2, 6), pair(1, 3), pair(5, 7)];
    let round = s.splat_i32(1 << (SHIFT - 1));
    let mut out = [s.zero(); 8];
    for (y, pairs) in REDUCED_4.iter().enumerate() {
        let w = pairs.map(|[first, second]| s.pair(first, second));
        let half = |h: usize| {
            let weigh = |i: usize| s.madd(inputs[i][h], w[i]);
            let even = s.add32(weigh(0), weigh(1));
            let odd = s.add32(weigh(2), weigh(3));
            let out = |sum: S::V| s.shr32::<SHIFT>(s.add32(sum, round));
            [out(s.add32(even, odd)), out(s.sub32(even, odd))]
        };
        let ([upper_low, lower_low], [upper_high, lower_high]) = (half(0), half(1));
        out[y] = s.pack32(upper_low, upper_high);
        out[3 - y] = s.pack32(lower_low, lower_high);
    }
    out
}

/// `L` blocks to 4 by 4 (jidctred-sse2.asm). With `SHORTCUT`, blocks whose rows 1, 2, 3, 5, 6 and
/// 7 are zero: pass 1 is `dequantized row 0 << 2` in 16 bits.
#[inline(always)]
pub(crate) fn reduced4<S: Simd<L>, const L: usize, const SHORTCUT: bool>(
    s: S,
    blocks: [&Block; L],
    quant: &Block,
) -> [[[u8; 8]; 8]; L] {
    let rows = dequantize(s, blocks, quant);
    let first = if SHORTCUT {
        let row = s.shl16::<2>(rows[0]);
        [row, row, row, row, s.zero(), s.zero(), s.zero(), s.zero()]
    } else {
        reduced_pass::<S, L, 12>(s, &rows)
    };
    let columns = transpose(s, first);
    to_bytes(s, transpose(s, reduced_pass::<S, L, 19>(s, &columns)), 4)
}
