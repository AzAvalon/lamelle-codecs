//! AVX2: eight blocks a group. Detected at run time: an [`Avx2`] value is the proof that the
//! processor has it, which makes its instructions sound to run.

#[cfg(target_arch = "x86")]
use core::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

use super::super::lanes::{Group, above};
use super::{row32, row32_mut};
use crate::native::reconstruct::lanes::Lane;

#[derive(Clone, Copy)]
pub(crate) struct Avx2(());

impl Avx2 {
    pub(crate) fn detect() -> Option<Self> {
        std::is_x86_feature_detected!("avx2").then_some(Self(()))
    }
}

/// Eight 32-bit lanes; made only from an [`Avx2`].
#[derive(Clone, Copy)]
pub(crate) struct V(__m256i);

impl Lane for V {
    #[inline(always)]
    fn add(self, other: Self) -> Self {
        // SAFETY: a `V` exists only on a processor with AVX2 (`Avx2::detect`).
        Self(unsafe { _mm256_add_epi32(self.0, other.0) })
    }
    #[inline(always)]
    fn sub(self, other: Self) -> Self {
        // SAFETY: as above.
        Self(unsafe { _mm256_sub_epi32(self.0, other.0) })
    }
    #[inline(always)]
    fn add_const(self, value: i32) -> Self {
        // SAFETY: as above.
        Self(unsafe { _mm256_add_epi32(self.0, _mm256_set1_epi32(value)) })
    }
    #[inline(always)]
    fn shr(self, bits: u32) -> Self {
        // SAFETY: as above.
        Self(unsafe { _mm256_sra_epi32(self.0, _mm_cvtsi32_si128(bits.cast_signed())) })
    }
    #[inline(always)]
    fn mul3(self) -> Self {
        // SAFETY: as above.
        Self(unsafe { _mm256_add_epi32(self.0, _mm256_add_epi32(self.0, self.0)) })
    }
    #[inline(always)]
    fn neg(self) -> Self {
        // SAFETY: as above.
        Self(unsafe { _mm256_sub_epi32(_mm256_setzero_si256(), self.0) })
    }
}

/// Transposes the 4 × 4 matrices of each 128-bit half of `r`.
#[inline(always)]
fn transpose([a, b, c, d]: [__m256i; 4]) -> [__m256i; 4] {
    // SAFETY: called from `Avx2` methods only.
    unsafe {
        let ab0 = _mm256_unpacklo_epi32(a, b);
        let ab1 = _mm256_unpackhi_epi32(a, b);
        let cd0 = _mm256_unpacklo_epi32(c, d);
        let cd1 = _mm256_unpackhi_epi32(c, d);
        [
            _mm256_unpacklo_epi64(ab0, cd0),
            _mm256_unpackhi_epi64(ab0, cd0),
            _mm256_unpacklo_epi64(ab1, cd1),
            _mm256_unpackhi_epi64(ab1, cd1),
        ]
    }
}

/// The four columns of a row of eight blocks: the low halves hold blocks 0, 2, 4, 6, the high
/// halves blocks 1, 3, 5, 7.
#[inline(always)]
fn load_row(row: &[i32; 32]) -> [__m256i; 4] {
    let p = row.as_ptr().cast::<__m256i>();
    // SAFETY: `row` has 32 values: 4 unaligned loads of 8 within it; AVX2 (`Avx2`).
    let a = unsafe { _mm256_loadu_si256(p) };
    // SAFETY: as above.
    let b = unsafe { _mm256_loadu_si256(p.add(1)) };
    // SAFETY: as above.
    let c = unsafe { _mm256_loadu_si256(p.add(2)) };
    // SAFETY: as above.
    let d = unsafe { _mm256_loadu_si256(p.add(3)) };
    transpose([a, b, c, d])
}

#[inline(always)]
fn store_row(row: &mut [i32; 32], columns: [__m256i; 4]) {
    let [a, b, c, d] = transpose(columns);
    let p = row.as_mut_ptr().cast::<__m256i>();
    // SAFETY: `row` has 32 values: 4 unaligned stores of 8 within it; AVX2 (`Avx2`).
    unsafe { _mm256_storeu_si256(p, a) };
    // SAFETY: as above.
    unsafe { _mm256_storeu_si256(p.add(1), b) };
    // SAFETY: as above.
    unsafe { _mm256_storeu_si256(p.add(2), c) };
    // SAFETY: as above.
    unsafe { _mm256_storeu_si256(p.add(3), d) };
}

#[inline(always)]
fn magnitude(v: __m256i) -> __m256i {
    // SAFETY: called from `Avx2` methods only.
    unsafe { _mm256_xor_si256(v, _mm256_srai_epi32::<31>(v)) }
}

#[inline(always)]
fn or(a: __m256i, b: __m256i) -> __m256i {
    // SAFETY: called from `Avx2` methods only.
    unsafe { _mm256_or_si256(a, b) }
}

#[inline(always)]
fn within(bits: __m256i, bound: u32) -> bool {
    // SAFETY: called from `Avx2` methods only.
    unsafe { _mm256_testz_si256(bits, _mm256_set1_epi32(above(bound))) == 1 }
}

impl Group for Avx2 {
    type V = V;
    const WIDTH: usize = 32;

    #[inline(always)]
    fn load(self, rows: [&[i32]; 4], x: usize, bound: u32) -> Option<([V; 16], bool)> {
        let [a, b, c, d] = [
            load_row(row32(rows[0], x)?),
            load_row(row32(rows[1], x)?),
            load_row(row32(rows[2], x)?),
            load_row(row32(rows[3], x)?),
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
        store_row(row32_mut(r0, x)?, [v[0].0, v[1].0, v[2].0, v[3].0]);
        store_row(row32_mut(r1, x)?, [v[4].0, v[5].0, v[6].0, v[7].0]);
        store_row(row32_mut(r2, x)?, [v[8].0, v[9].0, v[10].0, v[11].0]);
        store_row(row32_mut(r3, x)?, [v[12].0, v[13].0, v[14].0, v[15].0]);
        Some(())
    }
}
