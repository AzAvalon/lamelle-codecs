//! Capability-token dispatch for common unsigned planar packing.

use crate::native::cpu::Level;

use super::OutputFormatError;

const MIN_VECTOR_SAMPLES: usize = 64;

pub(super) fn pack_u8_into(
    level: Level,
    input: &[i32],
    stride: usize,
    start: [usize; 2],
    dimensions: [usize; 2],
    scaled: bool,
    output: &mut [u8],
) -> Result<bool, OutputFormatError> {
    let [width, height] = dimensions;
    let count = width
        .checked_mul(height)
        .ok_or_else(|| OutputFormatError::arithmetic("calculating SIMD output length"))?;
    if output.len() != count {
        return Err(OutputFormatError::UnsupportedCombination {
            combination: "SIMD U8 destination length differs from the output contract",
        });
    }
    if height > 0 {
        // Row starts increase with `y`, so bounding the final row bounds every row.
        let last_row_end = start[1]
            .checked_add(height - 1)
            .and_then(|row| row.checked_mul(stride))
            .and_then(|row| row.checked_add(start[0]))
            .and_then(|row| row.checked_add(width))
            .ok_or_else(|| OutputFormatError::arithmetic("calculating SIMD input row"))?;
        if last_row_end > input.len() {
            return Err(OutputFormatError::InvalidPlane {
                component: None,
                reason: "SIMD input row exceeds component plane",
            });
        }
    }
    let bias = PackBias::new(scaled);
    let (used_simd, maximum) =
        match pack_accelerated(level, input, stride, start, dimensions, bias, output) {
            Some(maximum) => (true, maximum),
            None => (
                false,
                pack_scalar(input, stride, start, dimensions, bias, output),
            ),
        };
    // Validation is fused into the packing pass; output written for an
    // overflowing sample is never observed because the call fails.
    if maximum > i32::MAX - bias.addition {
        return Err(OutputFormatError::arithmetic("adding output bias"));
    }
    Ok(used_simd)
}

#[derive(Clone, Copy)]
struct PackBias {
    /// Output bias plus rounding, added before the down-shift.
    addition: i32,
    shift: u32,
}

impl PackBias {
    const fn new(scaled: bool) -> Self {
        if scaled {
            Self {
                addition: 1_024 + 3,
                shift: 3,
            }
        } else {
            Self {
                addition: 128,
                shift: 0,
            }
        }
    }

    /// Packs one sample. Saturation only differs from the checked result for
    /// samples that the caller rejects after the pass.
    #[inline]
    fn pack(self, sample: i32) -> u8 {
        u8::try_from((sample.saturating_add(self.addition) >> self.shift).clamp(0, 255))
            .expect("sample is clipped to u8")
    }
}

/// Whether [`pack_u8_into`] stores an output of `dimensions` with a vector
/// kernel at `level`.
///
/// A caller that stores an output a run of rows at a time reports the
/// executor of the whole output, which is what this gives, rather than
/// that of whichever run happened to be large enough.
pub(super) fn packs_with_vectors(level: Level, [width, height]: [usize; 2]) -> bool {
    let _ = level;
    cfg!(feature = "simd") && width.saturating_mul(height) >= MIN_VECTOR_SAMPLES && width >= 16
}

/// Returns the maximum input sample when a vector implementation packed the output.
fn pack_accelerated(
    level: Level,
    input: &[i32],
    stride: usize,
    start: [usize; 2],
    dimensions: [usize; 2],
    bias: PackBias,
    output: &mut [u8],
) -> Option<i32> {
    let _ = level;
    if output.len() < MIN_VECTOR_SAMPLES {
        return None;
    }
    #[cfg(feature = "simd")]
    {
        let [width, height] = dimensions;
        let mut peak = i32::MIN;
        for y in 0..height {
            let source_start = (start[1] + y) * stride + start[0];
            let source = input.get(source_start..source_start + width)?;
            let destination = output.get_mut(y * width..(y + 1) * width)?;
            let (done, vector_peak) =
                crate::simd::pack_u8(source, destination, bias.addition, bias.shift)?;
            peak = peak.max(vector_peak).max(pack_row(
                source.get(done..)?,
                destination.get_mut(done..)?,
                bias,
            ));
        }
        Some(peak)
    }
    #[cfg(not(feature = "simd"))]
    {
        let _ = (input, stride, start, dimensions, bias);
        None
    }
}

/// Packs one row and returns its maximum input sample.
#[inline]
fn pack_row(source: &[i32], destination: &mut [u8], bias: PackBias) -> i32 {
    let mut peak = i32::MIN;
    for (destination, &sample) in destination.iter_mut().zip(source) {
        peak = peak.max(sample);
        *destination = bias.pack(sample);
    }
    peak
}

fn pack_scalar(
    input: &[i32],
    stride: usize,
    start: [usize; 2],
    dimensions: [usize; 2],
    bias: PackBias,
    output: &mut [u8],
) -> i32 {
    let [width, height] = dimensions;
    let mut peak = i32::MIN;
    for y in 0..height {
        let source_start = (start[1] + y) * stride + start[0];
        peak = peak.max(pack_row(
            &input[source_start..source_start + width],
            &mut output[y * width..(y + 1) * width],
            bias,
        ));
    }
    peak
}
