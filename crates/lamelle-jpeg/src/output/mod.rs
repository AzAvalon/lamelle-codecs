//! From the samples of each component to pixels (jdsample.c, jdcolor.c).

mod converter;
mod plane;

pub(crate) use converter::{Output, Target};
pub(crate) use plane::Plane;
