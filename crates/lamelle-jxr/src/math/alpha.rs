//! Exact alpha-premultiplication arithmetic for decoded output samples.

use crate::math::arithmetic::MathError;

/// Premultiply an unsigned channel with nearest rounding.
pub fn premultiply_unsigned(value: u32, alpha: u32, maximum: u32) -> Result<u32, MathError> {
    if maximum == 0 {
        return Err(crate::math::arithmetic::overflow(
            "zero alpha normalization range",
        ));
    }
    let value = value.min(maximum);
    let alpha = alpha.min(maximum);
    let product = u64::from(value) * u64::from(alpha);
    u32::try_from((product + u64::from(maximum / 2)) / u64::from(maximum))
        .map_err(|_| crate::math::arithmetic::overflow("unsigned alpha premultiplication"))
}

#[cfg(test)]
mod tests {
    use super::premultiply_unsigned;

    #[test]
    fn unsigned_uses_nearest_normalized_rounding() {
        assert_eq!(premultiply_unsigned(255, 128, 255).unwrap(), 128);
        assert_eq!(premultiply_unsigned(7, 0, 255).unwrap(), 0);
    }
}
