//! CPU entropy handoff for scalar and accelerator reconstruction routes.

use crate::types::{CoefficientArena, JxrError, JxrErrorKind, PreparedPlan};

use crate::native::{ParsedCodestream, executor::Executor};

pub(crate) fn decode_coefficients_reusing(
    source: &[u8],
    parsed: &ParsedCodestream,
    plan: &PreparedPlan,
    arena: &mut CoefficientArena,
    readers: &mut crate::native::tile_decode::ReaderPool,
    executor: Executor,
) -> Result<bool, JxrError> {
    crate::native::tile_decode::decode_tiles_reusing_on(
        source, parsed, plan, arena, readers, executor,
    )
    .map_err(|error| map_tile_error(&error))
}

pub(crate) fn map_tile_error(error: &crate::native::tile_decode::TileDecodeError) -> JxrError {
    use crate::native::tile_decode::TileDecodeError;

    let operation = error.operation();
    let kind = match error {
        TileDecodeError::PacketRangeOutsideInput { .. } => JxrErrorKind::Truncated,
        TileDecodeError::ArithmeticOverflow(_) => JxrErrorKind::ArithmeticOverflow,
        TileDecodeError::Unsupported(_) => JxrErrorKind::Unsupported,
        TileDecodeError::InvalidPlan(_) => JxrErrorKind::InternalInvariant,
        TileDecodeError::InvalidStartCode { .. }
        | TileDecodeError::Corrupt(_)
        | TileDecodeError::InvalidQuantizerIndex { .. }
        | TileDecodeError::Entropy(_) => JxrErrorKind::InvalidSyntax,
    };
    JxrError::new(kind, operation)
}
