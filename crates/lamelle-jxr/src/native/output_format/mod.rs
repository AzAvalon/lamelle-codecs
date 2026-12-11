//! Normative CPU output formatting from reconstructed signed component planes.
//!
//! The implementation follows T.832 clauses 9.10.4 through 9.10.8. Chroma
//! upsampling is intentionally outside this module: callers must supply full-
//! resolution YUV444 planes when requesting RGB output.

pub(crate) mod color;
mod error;
mod interleave;
mod packing;
mod planar;
mod premultiply;
mod request;
pub(crate) mod scaling;
mod simd_pack;
mod validate;

#[cfg(test)]
mod tests;

pub use error::OutputFormatError;
pub(crate) use packing::{
    format_components_into_with_cpu, split_samples, stores_with_vectors, strided_length,
};
pub(crate) use planar::{
    PlanarPlane, format_planar_plane_into, format_planar_yuv_into, planar_planes,
};
pub use request::{AlphaFormatRequest, ComponentPlane, OutputBitDepth, OutputFormatRequest};
pub use validate::validate_output_policy;
