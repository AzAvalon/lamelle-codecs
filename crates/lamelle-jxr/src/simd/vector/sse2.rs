//! SSE2, the baseline of x86-64: four blocks a group.

#[cfg(target_arch = "x86")]
use core::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

use super::super::lanes::{Group, above};
use super::{row16, row16_mut};
use crate::native::reconstruct::lanes::Lane;

/// SSE2, part of the target (`cfg(target_feature = "sse2")` on this module).
#[derive(Clone, Copy)]
pub(crate) struct Sse2;

/// Four 32-bit lanes.
#[derive(Clone, Copy)]
pub(crate) struct V(pub(super) __m128i);

impl Lane for V {
    #[inline(always)]
    fn add(self, other: Self) -> Self {
        // SAFETY: SSE2 is part of the target.
        Self(unsafe { _mm_add_epi32(self.0, other.0) })
    }
    #[inline(always)]
    fn sub(self, other: Self) -> Self {
        // SAFETY: SSE2 is part of the target.
        Self(unsafe { _mm_sub_epi32(self.0, other.0) })
    }
    #[inline(always)]
    fn add_const(self, value: i32) -> Self {
        // SAFETY: SSE2 is part of the target.
        Self(unsafe { _mm_add_epi32(self.0, _mm_set1_epi32(value)) })
    }
    #[inline(always)]
    fn shr(self, bits: u32) -> Self {
        // SAFETY: SSE2 is part of the target.
        Self(unsafe { _mm_sra_epi32(self.0, _mm_cvtsi32_si128(bits.cast_signed())) })
    }
    #[inline(always)]
    fn mul3(self) -> Self {
        // SAFETY: SSE2 is part of the target.
        Self(unsafe { _mm_add_epi32(self.0, _mm_add_epi32(self.0, self.0)) })
    }
    #[inline(always)]
    fn neg(self) -> Self {
        // SAFETY: SSE2 is part of the target.
        Self(unsafe { _mm_sub_epi32(_mm_setzero_si128(), self.0) })
    }
}

/// Transposes the 4 × 4 matrix of 32-bit values whose rows are `r`.
#[inline(always)]
pub(super) fn transpose([a, b, c, d]: [__m128i; 4]) -> [__m128i; 4] {
    // SAFETY: SSE2 is part of the target.
    unsafe {
        let ab0 = _mm_unpacklo_epi32(a, b);
        let ab1 = _mm_unpackhi_epi32(a, b);
        let cd0 = _mm_unpacklo_epi32(c, d);
        let cd1 = _mm_unpackhi_epi32(c, d);
        [
            _mm_unpacklo_epi64(ab0, cd0),
            _mm_unpackhi_epi64(ab0, cd0),
            _mm_unpacklo_epi64(ab1, cd1),
            _mm_unpackhi_epi64(ab1, cd1),
        ]
    }
}

/// The four columns of a row of four blocks.
#[inline(always)]
fn load_row(row: &[i32; 16]) -> [__m128i; 4] {
    let p = row.as_ptr().cast::<__m128i>();
    // SAFETY: `row` has 16 values: 4 unaligned loads of 4 within it.
    let a = unsafe { _mm_loadu_si128(p) };
    // SAFETY: as above.
    let b = unsafe { _mm_loadu_si128(p.add(1)) };
    // SAFETY: as above.
    let c = unsafe { _mm_loadu_si128(p.add(2)) };
    // SAFETY: as above.
    let d = unsafe { _mm_loadu_si128(p.add(3)) };
    transpose([a, b, c, d])
}

#[inline(always)]
fn store_row(row: &mut [i32; 16], columns: [__m128i; 4]) {
    let [a, b, c, d] = transpose(columns);
    let p = row.as_mut_ptr().cast::<__m128i>();
    // SAFETY: `row` has 16 values: 4 unaligned stores of 4 within it.
    unsafe { _mm_storeu_si128(p, a) };
    // SAFETY: as above.
    unsafe { _mm_storeu_si128(p.add(1), b) };
    // SAFETY: as above.
    unsafe { _mm_storeu_si128(p.add(2), c) };
    // SAFETY: as above.
    unsafe { _mm_storeu_si128(p.add(3), d) };
}

/// Whether the lanes of `bits` (ORs of values with their sign bits inverted) are below `bound`.
#[inline(always)]
pub(super) fn within(bits: __m128i, bound: u32) -> bool {
    // SAFETY: SSE2 is part of the target.
    unsafe {
        let high = _mm_and_si128(bits, _mm_set1_epi32(above(bound)));
        _mm_movemask_epi8(_mm_cmpeq_epi32(high, _mm_setzero_si128())) == 0xffff
    }
}

/// `v` with its bits inverted where negative.
#[inline(always)]
pub(super) fn magnitude(v: __m128i) -> __m128i {
    // SAFETY: SSE2 is part of the target.
    unsafe { _mm_xor_si128(v, _mm_srai_epi32::<31>(v)) }
}

#[inline(always)]
fn or(a: __m128i, b: __m128i) -> __m128i {
    // SAFETY: SSE2 is part of the target.
    unsafe { _mm_or_si128(a, b) }
}

impl Group for Sse2 {
    type V = V;
    const WIDTH: usize = 16;

    #[inline(always)]
    fn load(self, rows: [&[i32]; 4], x: usize, bound: u32) -> Option<([V; 16], bool)> {
        let [a, b, c, d] = [
            load_row(row16(rows[0], x)?),
            load_row(row16(rows[1], x)?),
            load_row(row16(rows[2], x)?),
            load_row(row16(rows[3], x)?),
        ];
        let all = [
            a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], c[0], c[1], c[2], c[3], d[0], d[1],
            d[2], d[3],
        ];
        let bits = all
            .iter()
            .fold(magnitude(all[0]), |bits, &v| or(bits, magnitude(v)));
        Some((all.map(V), within(bits, bound)))
    }

    #[inline(always)]
    fn store(self, rows: &mut [&mut [i32]; 4], x: usize, v: &[V; 16]) -> Option<()> {
        let [r0, r1, r2, r3] = rows;
        store_row(row16_mut(r0, x)?, [v[0].0, v[1].0, v[2].0, v[3].0]);
        store_row(row16_mut(r1, x)?, [v[4].0, v[5].0, v[6].0, v[7].0]);
        store_row(row16_mut(r2, x)?, [v[8].0, v[9].0, v[10].0, v[11].0]);
        store_row(row16_mut(r3, x)?, [v[12].0, v[13].0, v[14].0, v[15].0]);
        Some(())
    }
}
