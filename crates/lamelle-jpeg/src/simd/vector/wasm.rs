//! WebAssembly SIMD (128-bit), when the module is built with `+simd128`. Its arithmetic is
//! safe; loads and stores take pointers.

use super::Simd;
use core::arch::wasm32::*;

#[derive(Clone, Copy)]
pub(crate) struct Wasm;

impl Simd<1> for Wasm {
    type V = v128;

    #[inline(always)]
    fn zero(self) -> v128 {
        i16x8_splat(0)
    }
    #[inline(always)]
    fn splat_i16(self, value: i16) -> v128 {
        i16x8_splat(value)
    }
    #[inline(always)]
    fn splat_i32(self, value: i32) -> v128 {
        i32x4_splat(value)
    }
    #[inline(always)]
    fn add16(self, a: v128, b: v128) -> v128 {
        i16x8_add(a, b)
    }
    #[inline(always)]
    fn sub16(self, a: v128, b: v128) -> v128 {
        i16x8_sub(a, b)
    }
    #[inline(always)]
    fn mul16(self, a: v128, b: v128) -> v128 {
        i16x8_mul(a, b)
    }
    #[inline(always)]
    fn add32(self, a: v128, b: v128) -> v128 {
        i32x4_add(a, b)
    }
    #[inline(always)]
    fn sub32(self, a: v128, b: v128) -> v128 {
        i32x4_sub(a, b)
    }
    #[inline(always)]
    fn madd(self, a: v128, b: v128) -> v128 {
        i32x4_dot_i16x8(a, b)
    }
    #[inline(always)]
    fn shl16<const N: i32>(self, a: v128) -> v128 {
        i16x8_shl(a, N.cast_unsigned())
    }
    #[inline(always)]
    fn pack16_signed(self, a: v128, b: v128) -> v128 {
        i8x16_narrow_i16x8(a, b)
    }
    #[inline(always)]
    fn xor(self, a: v128, b: v128) -> v128 {
        v128_xor(a, b)
    }
    #[inline(always)]
    fn shr16<const N: i32>(self, a: v128) -> v128 {
        i16x8_shr(a, N.cast_unsigned())
    }
    #[inline(always)]
    fn shr32<const N: i32>(self, a: v128) -> v128 {
        i32x4_shr(a, N.cast_unsigned())
    }
    #[inline(always)]
    fn pack32(self, a: v128, b: v128) -> v128 {
        i16x8_narrow_i32x4(a, b)
    }
    #[inline(always)]
    fn pack16(self, a: v128, b: v128) -> v128 {
        u8x16_narrow_i16x8(a, b)
    }
    #[inline(always)]
    fn zip_low8(self, a: v128, b: v128) -> v128 {
        i8x16_shuffle::<0, 16, 1, 17, 2, 18, 3, 19, 4, 20, 5, 21, 6, 22, 7, 23>(a, b)
    }
    #[inline(always)]
    fn zip_high8(self, a: v128, b: v128) -> v128 {
        i8x16_shuffle::<8, 24, 9, 25, 10, 26, 11, 27, 12, 28, 13, 29, 14, 30, 15, 31>(a, b)
    }
    #[inline(always)]
    fn zip_low16(self, a: v128, b: v128) -> v128 {
        i16x8_shuffle::<0, 8, 1, 9, 2, 10, 3, 11>(a, b)
    }
    #[inline(always)]
    fn zip_high16(self, a: v128, b: v128) -> v128 {
        i16x8_shuffle::<4, 12, 5, 13, 6, 14, 7, 15>(a, b)
    }
    #[inline(always)]
    fn zip_low32(self, a: v128, b: v128) -> v128 {
        i32x4_shuffle::<0, 4, 1, 5>(a, b)
    }
    #[inline(always)]
    fn zip_high32(self, a: v128, b: v128) -> v128 {
        i32x4_shuffle::<2, 6, 3, 7>(a, b)
    }
    #[inline(always)]
    fn zip_low64(self, a: v128, b: v128) -> v128 {
        i64x2_shuffle::<0, 2>(a, b)
    }
    #[inline(always)]
    fn zip_high64(self, a: v128, b: v128) -> v128 {
        i64x2_shuffle::<1, 3>(a, b)
    }

    #[inline(always)]
    fn load16(self, [row]: [&[i16; 8]; 1]) -> v128 {
        // SAFETY: reads the 16 bytes of `row`; WebAssembly loads need no alignment.
        unsafe { v128_load(row.as_ptr().cast()) }
    }
    #[inline(always)]
    fn load8(self, [row]: [&[u8; 16]; 1]) -> v128 {
        // SAFETY: reads the 16 bytes of `row`.
        unsafe { v128_load(row.as_ptr().cast()) }
    }
    #[inline(always)]
    fn store_low8(self, v: v128, [out]: [&mut [u8; 8]; 1]) {
        // SAFETY: writes the 8 bytes of `out`.
        unsafe { v128_store64_lane::<0>(v, out.as_mut_ptr().cast()) }
    }
    #[inline(always)]
    fn store8(self, v: v128, [out]: [&mut [u8; 16]; 1]) {
        // SAFETY: writes the 16 bytes of `out`.
        unsafe { v128_store(out.as_mut_ptr().cast(), v) }
    }
    #[inline(always)]
    fn store16_in32<const AT: usize>(self, v: v128, [out]: [&mut [u8; 32]; 1]) {
        const { assert!(AT <= 16) };
        let to = out.as_mut_ptr().wrapping_add(AT);
        // SAFETY: writes 16 bytes from `AT`, which is at most 16, of the 32 of `out`.
        unsafe { v128_store(to.cast(), v) }
    }
    #[inline(always)]
    fn store_rgb(self, r: v128, g: v128, b: v128, [out]: [&mut [u8; 32]; 1]) {
        // r0 g0 r1 g1 ... r7 g7, then the 8 blues after it.
        let red_green = self.zip_low8(r, g);
        let [first, second] = {
            [
                i8x16_shuffle::<0, 1, 16, 2, 3, 17, 4, 5, 18, 6, 7, 19, 8, 9, 20, 10>(red_green, b),
                i8x16_shuffle::<11, 21, 12, 13, 22, 14, 15, 23, 0, 0, 0, 0, 0, 0, 0, 0>(
                    red_green, b,
                ),
            ]
        };
        let to = out.as_mut_ptr();
        // SAFETY: writes bytes 0 to 16 of the 32 of `out`.
        unsafe { v128_store(to.cast(), first) };
        // SAFETY: writes bytes 16 to 32 of the 32 of `out`.
        unsafe { v128_store(to.wrapping_add(16).cast(), second) };
    }
}
