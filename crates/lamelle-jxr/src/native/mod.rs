//! The decode path of jxr-native 0.5.3: parsing, entropy decoding, reconstruction and output.

mod analyze;
mod annex_a;
mod bit_reader;
mod codestream;
mod coefficient;
mod cpu;
mod decode;
pub(crate) mod entropy;
mod error;
mod executor;
mod header;
mod metadata;
pub(crate) mod output_format;
mod pixel_format;
mod prepare;
pub(crate) mod reconstruct;
mod tail;
pub(crate) mod tile_decode;

pub(crate) use annex_a::{AnnexAImage, parse_annex_a};
pub(crate) use codestream::{ParsedCodestream, parse_codestream};
pub(crate) use cpu::CpuCapabilities;
pub(crate) use decode::{
    CpuDecodeWorkspace, decode_cpu_into_with_workspace, prepare_output_format,
};
pub(crate) use error::NativeError;
pub(crate) use header::{
    CodestreamHeader, ImagePlaneHeader, ParsedHeaders, parse_codestream_headers,
};
pub(crate) use metadata::{image_info, output_color};
pub(crate) use pixel_format::{classify_annex_a_pixel_format, native_pixel_format};
pub(crate) use prepare::prepare_plan;
pub(crate) use tail::CodestreamDirectory;
