//! Device-neutral value types and contracts for JPEG XR decoders.

mod backend;
mod container;
mod error;
mod format;
mod image;
mod output;
mod output_policy;
mod plan;
mod rect;
mod report;
mod request;

pub use backend::{BackendKind, BackendRequest};
pub use container::{
    AnnexABitDepth, AnnexAChannelOrder, AnnexANumericKind, AnnexAPixelFamily, AnnexAPixelFormat,
    AnnexAPixelFormatDescriptor,
};
pub use error::{JxrError, JxrErrorKind, LimitKind};
pub use format::{
    AlphaMode, BandPresence, BitstreamMode, ChannelLayout, ChromaSampling, ColorFormat, Level,
    Orientation, OverlapMode, PixelFormat, Profile, SampleFormat, StorageKind,
};
pub use image::{
    ByteRange, ImageInfo, ImageMetadata, PlaneInfo, TileGrid, scaled_after_first_transform,
};
pub use output::{DecodedSamplesMut, PlaneDescriptor};
pub use output_policy::{AlphaFormatRequest, CropWindow, OutputBitDepth, OutputFormatRequest};
pub use plan::{
    CoefficientArena, CoefficientPlane, MacroblockMetadata, PlanePlan, PredictionMode,
    PreparedPlan, QuantizerSet, TileEdgeFlags, TilePlan,
};
pub use rect::Rect;
pub use report::{DecodeReport, DecodeStage, FallbackReason, StageExecutor, StageReport};
pub use request::{AlphaHandling, DecodeLimits, DecodeRequest, DecodeScale};
