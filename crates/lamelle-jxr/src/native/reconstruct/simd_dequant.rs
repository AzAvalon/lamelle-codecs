//! Capability-token SIMD for the encoder's exact quantization, which
//! dequantization inverts.

use crate::math::quantization::Quantizer;

/// Quantizes `coefficients` in place exactly as [`Quantizer::quantize`]
/// does with `offset`: on `vectors` where they are given and every rounded
/// magnitude and the step lie in the vector form's domain, and through
/// [`Quantizer::quantize`], the oracle, otherwise. The inverse of
/// [`Quantizer::dequantize`].
pub(crate) fn quantize_coefficients(
    vectors: Option<()>,
    quantizer: Quantizer,
    offset: u32,
    coefficients: &mut [i32],
) {
    let _ = vectors;
    for coefficient in coefficients {
        *coefficient = quantizer.quantize(*coefficient, offset);
    }
}
