//! Typed output-storage alpha premultiplication.

use crate::math::alpha::premultiply_unsigned;
use crate::types::{DecodedSamplesMut, PixelFormat};

use super::OutputFormatError;

pub(super) fn premultiply_output_mut(
    samples: DecodedSamplesMut<'_>,
    format: PixelFormat,
) -> Result<(), OutputFormatError> {
    let channels = usize::from(format.channel_count());
    match samples {
        DecodedSamplesMut::U8(values) => premultiply_u8(values, channels)?,
        DecodedSamplesMut::U16(values) => premultiply_u16(values, channels)?,
    }
    Ok(())
}

pub(super) fn premultiply_u8(values: &mut [u8], channels: usize) -> Result<(), OutputFormatError> {
    for pixel in values.chunks_exact_mut(channels) {
        let alpha = u32::from(pixel[channels - 1]);
        for value in &mut pixel[..channels - 1] {
            *value = u8::try_from(
                premultiply_unsigned(u32::from(*value), alpha, 255).map_err(math_error)?,
            )
            .expect("premultiplied u8 remains in range");
        }
    }
    Ok(())
}

fn premultiply_u16(values: &mut [u16], channels: usize) -> Result<(), OutputFormatError> {
    for pixel in values.chunks_exact_mut(channels) {
        let alpha = u32::from(pixel[channels - 1]);
        for value in &mut pixel[..channels - 1] {
            *value = u16::try_from(
                premultiply_unsigned(u32::from(*value), alpha, 65_535).map_err(math_error)?,
            )
            .expect("premultiplied u16 remains in range");
        }
    }
    Ok(())
}

fn math_error(_: crate::math::MathError) -> OutputFormatError {
    OutputFormatError::arithmetic("premultiplying output alpha")
}
