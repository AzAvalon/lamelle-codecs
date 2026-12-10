//! The vectors of each instruction set: the lanes of the block operators ([`super::lanes`]) and
//! the 8-bit output stores ([`super::pack`]).

// In the backends, one `unsafe` block is one vector operation: the precondition of every call in
// it is the same, that the processor has the instruction set, which the module's `cfg` (or the
// `Avx2` value) guarantees. Loads and stores, which also need their bounds, are blocks of their own.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod avx2;
#[cfg(target_arch = "aarch64")]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod neon;
#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse2"
))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod sse2;
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod wasm;

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub(crate) use avx2::Avx2;
#[cfg(target_arch = "aarch64")]
pub(crate) use neon::Neon;
#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse2"
))]
pub(crate) use sse2::Sse2;
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
pub(crate) use wasm::Wasm;

/// The sixteen samples of a row of a group of four blocks, from column `x`.
#[inline(always)]
pub(super) fn row16(row: &[i32], x: usize) -> Option<&[i32; 16]> {
    row.get(x..x.checked_add(16)?)?.try_into().ok()
}

/// [`row16`], to write.
#[inline(always)]
pub(super) fn row16_mut(row: &mut [i32], x: usize) -> Option<&mut [i32; 16]> {
    row.get_mut(x..x.checked_add(16)?)?.try_into().ok()
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
/// The thirty-two samples of a row of a group of eight blocks, from column `x`.
#[inline(always)]
pub(super) fn row32(row: &[i32], x: usize) -> Option<&[i32; 32]> {
    row.get(x..x.checked_add(32)?)?.try_into().ok()
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
/// [`row32`], to write.
#[inline(always)]
pub(super) fn row32_mut(row: &mut [i32], x: usize) -> Option<&mut [i32; 32]> {
    row.get_mut(x..x.checked_add(32)?)?.try_into().ok()
}
