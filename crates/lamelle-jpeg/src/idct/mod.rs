//! The inverse DCT: from dequantized coefficients to samples (jidctint.c, jidctred.c).

pub(crate) mod islow;
pub(crate) mod scaled;
mod transform;
mod weights;

pub(crate) use scaled::one as idct_1x1;
pub(crate) use transform::inverse_transform;
#[cfg(all(test, feature = "simd"))]
pub(crate) use transform::inverse_transform_scalar;

#[cfg(test)]
pub(crate) mod tests;
