//! From the samples of the components to red, green and blue (jdcolor.c).

mod cmyk;
mod ycc;

pub(crate) use cmyk::mul_div_255;
pub(crate) use ycc::ycc_to_rgb;
