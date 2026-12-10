//! Observable routing decisions for hybrid decode.

use alloc::vec::Vec;

use crate::types::{BackendKind, BackendRequest};

/// Ordered decode and reconstruction phases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecodeStage {
    Parse,
    EntropyDecode,
    InverseScan,
    CoefficientRemap,
    DcLowPassPrediction,
    DequantizeAndFirstInverseTransform,
    FirstOverlap,
    HighPassPrediction,
    SecondInverseTransform,
    SecondOverlap,
    ChromaReconstruction,
    ColorAndAlphaConversion,
    CropClipAndPack,
    HostReadback,
}

/// Concrete implementation which owned a stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StageExecutor {
    CpuScalar,
    CpuSimd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StageReport {
    pub stage: DecodeStage,
    pub executor: StageExecutor,
}

/// Why an automatic request selected CPU before device submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FallbackReason {
    PipelineIncomplete,
}

/// Requested route, selected route, and per-stage ownership.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeReport {
    pub requested: BackendRequest,
    pub selected: BackendKind,
    pub fallback: Option<FallbackReason>,
    pub stages: Vec<StageReport>,
}
