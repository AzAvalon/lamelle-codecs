//! WebAssembly `simd128`, a compile-time feature: four blocks a group.

use core::arch::wasm32::*;

use super::super::lanes::{Group, above};
use super::{row16, row16_mut};
use crate::native::reconstruct::lanes::Lane;

#[derive(Clone, Copy)]
pub(crate) struct Wasm;

/// Four 32-bit lanes.
#[derive(Clone, Copy)]
pub(crate) struct V(v128);

impl Lane for V {
    #[inline(always)]
    fn add(self, other: Self) -> Self {
        Self(i32x4_add(self.0, other.0))
    }
    #[inline(always)]
    fn sub(self, other: Self) -> Self {
        Self(i32x4_sub(self.0, other.0))
    }
    #[inline(always)]
    fn add_const(self, value: i32) -> Self {
        Self(i32x4_add(self.0, i32x4_splat(value)))
    }
    #[inline(always)]
    fn shr(self, bits: u32) -> Self {
        Self(i32x4_shr(self.0, bits))
    }
    #[inline(always)]
    fn mul3(self) -> Self {
        Self(i32x4_add(self.0, i32x4_add(self.0, self.0)))
    }
    #[inline(always)]
    fn neg(self) -> Self {
        Self(i32x4_neg(self.0))
    }
}

#[inline(always)]
fn transpose([a, b, c, d]: [v128; 4]) -> [v128; 4] {
    let ab0 = i32x4_shuffle::<0, 4, 1, 5>(a, b);
    let ab1 = i32x4_shuffle::<2, 6, 3, 7>(a, b);
    let cd0 = i32x4_shuffle::<0, 4, 1, 5>(c, d);
    let cd1 = i32x4_shuffle::<2, 6, 3, 7>(c, d);
    [
        i64x2_shuffle::<0, 2>(ab0, cd0),
        i64x2_shuffle::<1, 3>(ab0, cd0),
        i64x2_shuffle::<0, 2>(ab1, cd1),
        i64x2_shuffle::<1, 3>(ab1, cd1),
    ]
}

#[inline(always)]
fn load_row(row: &[i32; 16]) -> [v128; 4] {
    let p = row.as_ptr().cast::<v128>();
    // SAFETY: `row` has 16 values: 4 unaligned loads of 4 within it.
    let a = unsafe { v128_load(p) };
    // SAFETY: as above.
    let b = unsafe { v128_load(p.add(1)) };
    // SAFETY: as above.
    let c = unsafe { v128_load(p.add(2)) };
    // SAFETY: as above.
    let d = unsafe { v128_load(p.add(3)) };
    transpose([a, b, c, d])
}

#[inline(always)]
fn store_row(row: &mut [i32; 16], columns: [v128; 4]) {
    let [a, b, c, d] = transpose(columns);
    let p = row.as_mut_ptr().cast::<v128>();
    // SAFETY: `row` has 16 values: 4 unaligned stores of 4 within it.
    unsafe { v128_store(p, a) };
    // SAFETY: as above.
    unsafe { v128_store(p.add(1), b) };
    // SAFETY: as above.
    unsafe { v128_store(p.add(2), c) };
    // SAFETY: as above.
    unsafe { v128_store(p.add(3), d) };
}

#[inline(always)]
fn magnitude(v: v128) -> v128 {
    v128_xor(v, i32x4_shr(v, 31))
}

impl Group for Wasm {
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
            .fold(magnitude(all[0]), |bits, &v| v128_or(bits, magnitude(v)));
        let high = v128_and(bits, i32x4_splat(above(bound)));
        Some((all.map(V), !v128_any_true(high)))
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
