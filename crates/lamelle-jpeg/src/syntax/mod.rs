//! Markers and segments: everything outside the entropy-coded data (jdmarker.c).

pub(crate) mod header;
pub(crate) mod input;
pub(crate) mod marker;

pub use header::Header;
