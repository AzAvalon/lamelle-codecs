#![doc = include_str!("../README.md")]
// All `unsafe` is in the `simd` module; without the feature, there is none.
#![cfg_attr(not(feature = "simd"), forbid(unsafe_code))]
#![cfg_attr(feature = "simd", deny(unsafe_code))]
// Images come from anywhere: a panic must not be reachable from the input. The modules forked
// from jxr (`native`, `math`, `types`) index slices with bounds checked by their own validation:
// a failed check there is a bug, which the fuzz targets and the corruption sweeps look for.
#![deny(clippy::unwrap_used, clippy::panic, clippy::unreachable)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::panic))]
#![warn(unused_must_use)]

extern crate alloc;

mod decoder;
mod error;
#[cfg(feature = "fuzzing")]
pub mod fuzzing;
mod header;
mod math;
mod native;
mod options;
mod types;

pub use decoder::{Decoded, Decoder};
pub use error::{Error, Result};
pub use header::{Chroma, ColorSpace, Header, SampleType, read_header};
pub use options::{DecodeOptions, Limits, PixelFormat, Region, Scale};
#[cfg(feature = "simd")]
#[allow(unsafe_code)]
mod simd;
