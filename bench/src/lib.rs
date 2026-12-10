//! The decoders compared, and the tiles and frames they decode: shared by the benchmark (`main.rs`) and the
//! parity tests (`tests/`).

pub mod corpus;
pub mod decoders;
#[cfg(not(target_family = "wasm"))]
pub mod jxr;
#[cfg(not(target_family = "wasm"))]
pub mod reference;
#[cfg(not(target_family = "wasm"))]
pub mod wide;
pub mod zstd;
