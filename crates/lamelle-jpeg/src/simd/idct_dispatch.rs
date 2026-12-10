//! Picks the inverse DCT kernel of the instruction set at hand.

use super::idct::{islow, reduced4};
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
use crate::idct::islow::{flat_sample, rows_after_first_are_zero};

/// The samples of `L` blocks, `size` a side (8 or 4), in the first bytes of each row.
type Samples<const L: usize> = [[[u8; 8]; 8]; L];

#[inline(always)]
fn by_size<S: Simd<L>, const L: usize, const SIZE: usize, const SHORTCUT: bool>(
    s: S,
    blocks: [&Block; L],
    quant: &Block,
) -> Option<Samples<L>> {
    Some(match SIZE {
        8 => islow::<S, L, SHORTCUT>(s, blocks, quant),
        4 => reduced4::<S, L, SHORTCUT>(s, blocks, quant),
        _ => return None,
    })
}

/// Where the samples go: blocks side by side, rows `stride` apart.
pub(crate) struct Out<'a> {
    pub(crate) samples: &'a mut [u8],
    pub(crate) stride: usize,
    /// Set when a block does not fit, which the code rules out.
    pub(crate) misfit: bool,
}

impl Out<'_> {
    /// The samples of block `nth`, `N` a side, from the first of `rows`.
    #[inline(always)]
    fn put<const N: usize>(&mut self, nth: usize, rows: &[[u8; 8]; 8]) {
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

    /// Block `nth` of 8 by 8, every sample `value`.
    #[inline(always)]
    fn fill(&mut self, nth: usize, value: u8) {
        for y in 0..8 {
            let start = y * self.stride + nth * 8;
            match self
                .samples
                .get_mut(start..)
                .and_then(<[u8]>::first_chunk_mut::<8>)
            {
                Some(to) => *to = [value; 8],
                None => self.misfit = true,
            }
        }
    }
}

/// The kind of a block, for libjpeg-turbo's shortcuts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Only the DC coefficient (8 by 8): one sample value.
    Flat,
    /// The rows libjpeg-turbo's vector code tests are zero: pass 1 is row 0 shifted.
    ZeroRows,
    Full,
}

#[inline(always)]
fn kind<const SIZE: usize>(block: &Block) -> Kind {
    let zero = |rows: core::ops::Range<usize>| {
        block
            .0
            .get(8 * rows.start..8 * rows.end)
            .is_some_and(|it| it.iter().fold(0, |all, &c| all | c) == 0)
    };
    match SIZE {
        8 if rows_after_first_are_zero(block) => match block.0.get(1..8) {
            Some(first) if first.iter().all(|&it| it == 0) => Kind::Flat,
            _ => Kind::ZeroRows,
        },
        // 4: rows 1, 2, 3, 5, 6 and 7 (row 4 has no weight)
        4 if zero(1..4) && zero(5..8) => Kind::ZeroRows,
        _ => Kind::Full,
    }
}

/// Up to `L` blocks waiting for a transform of their kind.
struct Pending<const L: usize> {
    blocks: [usize; L],
    count: usize,
}

impl<const L: usize> Pending<L> {
    const EMPTY: Self = Self {
        blocks: [0; L],
        count: 0,
    };

    /// Transforms the waiting blocks (the last one again, in the parts left over).
    #[inline(always)]
    fn flush<S: Simd<L>, const SIZE: usize, const SHORTCUT: bool>(
        &mut self,
        s: S,
        blocks: &[Block],
        quant: &Block,
        out: &mut Out<'_>,
    ) -> bool {
        let count = core::mem::replace(&mut self.count, 0);
        let Some(&last) = self.blocks.get(count.wrapping_sub(1)) else {
            return true;
        };
        let Some(last_block) = blocks.get(last) else {
            return false;
        };
        let refs = core::array::from_fn(|i| {
            let nth = self.blocks.get(i).filter(|_| i < count).copied();
            nth.and_then(|nth| blocks.get(nth)).unwrap_or(last_block)
        });
        let Some(samples) = by_size::<S, L, SIZE, SHORTCUT>(s, refs, quant) else {
            return false;
        };
        for (&nth, samples) in self.blocks.iter().zip(&samples).take(count) {
            out.put::<SIZE>(nth, samples);
        }
        true
    }

    /// Adds block `nth`; returns whether `L` are waiting.
    #[inline(always)]
    fn push(&mut self, nth: usize) -> bool {
        if let Some(slot) = self.blocks.get_mut(self.count) {
            *slot = nth;
            self.count += 1;
        }
        self.count == L
    }
}

/// Transforms `L` blocks of a kind at a time; flat blocks are written directly.
#[inline(always)]
fn transform_all<S: Simd<L>, const L: usize, const SIZE: usize>(
    s: S,
    blocks: &[Block],
    quant: &Block,
    out: &mut Out<'_>,
) -> bool {
    let (mut shortcut, mut full) = (Pending::<L>::EMPTY, Pending::<L>::EMPTY);
    for (nth, block) in blocks.iter().enumerate() {
        let done = match kind::<SIZE>(block) {
            Kind::Flat => {
                out.fill(nth, flat_sample(block.0[0], quant.0[0]));
                true
            }
            Kind::ZeroRows => {
                !shortcut.push(nth) || shortcut.flush::<S, SIZE, true>(s, blocks, quant, out)
            }
            Kind::Full => !full.push(nth) || full.flush::<S, SIZE, false>(s, blocks, quant, out),
        };
        if !done {
            return false;
        }
    }
    shortcut.flush::<S, SIZE, true>(s, blocks, quant, out)
        && full.flush::<S, SIZE, false>(s, blocks, quant, out)
}

/// [`transform_all`] for the sizes with a kernel.
#[inline(always)]
fn by_kernel<S: Simd<L>, const L: usize>(
    s: S,
    size: usize,
    blocks: &[Block],
    quant: &Block,
    out: &mut Out<'_>,
) -> bool {
    match size {
        8 => transform_all::<S, L, 8>(s, blocks, quant, out),
        4 => transform_all::<S, L, 4>(s, blocks, quant, out),
        _ => false,
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
fn avx2(s: Avx2, size: usize, blocks: &[Block], quant: &Block, out: &mut Out<'_>) -> bool {
    by_kernel(s, size, blocks, quant, out)
}

/// Transforms `blocks` into `out`. False if there is no kernel for `size` or for the processor:
/// the caller then uses the scalar code.
pub(crate) fn inverse_transform(
    size: usize,
    blocks: &[Block],
    quant: &Block,
    out: &mut Out<'_>,
) -> bool {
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
        Isa::Sse2 => by_kernel(Sse2, size, blocks, quant, out),
        #[cfg(target_arch = "aarch64")]
        Isa::Neon => by_kernel(Neon, size, blocks, quant, out),
        #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
        Isa::Simd128 => by_kernel(Wasm, size, blocks, quant, out),
        _ => false,
    }
}
