//! 8-bit output stores: each sample `clamp((s + addition) >> shift, 0, 255)`, and the largest
//! input, which the caller checks for overflow (a sample above `i32::MAX - addition` fails the
//! decode, so what the wrapping add stores for it is never seen).

use super::isa::Isa;

/// Stores the samples of `source` into `target` (as long), and returns the largest; the vector
/// part of the row only: `None` when there are no vectors, else the samples stored (a multiple of
/// 16 or 32) and their largest.
pub(crate) fn pack_u8(
    source: &[i32],
    target: &mut [u8],
    addition: i32,
    shift: u32,
) -> Option<(usize, i32)> {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[target_feature(enable = "avx2")]
    fn avx2(
        _token: super::vector::Avx2,
        source: &[i32],
        target: &mut [u8],
        addition: i32,
        shift: u32,
    ) -> (usize, i32) {
        x86::avx2(source, target, addition, shift)
    }
    match Isa::current() {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        Isa::Avx2 => {
            let token = super::vector::Avx2::detect()?;
            // SAFETY: the processor has AVX2 (`Avx2::detect`).
            Some(unsafe { avx2(token, source, target, addition, shift) })
        }
        #[cfg(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ))]
        Isa::Sse2 => Some(x86::sse2(source, target, addition, shift)),
        #[cfg(target_arch = "aarch64")]
        Isa::Neon => Some(neon(source, target, addition, shift)),
        #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
        Isa::Simd128 => Some(wasm(source, target, addition, shift)),
        _ => None,
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod x86 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;

    /// AVX2, 32 samples a step; called from a function with AVX2 enabled only.
    #[inline(always)]
    pub(super) fn avx2(
        source: &[i32],
        target: &mut [u8],
        addition: i32,
        shift: u32,
    ) -> (usize, i32) {
        let mut done = 0;
        // SAFETY: AVX2 (the caller's `target_feature`).
        let (add, count, order) = unsafe {
            (
                _mm256_set1_epi32(addition),
                _mm_cvtsi32_si128(shift.cast_signed()),
                _mm256_setr_epi32(0, 4, 1, 5, 2, 6, 3, 7),
            )
        };
        // SAFETY: as above.
        let mut peak = unsafe { _mm256_set1_epi32(i32::MIN) };
        for (source, target) in source
            .as_chunks::<32>()
            .0
            .iter()
            .zip(target.as_chunks_mut::<32>().0.iter_mut())
        {
            let p = source.as_ptr().cast::<__m256i>();
            // SAFETY: `source` has 32 values: 4 unaligned loads of 8 within it.
            let a = unsafe { _mm256_loadu_si256(p) };
            // SAFETY: as above.
            let b = unsafe { _mm256_loadu_si256(p.add(1)) };
            // SAFETY: as above.
            let c = unsafe { _mm256_loadu_si256(p.add(2)) };
            // SAFETY: as above.
            let d = unsafe { _mm256_loadu_si256(p.add(3)) };
            // SAFETY: AVX2 (the caller's `target_feature`).
            let bytes = unsafe {
                peak = _mm256_max_epi32(
                    _mm256_max_epi32(peak, a),
                    _mm256_max_epi32(b, _mm256_max_epi32(c, d)),
                );
                let [a, b, c, d] =
                    [a, b, c, d].map(|v| _mm256_sra_epi32(_mm256_add_epi32(v, add), count));
                let bytes = _mm256_packus_epi16(_mm256_packs_epi32(a, b), _mm256_packs_epi32(c, d));
                _mm256_permutevar8x32_epi32(bytes, order)
            };
            // SAFETY: `target` has 32 bytes: one unaligned store.
            unsafe { _mm256_storeu_si256(target.as_mut_ptr().cast::<__m256i>(), bytes) };
            done += 32;
        }
        let mut lanes = [0_i32; 8];
        // SAFETY: `lanes` has 8 values: one unaligned store.
        unsafe { _mm256_storeu_si256(lanes.as_mut_ptr().cast::<__m256i>(), peak) };
        (done, lanes.into_iter().fold(i32::MIN, i32::max))
    }

    /// The larger of each lane of `a` and `b` (SSE2 has no `pmaxsd`).
    #[cfg(target_feature = "sse2")]
    #[inline(always)]
    fn max(a: __m128i, b: __m128i) -> __m128i {
        // SAFETY: SSE2 is part of the target.
        unsafe {
            let greater = _mm_cmpgt_epi32(a, b);
            _mm_or_si128(_mm_and_si128(greater, a), _mm_andnot_si128(greater, b))
        }
    }

    /// SSE2, 16 samples a step.
    #[cfg(target_feature = "sse2")]
    pub(super) fn sse2(
        source: &[i32],
        target: &mut [u8],
        addition: i32,
        shift: u32,
    ) -> (usize, i32) {
        let mut done = 0;
        // SAFETY: SSE2 is part of the target.
        let (add, count) = unsafe {
            (
                _mm_set1_epi32(addition),
                _mm_cvtsi32_si128(shift.cast_signed()),
            )
        };
        // SAFETY: as above.
        let mut peak = unsafe { _mm_set1_epi32(i32::MIN) };
        for (source, target) in source
            .as_chunks::<16>()
            .0
            .iter()
            .zip(target.as_chunks_mut::<16>().0.iter_mut())
        {
            let p = source.as_ptr().cast::<__m128i>();
            // SAFETY: `source` has 16 values: 4 unaligned loads of 4 within it.
            let a = unsafe { _mm_loadu_si128(p) };
            // SAFETY: as above.
            let b = unsafe { _mm_loadu_si128(p.add(1)) };
            // SAFETY: as above.
            let c = unsafe { _mm_loadu_si128(p.add(2)) };
            // SAFETY: as above.
            let d = unsafe { _mm_loadu_si128(p.add(3)) };
            peak = max(max(peak, a), max(b, max(c, d)));
            // SAFETY: SSE2 is part of the target.
            let bytes = unsafe {
                let [a, b, c, d] =
                    [a, b, c, d].map(|v| _mm_sra_epi32(_mm_add_epi32(v, add), count));
                _mm_packus_epi16(_mm_packs_epi32(a, b), _mm_packs_epi32(c, d))
            };
            // SAFETY: `target` has 16 bytes: one unaligned store.
            unsafe { _mm_storeu_si128(target.as_mut_ptr().cast::<__m128i>(), bytes) };
            done += 16;
        }
        let mut lanes = [0_i32; 4];
        // SAFETY: `lanes` has 4 values: one unaligned store.
        unsafe { _mm_storeu_si128(lanes.as_mut_ptr().cast::<__m128i>(), peak) };
        (done, lanes.into_iter().fold(i32::MIN, i32::max))
    }
}

/// NEON, 16 samples a step.
#[cfg(target_arch = "aarch64")]
#[allow(clippy::multiple_unsafe_ops_per_block)]
fn neon(source: &[i32], target: &mut [u8], addition: i32, shift: u32) -> (usize, i32) {
    use core::arch::aarch64::*;
    let mut done = 0;
    // SAFETY: NEON is part of the target.
    let (add, count) = unsafe { (vdupq_n_s32(addition), vdupq_n_s32(-shift.cast_signed())) };
    // SAFETY: as above.
    let mut peak = unsafe { vdupq_n_s32(i32::MIN) };
    for (source, target) in source
        .as_chunks::<16>()
        .0
        .iter()
        .zip(target.as_chunks_mut::<16>().0.iter_mut())
    {
        let p = source.as_ptr();
        // SAFETY: `source` has 16 values: 4 loads of 4 within it.
        let a = unsafe { vld1q_s32(p) };
        // SAFETY: as above.
        let b = unsafe { vld1q_s32(p.add(4)) };
        // SAFETY: as above.
        let c = unsafe { vld1q_s32(p.add(8)) };
        // SAFETY: as above.
        let d = unsafe { vld1q_s32(p.add(12)) };
        // SAFETY: NEON is part of the target.
        let bytes = unsafe {
            peak = vmaxq_s32(vmaxq_s32(peak, a), vmaxq_s32(b, vmaxq_s32(c, d)));
            let [a, b, c, d] =
                [a, b, c, d].map(|v| vqmovun_s32(vshlq_s32(vaddq_s32(v, add), count)));
            vcombine_u8(
                vqmovn_u16(vcombine_u16(a, b)),
                vqmovn_u16(vcombine_u16(c, d)),
            )
        };
        // SAFETY: `target` has 16 bytes: one store.
        unsafe { vst1q_u8(target.as_mut_ptr(), bytes) };
        done += 16;
    }
    // SAFETY: NEON is part of the target.
    (done, unsafe { vmaxvq_s32(peak) })
}

/// WebAssembly `simd128`, 16 samples a step.
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
fn wasm(source: &[i32], target: &mut [u8], addition: i32, shift: u32) -> (usize, i32) {
    use core::arch::wasm32::*;
    let mut done = 0;
    let add = i32x4_splat(addition);
    let mut peak = i32x4_splat(i32::MIN);
    for (source, target) in source
        .as_chunks::<16>()
        .0
        .iter()
        .zip(target.as_chunks_mut::<16>().0.iter_mut())
    {
        let p = source.as_ptr().cast::<v128>();
        // SAFETY: `source` has 16 values: 4 unaligned loads of 4 within it.
        let a = unsafe { v128_load(p) };
        // SAFETY: as above.
        let b = unsafe { v128_load(p.add(1)) };
        // SAFETY: as above.
        let c = unsafe { v128_load(p.add(2)) };
        // SAFETY: as above.
        let d = unsafe { v128_load(p.add(3)) };
        peak = i32x4_max(i32x4_max(peak, a), i32x4_max(b, i32x4_max(c, d)));
        let [a, b, c, d] = [a, b, c, d].map(|v| i32x4_shr(i32x4_add(v, add), shift));
        let bytes = u8x16_narrow_i16x8(i16x8_narrow_i32x4(a, b), i16x8_narrow_i32x4(c, d));
        // SAFETY: `target` has 16 bytes: one unaligned store.
        unsafe { v128_store(target.as_mut_ptr().cast::<v128>(), bytes) };
        done += 16;
    }
    let lanes = [
        i32x4_extract_lane::<0>(peak),
        i32x4_extract_lane::<1>(peak),
        i32x4_extract_lane::<2>(peak),
        i32x4_extract_lane::<3>(peak),
    ];
    (done, lanes.into_iter().fold(i32::MIN, i32::max))
}
