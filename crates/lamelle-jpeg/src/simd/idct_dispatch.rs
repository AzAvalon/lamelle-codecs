//! Picks the inverse DCT kernel of the instruction set at hand.

use super::idct::{WEIGHTS_2, WEIGHTS_4, WEIGHTS_8, transform};
use super::isa::Isa;
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
use super::vector::Avx2;
#[cfg(target_arch = "aarch64")]
use super::vector::Neon;
use super::vector::Simd;
#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse2"
))]
use super::vector::Sse2;
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
use super::vector::Wasm;
use crate::coefficients::block::Block;

/// The samples of `L` blocks, `size` a side (8, 4 or 2), in the first bytes of each row.
type Samples<const L: usize> = [[[u8; 8]; 8]; L];

#[inline(always)]
fn by_size<S: Simd<L>, const L: usize>(
    s: S,
    size: usize,
    blocks: [&Block; L],
    quant: &Block,
) -> Option<Samples<L>> {
    Some(match size {
        8 => transform::<S, L, 4, 11, 18>(s, &WEIGHTS_8, blocks, quant),
        4 => transform::<S, L, 2, 12, 19>(s, &WEIGHTS_4, blocks, quant),
        2 => transform::<S, L, 1, 13, 20>(s, &WEIGHTS_2, blocks, quant),
        _ => return None,
    })
}

/// Where the samples go: blocks side by side, `size` samples a side, rows `stride` apart.
pub(crate) struct Out<'a> {
    pub(crate) samples: &'a mut [u8],
    pub(crate) stride: usize,
    pub(crate) size: usize,
    /// Set when a block does not fit, which the code rules out.
    pub(crate) misfit: bool,
}

impl Out<'_> {
    #[inline(always)]
    fn put(&mut self, nth: usize, rows: &[[u8; 8]; 8]) {
        match self.size {
            8 => self.put_square::<8>(nth, rows),
            4 => self.put_square::<4>(nth, rows),
            _ => self.put_square::<2>(nth, rows),
        }
    }

    #[inline(always)]
    fn put_square<const N: usize>(&mut self, nth: usize, rows: &[[u8; 8]; 8]) {
        for (y, row) in rows.iter().take(N).enumerate() {
            let start = y * self.stride + nth * N;
            let to = self
                .samples
                .get_mut(start..)
                .and_then(<[u8]>::first_chunk_mut::<N>);
            match (to, row.first_chunk::<N>()) {
                (Some(to), Some(row)) => *to = *row,
                _ => self.misfit = true,
            }
        }
    }
}

/// The samples of a block with only a DC coefficient: flat, at its rounded mean (as the scalar code).
#[inline(always)]
fn flat(block: &Block, quant: &Block) -> Option<[[u8; 8]; 8]> {
    let (dc, ac) = block.0.split_first()?;
    if ac.iter().fold(0, |others, &it| others | it) != 0 {
        return None;
    }
    let dc = dc.wrapping_mul(*quant.0.first()?);
    let mean = ((i32::from(dc) + 4) >> 3) + 128;
    Some([[mean.clamp(0, 255) as u8; 8]; 8])
}

/// Transforms `L` blocks at a time; flat blocks of 8 by 8 are written directly.
#[inline(always)]
fn transform_all<S: Simd<L>, const L: usize>(
    s: S,
    size: usize,
    blocks: &[Block],
    quant: &Block,
    out: &mut Out<'_>,
) -> bool {
    let mut pending = [0; L];
    let mut count = 0;
    for (nth, block) in blocks.iter().enumerate() {
        if size == 8
            && let Some(samples) = flat(block, quant)
        {
            out.put(nth, &samples);
            continue;
        }
        let Some(slot) = pending.get_mut(count) else {
            return false;
        };
        *slot = nth;
        count += 1;
        if count == L {
            let refs = pending.map(|nth| blocks.get(nth).unwrap_or(block));
            let Some(samples) = by_size(s, size, refs, quant) else {
                return false;
            };
            for (&nth, samples) in pending.iter().zip(&samples) {
                out.put(nth, samples);
            }
            count = 0;
        }
    }
    if count != 0 {
        let first = pending.first().and_then(|&nth| blocks.get(nth));
        let Some(first) = first else { return false };
        let refs = core::array::from_fn(|i| {
            pending
                .get(i)
                .filter(|_| i < count)
                .and_then(|&nth| blocks.get(nth))
                .unwrap_or(first)
        });
        let Some(samples) = by_size(s, size, refs, quant) else {
            return false;
        };
        for (&nth, samples) in pending.iter().zip(&samples).take(count) {
            out.put(nth, samples);
        }
    }
    true
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
fn avx2(s: Avx2, size: usize, blocks: &[Block], quant: &Block, out: &mut Out<'_>) -> bool {
    transform_all(s, size, blocks, quant, out)
}

/// Transforms `blocks` into `out`. False if there is no kernel for `size` or for the processor:
/// the caller then uses the scalar code.
pub(crate) fn inverse_transform(
    size: usize,
    blocks: &[Block],
    quant: &Block,
    out: &mut Out<'_>,
) -> bool {
    if !matches!(size, 2 | 4 | 8) {
        return false;
    }
    match Isa::current() {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        Isa::Avx2 => match Avx2::detect() {
            // SAFETY: the processor has AVX2 (`Avx2::detect`).
            Some(s) => unsafe { avx2(s, size, blocks, quant, out) },
            None => false,
        },
        #[cfg(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ))]
        Isa::Sse2 => transform_all(Sse2, size, blocks, quant, out),
        #[cfg(target_arch = "aarch64")]
        Isa::Neon => transform_all(Neon, size, blocks, quant, out),
        #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
        Isa::Simd128 => transform_all(Wasm, size, blocks, quant, out),
        _ => false,
    }
}
