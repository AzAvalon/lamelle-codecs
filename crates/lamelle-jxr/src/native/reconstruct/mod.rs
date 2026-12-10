//! Scalar JPEG XR component reconstruction.
//!
//! This module owns the normative transform pipeline after entropy decoding and
//! DC/LP prediction. Each full-resolution component uses the same exact scalar
//! operators; chroma interpolation and output colour conversion remain focused
//! stages at the edge of the pipeline.

mod chroma;
mod contract;
pub(crate) mod lanes;
mod overlap;
pub(crate) mod pipeline;
mod sample_scale;
mod simd_dequant;
mod strip;
mod subsampled_overlap;
mod transform;

pub(crate) use chroma::ChromaStrip;
pub use chroma::{ChromaReconstructionConfig, reconstruct_chroma_444};
pub(crate) use contract::LowMacroblock;
pub use contract::{
    CropWindow, PlanarSamples, QuantizedMacroblock, ReconstructionConfig, ReconstructionError,
    TilePartition,
};
pub(crate) use lanes::{
    ForwardTransform, Lane, PARALLEL_MACROBLOCKS, PARALLEL_SAMPLES, Prefilter, transform_rows,
};
pub(crate) use pipeline::ReconstructionPipelineWorkspace;
pub(crate) use simd_dequant::quantize_coefficients;
pub(crate) use strip::MacroblockView;
pub(crate) use strip::{
    ComponentStrip, MacroblockSource, NOT_BEGUN, ReconstructionSimd, RowWindow, StripPlan,
};
