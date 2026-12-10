//! NEON, part of every `AArch64` processor: four blocks a group.

use core::arch::aarch64::*;

use super::super::lanes::{Group, above};
use super::{row16, row16_mut};
use crate::native::reconstruct::lanes::Lane;

#[derive(Clone, Copy)]
pub(crate) struct Neon;

/// Four 32-bit lanes.
#[derive(Clone, Copy)]
pub(crate) struct V(int32x4_t);

impl Lane for V {
    #[inline(always)]
    fn add(self, other: Self) -> Self {
        // SAFETY: NEON is part of the target.
        Self(unsafe { vaddq_s32(self.0, other.0) })
    }
    #[inline(always)]
    fn sub(self, other: Self) -> Self {
        // SAFETY: NEON is part of the target.
        Self(unsafe { vsubq_s32(self.0, other.0) })
    }
    #[inline(always)]
    fn add_const(self, value: i32) -> Self {
        // SAFETY: NEON is part of the target.
        Self(unsafe { vaddq_s32(self.0, vdupq_n_s32(value)) })
    }
    #[inline(always)]
    fn shr(self, bits: u32) -> Self {
        // SAFETY: NEON is part of the target.
        Self(unsafe { vshlq_s32(self.0, vdupq_n_s32(-bits.cast_signed())) })
    }
    #[inline(always)]
    fn mul3(self) -> Self {
        // SAFETY: NEON is part of the target.
        Self(unsafe { vaddq_s32(self.0, vaddq_s32(self.0, self.0)) })
    }
    #[inline(always)]
    fn neg(self) -> Self {
        // SAFETY: NEON is part of the target.
        Self(unsafe { vnegq_s32(self.0) })
    }
}

#[inline(always)]
fn magnitude(v: int32x4_t) -> int32x4_t {
    // SAFETY: NEON is part of the target.
    unsafe { veorq_s32(v, vshrq_n_s32::<31>(v)) }
}

impl Group for Neon {
    type V = V;
    const WIDTH: usize = 16;

    #[inline(always)]
    fn load(self, rows: [&[i32]; 4], x: usize, bound: u32) -> Option<([V; 16], bool)> {
        let load = |row: &[i32; 16]| {
            // SAFETY: `row` has 16 values, which the 4-way deinterleaving load reads.
            let v = unsafe { vld4q_s32(row.as_ptr()) };
            [v.0, v.1, v.2, v.3]
        };
        let [a, b, c, d] = [
            load(row16(rows[0], x)?),
            load(row16(rows[1], x)?),
            load(row16(rows[2], x)?),
            load(row16(rows[3], x)?),
        ];
        let all = [
            a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], c[0], c[1], c[2], c[3], d[0], d[1],
            d[2], d[3],
        ];
        // SAFETY: NEON is part of the target.
        let bits = all.iter().fold(magnitude(all[0]), |bits, &v| unsafe {
            vorrq_s32(bits, magnitude(v))
        });
        // SAFETY: NEON is part of the target.
        let high = unsafe {
            vmaxvq_u32(vreinterpretq_u32_s32(vandq_s32(
                bits,
                vdupq_n_s32(above(bound)),
            )))
        };
        Some((all.map(V), high == 0))
    }

    #[inline(always)]
    fn store(self, rows: &mut [&mut [i32]; 4], x: usize, v: &[V; 16]) -> Option<()> {
        let [r0, r1, r2, r3] = rows;
        let store = |row: &mut [i32; 16], c: [V; 4]| {
            // SAFETY: `row` has 16 values, which the 4-way interleaving store writes.
            unsafe {
                vst4q_s32(
                    row.as_mut_ptr(),
                    int32x4x4_t(c[0].0, c[1].0, c[2].0, c[3].0),
                )
            };
        };
        store(row16_mut(r0, x)?, [v[0], v[1], v[2], v[3]]);
        store(row16_mut(r1, x)?, [v[4], v[5], v[6], v[7]]);
        store(row16_mut(r2, x)?, [v[8], v[9], v[10], v[11]]);
        store(row16_mut(r3, x)?, [v[12], v[13], v[14], v[15]]);
        Some(())
    }
}
