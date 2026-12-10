#![doc = include_str!("../README.md")]
// All `unsafe` is in the `simd` module; without the feature, there is none.
#![cfg_attr(not(feature = "simd"), forbid(unsafe_code))]
#![cfg_attr(feature = "simd", deny(unsafe_code))]
// Frames come from anywhere: a panic must not be reachable from the input.
#![deny(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable
)]
#![warn(unused_must_use)]

// The format is RFC 8878. The decoder derives from Bun's (src/zstd/decoder and
// src/highway/unzstd of https://github.com/oven-sh/bun/tree/fdefac45), which derives from zstd
// 1.5.7.
mod array;
mod bits;
mod block;
mod bounded;
mod decoder;
mod destination;
mod error;
mod format;
mod frame;
mod fse;
#[cfg(feature = "fuzzing")]
pub mod fuzzing;
mod huffman;
mod huffman_table;
mod literals;
mod options;
mod output;
mod reader;
mod sequences;
#[cfg(feature = "simd")]
#[allow(unsafe_code)]
mod simd;
mod tables;
#[cfg(test)]
mod tests;
mod xxhash;

pub use decoder::Decoder;
pub use error::{Error, Result};
pub use frame::frame_content_size;
pub use options::{DecodeOptions, Limits};
