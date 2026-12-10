//! Bounds-checked JPEG XR entropy decoding primitives.

mod adaptive;
mod bit_reader;
mod coefficients;
mod error;
mod model;
mod refinement;
mod scan;
mod vlc;

pub(crate) use adaptive::AdaptiveVlc;
pub use adaptive::TileEntropyState;
pub use bit_reader::PacketBitReader;
pub use coefficients::{
    ComponentClass, DecodedBlock, FrequencyBand, decode_ac_block, decode_dc_coefficient,
};
pub(crate) use coefficients::{decode_hp_block, decode_lp_block};
pub use error::EntropyError;
pub use model::{CoefficientModel, ColourModel};
pub(crate) use refinement::refine_flex_block;
pub use refinement::{decode_lp_refinement, decode_lp_refinement_at};
pub use scan::{AdaptiveHpScan, AdaptiveLpScan, HpScanDirection};
pub(crate) use vlc::{PrefixTable, decode as decode_prefix};
