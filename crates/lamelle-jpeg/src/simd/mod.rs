//! Vector kernels: the only code of the crate with `unsafe` (feature `simd`). They give the bytes
//! of the scalar code, which stays the reference and the fallback.
// On a target without vector kernels (32-bit x86 without SSE2, WebAssembly without `simd128`,
// others) the dispatch always picks the scalar code, and the kernels go unused.
#![cfg_attr(
    not(any(
        all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ),
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128"),
    )),
    allow(dead_code, unused_variables, unused_imports)
)]

mod idct;
mod idct_dispatch;
mod isa;
mod vector;

pub(crate) use idct_dispatch::{Out, inverse_transform};

#[cfg(test)]
mod tests;
