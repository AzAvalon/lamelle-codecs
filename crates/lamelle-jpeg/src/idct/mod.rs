//! The inverse DCT: from dequantized coefficients to samples (jidctint.c, jidctred.c).

mod islow;
mod lanes;
mod scaled;
mod transform;
mod weights;

pub(crate) use transform::inverse_transform;
#[cfg(all(test, feature = "simd"))]
pub(crate) use transform::inverse_transform_scalar;

#[cfg(test)]
pub(crate) mod tests;
