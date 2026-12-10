//! A JPEG decoder in safe Rust, byte-exact with libjpeg-turbo.
//!
//! It derives from Bun's JPEG codec, which derives from libjpeg-turbo 3.2.0, so it is based in
//! part on the work of the Independent JPEG Group (NOTICE.md).
// All `unsafe` is in the `simd` module; without the feature, there is none.
#![cfg_attr(not(feature = "simd"), forbid(unsafe_code))]
#![cfg_attr(feature = "simd", deny(unsafe_code))]
// Images come from anywhere: a panic must not be reachable from the input.
#![deny(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable
)]
#![warn(unused_must_use)]

// The C files and functions that comments name are in
// https://github.com/libjpeg-turbo/libjpeg-turbo/tree/c85e6b905bf237038faa936dab160ebfc5da0344/src
mod coefficients;
mod color;
mod decoder;
mod entropy;
mod error;
mod idct;
mod output;
#[cfg(feature = "simd")]
#[allow(unsafe_code)]
mod simd;
mod slices;
mod syntax;

pub use decoder::{Decoder, Image};
pub use error::{Error, Result};
pub use syntax::Header;

/// In a frame, and in a scan.
const MAX_COMPONENTS: usize = 4;
