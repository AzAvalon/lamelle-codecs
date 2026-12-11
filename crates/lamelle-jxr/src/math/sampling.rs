//! Exact integer interpolation used by the T.832 example chroma upsampler,
//! and the decimation an encoder pairs with it.

/// A known chroma-grid offset in quarter-luma-sample units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChromaCentering(u8);

impl ChromaCentering {
    /// Validate a T.832 chroma-centering value supported by the example filter.
    ///
    /// Values zero through four have normative example coefficients. Value
    /// seven means unknown positioning and therefore has no exact filter.
    #[must_use]
    pub const fn new(value: u8) -> Option<Self> {
        if value <= 4 { Some(Self(value)) } else { None }
    }

    /// Coefficients `[h0, h1, h2, h3]` from T.832 Table 181.
    #[inline]
    #[must_use]
    pub const fn coefficients(self) -> [i32; 4] {
        match self.0 {
            0 => [4, 4, 0, 8],
            1 => [5, 3, 1, 7],
            2 => [6, 2, 2, 6],
            3 => [7, 1, 3, 5],
            // `new` keeps the value at most 4
            _ => [8, 0, 4, 4],
        }
    }
}

/// Produce the two output samples associated with one subsampled chroma value.
///
/// `previous` and `next` must already reflect the caller's edge-extension
/// policy. Arithmetic and `+4` rounding follow T.832 Table 180 exactly, for
/// samples of any size: each output lies between the two samples it weighs.
#[inline]
#[must_use]
pub const fn upsample_chroma_pair(
    previous: i32,
    current: i32,
    next: i32,
    centering: ChromaCentering,
) -> [i32; 2] {
    let [h0, h1, h2, h3] = centering.coefficients();
    [
        weighted_pair(previous, h2, current, h3),
        weighted_pair(current, h0, next, h1),
    ]
}

/// Bits of the magnitude of a short sample: the sum of Table 180 over short
/// samples, eight times the larger of them plus four, needs no more than 31.
pub const SHORT_SAMPLE_BITS: u32 = 27;

/// Whether every one of `samples` is short ([`SHORT_SAMPLE_BITS`]).
#[inline]
#[must_use]
pub fn short_samples(samples: &[i32]) -> bool {
    // the magnitudes, or-ed: below the bound when each of them is
    let magnitudes = samples.iter().fold(0_u32, |magnitudes, &sample| {
        magnitudes | sample.unsigned_abs()
    });
    magnitudes < 1 << SHORT_SAMPLE_BITS
}

/// [`upsample_chroma_pair`] of short samples ([`SHORT_SAMPLE_BITS`]), with
/// the coefficients of the centering: the sum of Table 180 as it is.
#[inline]
#[must_use]
pub const fn upsample_short_pair(
    previous: i32,
    current: i32,
    next: i32,
    [h0, h1, h2, h3]: [i32; 4],
) -> [i32; 2] {
    [
        (previous * h2 + current * h3 + 4) >> 3,
        (current * h0 + next * h1 + 4) >> 3,
    ]
}

/// `(first * first_weight + second * second_weight + 4) >> 3` for weights
/// that are not negative and sum to eight.
#[inline]
const fn weighted_pair(first: i32, first_weight: i32, second: i32, second_weight: i32) -> i32 {
    // The rounded mean lies between the two samples whatever their size;
    // only the sum before the division could need more than 32 bits. So
    // each sample is split into its multiple of eight and the remainder
    // 0..=7: the eighths weigh to at most an eighth of the range times
    // eight, and the remainders to at most 7 * 8 + 4, which carries at most
    // seven into them. A row of these is plain 32-bit lane arithmetic.
    (first >> 3) * first_weight
        + (second >> 3) * second_weight
        + (((first & 7) * first_weight + (second & 7) * second_weight + 4) >> 3)
}

#[cfg(test)]
mod tests {
    use super::{
        ChromaCentering, SHORT_SAMPLE_BITS, short_samples, upsample_chroma_pair,
        upsample_short_pair,
    };

    #[test]
    fn interpolation_preserves_constant_extremes_and_rounds_their_midpoint() {
        for value in 0..=4 {
            let centering = ChromaCentering::new(value).unwrap();
            for sample in [i32::MAX, i32::MIN] {
                assert_eq!(
                    upsample_chroma_pair(sample, sample, sample, centering),
                    [sample, sample]
                );
            }
        }
        assert_eq!(
            upsample_chroma_pair(
                i32::MIN,
                i32::MAX,
                i32::MIN,
                ChromaCentering::new(0).unwrap()
            ),
            [i32::MAX, 0]
        );
    }

    #[test]
    fn interpolation_equals_the_table_180_sum_computed_in_64_bits() {
        // Samples around every multiple of eight near zero and at both ends
        // of the range, where a remainder carries or a sum would overflow.
        let samples: [i32; 49] = core::array::from_fn(|index| {
            let offset = i32::try_from(index % 7).unwrap() - 3;
            match index / 7 {
                0 => i32::MIN + 3 + offset,
                1 => i32::MAX - 3 + offset,
                2 => offset,
                3 => 8 + offset,
                4 => -8 + offset,
                5 => 0x1234_5678 + offset,
                _ => -0x1234_5678 + offset,
            }
        });
        let exact = |first: i32, first_weight: i32, second: i32, second_weight: i32| {
            let sum = i64::from(first) * i64::from(first_weight)
                + i64::from(second) * i64::from(second_weight)
                + 4;
            i32::try_from(sum >> 3).unwrap()
        };
        for value in 0..=4 {
            let centering = ChromaCentering::new(value).unwrap();
            let [h0, h1, h2, h3] = centering.coefficients();
            for previous in samples {
                for current in samples {
                    for next in [previous, current, samples[usize::from(value) * 9]] {
                        assert_eq!(
                            upsample_chroma_pair(previous, current, next, centering),
                            [
                                exact(previous, h2, current, h3),
                                exact(current, h0, next, h1)
                            ],
                            "{previous} {current} {next} at centering {value}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn short_samples_sum_as_they_are() {
        let bound = (1 << SHORT_SAMPLE_BITS) - 1;
        assert!(short_samples(&[0, bound, -bound, 7]));
        assert!(!short_samples(&[0, bound + 1]));
        assert!(!short_samples(&[-bound - 1, 0]));
        assert!(!short_samples(&[i32::MIN]));
        let samples = [-bound, -bound + 5, -9, -1, 0, 3, 8, bound - 3, bound];
        for value in 0..=4 {
            let centering = ChromaCentering::new(value).unwrap();
            for previous in samples {
                for current in samples {
                    for next in samples {
                        assert_eq!(
                            upsample_short_pair(previous, current, next, centering.coefficients()),
                            upsample_chroma_pair(previous, current, next, centering),
                            "{previous} {current} {next} at centering {value}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn centering_zero_aligns_even_output_with_current_sample() {
        assert_eq!(
            upsample_chroma_pair(0, 8, 16, ChromaCentering::new(0).unwrap()),
            [8, 12]
        );
    }

    #[test]
    fn centering_four_aligns_odd_output_with_current_sample() {
        assert_eq!(
            upsample_chroma_pair(0, 8, 16, ChromaCentering::new(4).unwrap()),
            [4, 8]
        );
    }

    #[test]
    fn negative_interpolation_uses_normative_signed_shift() {
        assert_eq!(
            upsample_chroma_pair(-9, -4, 3, ChromaCentering::new(2).unwrap()),
            [-5, -2]
        );
    }

    #[test]
    fn unknown_centering_has_no_exact_filter() {
        assert!(ChromaCentering::new(7).is_none());
    }
}
