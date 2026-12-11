//! The 4 × 4 block operators (core transform, overlap filter) on groups of horizontally adjacent
//! blocks: vector `c` of a group holds column `c` of a row of every block, so one lifting step of
//! the scalar kernel runs on four (SSE2, NEON, `simd128`) or eight (AVX2) blocks at once.
//!
//! A group runs on vectors only when every input magnitude is within the kernel's bound
//! ([`BlockKernel::BOUND`]), where wrapping lane arithmetic gives the checked values; any other
//! group runs the checked scalar operator, so every value and error is the scalar code's.

use crate::native::reconstruct::ReconstructionError;
use crate::native::reconstruct::lanes::{
    BlockKernel, Lane, apply_block, band_rows, checked_window,
};

use super::isa::Isa;

/// A vector instruction set for the block operators.
pub(super) trait Group: Copy {
    /// One vector of 32-bit lanes.
    type V: Lane;
    /// Samples of a row of a group: 4 × the blocks of a group.
    const WIDTH: usize;

    /// Loads the group whose first column is `x` (`x + WIDTH` within every row), as 16 vectors
    /// (row-major 4 × 4 of columns), and whether every magnitude is within `bound`, a power of
    /// two: the OR of each value with its sign bits inverted stays below it.
    fn load(self, rows: [&[i32]; 4], x: usize, bound: u32) -> Option<([Self::V; 16], bool)>;

    /// Stores a group that [`Group::load`] loaded.
    fn store(self, rows: &mut [&mut [i32]; 4], x: usize, values: &[Self::V; 16]) -> Option<()>;
}

/// The bits at or above `bound` (a power of two at most 2³⁰).
#[inline(always)]
pub(super) fn above(bound: u32) -> i32 {
    // `bound - 1` has the bits below; a bound of 0 leaves no value within.
    !(i32::try_from(bound.wrapping_sub(1)).unwrap_or(-1))
}

/// Applies `K` to the windows `left, left + 4, ...` below `right` of a band of four rows `stride`
/// apart, on the vectors of the current instruction set: `None` when there are none.
pub(crate) fn filter_band<K: BlockKernel>(
    band: &mut [i32],
    stride: usize,
    left: usize,
    right: usize,
) -> Option<Result<(), ReconstructionError>> {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[target_feature(enable = "avx2")]
    fn avx2<K: BlockKernel>(
        token: super::vector::Avx2,
        band: &mut [i32],
        stride: usize,
        left: usize,
        right: usize,
    ) -> Result<(), ReconstructionError> {
        let mut rows = band_rows(band, stride);
        let x = run::<_, K>(token, &mut rows, left, right)?;
        // SSE2 is a type only where the target has it (not i586, nor i686 without it).
        #[cfg(target_feature = "sse2")]
        let x = run::<_, K>(super::vector::Sse2, &mut rows, x, right)?;
        rest::<K>(&mut rows, x, right)
    }
    match Isa::current() {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        Isa::Avx2 => {
            let token = super::vector::Avx2::detect()?;
            // SAFETY: the processor has AVX2 (`Avx2::detect`).
            Some(unsafe { avx2::<K>(token, band, stride, left, right) })
        }
        #[cfg(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ))]
        Isa::Sse2 => Some(with::<_, K>(super::vector::Sse2, band, stride, left, right)),
        #[cfg(target_arch = "aarch64")]
        Isa::Neon => Some(with::<_, K>(super::vector::Neon, band, stride, left, right)),
        #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
        Isa::Simd128 => Some(with::<_, K>(super::vector::Wasm, band, stride, left, right)),
        _ => None,
    }
}

#[inline(always)]
fn with<G: Group, K: BlockKernel>(
    group: G,
    band: &mut [i32],
    stride: usize,
    left: usize,
    right: usize,
) -> Result<(), ReconstructionError> {
    let mut rows = band_rows(band, stride);
    let x = run::<G, K>(group, &mut rows, left, right)?;
    rest::<K>(&mut rows, x, right)
}

/// The groups from `left` while one fits below `right`; returns where they stop.
#[inline(always)]
fn run<G: Group, K: BlockKernel>(
    group: G,
    rows: &mut [&mut [i32]; 4],
    left: usize,
    right: usize,
) -> Result<usize, ReconstructionError> {
    let geometry = ReconstructionError::InvalidPlaneGeometry("block group outside its rows");
    let mut x = left;
    while x + G::WIDTH <= right {
        let (mut values, within) = group
            .load([&*rows[0], &*rows[1], &*rows[2], &*rows[3]], x, K::BOUND)
            .ok_or(geometry.clone())?;
        if within {
            K::lanes(&mut values);
            group.store(rows, x, &values).ok_or(geometry.clone())?;
        } else {
            let mut window = x;
            while window < x + G::WIDTH {
                checked_window(rows, window, K::checked)?;
                window += 4;
            }
        }
        x += G::WIDTH;
    }
    Ok(x)
}

/// The windows from `x` below `right` one at a time.
#[inline(always)]
fn rest<K: BlockKernel>(
    rows: &mut [&mut [i32]; 4],
    mut x: usize,
    right: usize,
) -> Result<(), ReconstructionError> {
    while x + 4 <= right {
        checked_window(rows, x, apply_block::<K>)?;
        x += 4;
    }
    Ok(())
}
