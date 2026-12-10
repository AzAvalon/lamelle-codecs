//! Bias, scaled-stream rounding, and postscaling from T.832 clauses 9.10.5-9.10.7.

use crate::math::arithmetic::checked_add;
use crate::types::ColorFormat;

use super::{OutputBitDepth, OutputFormatError};

#[inline]
pub(crate) fn scale_integer_component(
    sample: i32,
    component: usize,
    output_color: ColorFormat,
    depth: OutputBitDepth,
    scaled: bool,
) -> Result<i32, OutputFormatError> {
    ChannelScale::resolve(component, output_color, depth, scaled).apply(sample)
}

/// Bias, rounding, and postscaling for one output channel, resolved once so
/// per-sample packing performs only the checked arithmetic.
///
/// Resolution failures are retained and reported by the first `apply`, which
/// keeps error behavior identical to resolving per sample.
#[derive(Clone, Debug)]
pub(crate) enum ChannelScale {
    /// RGBX/BGRX padding, which always stores zero.
    Padding,
    Integer {
        shifted_bias: i32,
        rounding: i32,
        shift: u32,
        post_shift: Option<u32>,
    },
    Invalid(OutputFormatError),
}

impl ChannelScale {
    #[inline]
    pub(crate) fn resolve(
        component: usize,
        output_color: ColorFormat,
        depth: OutputBitDepth,
        scaled: bool,
    ) -> Self {
        let bias = match bias(depth) {
            Ok(bias) => bias,
            Err(error) => return Self::Invalid(error),
        };
        let component_bias = match output_color {
            ColorFormat::Cmyk if component < 3 => bias >> 1,
            ColorFormat::Cmyk => -(bias >> 1),
            ColorFormat::Rgbe => 0,
            _ => bias,
        };
        let scale = u32::from(scaled) * 3;
        let shifted_bias = match checked_shift_left(component_bias, scale, "scaling sample bias") {
            Ok(shifted_bias) => shifted_bias,
            Err(error) => return Self::Invalid(error),
        };
        let rounding = if scaled {
            match depth {
                OutputBitDepth::Bit1White
                | OutputBitDepth::Bit1Black
                | OutputBitDepth::U16 { .. } => 4,
                _ => 3,
            }
        } else {
            0
        };
        let shift = if matches!(depth, OutputBitDepth::Rgb565) && component != 1 {
            scale + 1
        } else {
            scale
        };
        let post_shift = match depth {
            OutputBitDepth::U16 { shift_bits }
            | OutputBitDepth::I16 { shift_bits }
            | OutputBitDepth::I32 { shift_bits } => Some(u32::from(shift_bits)),
            _ => None,
        };
        Self::Integer {
            shifted_bias,
            rounding,
            shift,
            post_shift,
        }
    }

    /// The scale of an alpha channel: a luma sample of the alpha plane's own
    /// depth and scaled flag, whatever the colour channels beside it use.
    #[inline]
    pub(crate) fn alpha(depth: OutputBitDepth, scaled: bool) -> Self {
        Self::resolve(0, ColorFormat::Luma, depth, scaled)
    }

    #[inline]
    pub(crate) fn apply(&self, sample: i32) -> Result<i32, OutputFormatError> {
        match *self {
            Self::Padding => Ok(0),
            Self::Invalid(ref error) => Err(error.clone()),
            Self::Integer {
                shifted_bias,
                rounding,
                shift,
                post_shift,
            } => {
                let biased = checked_add(sample, shifted_bias)
                    .map_err(|_| OutputFormatError::arithmetic("adding output bias"))?;
                let scaled_sample = checked_add(biased, rounding)
                    .map_err(|_| OutputFormatError::arithmetic("adding scaled-stream rounding"))?
                    >> shift;
                Ok(match post_shift {
                    Some(bits) => saturating_shift_left(scaled_sample, bits),
                    None => scaled_sample,
                })
            }
        }
    }
}

fn bias(depth: OutputBitDepth) -> Result<i32, OutputFormatError> {
    let (base, shift) = match depth {
        OutputBitDepth::Rgb555 => (1 << 4, 0),
        OutputBitDepth::Rgb565 => (1 << 5, 0),
        OutputBitDepth::U8 => (1 << 7, 0),
        OutputBitDepth::U10 | OutputBitDepth::Rgb101010 => (1 << 9, 0),
        OutputBitDepth::U16 { shift_bits } => (1 << 15, shift_bits),
        OutputBitDepth::I16 { shift_bits } | OutputBitDepth::I32 { shift_bits } => (0, shift_bits),
        OutputBitDepth::Bit1White
        | OutputBitDepth::Bit1Black
        | OutputBitDepth::F16
        | OutputBitDepth::F32 { .. } => (0, 0),
    };
    if shift >= 32 {
        return Err(OutputFormatError::UnsupportedCombination {
            combination: "integer SHIFT_BITS greater than 31",
        });
    }
    Ok(base >> shift)
}

/// `value << bits`, held at the 32-bit limit when it passes it.
///
/// T.832 postscales a fixed-point sample and then clips it to its output
/// range. No output is wider than 32 bits, so a sample that lossy coding
/// carried past the limit clips to the same value from here.
fn saturating_shift_left(value: i32, bits: u32) -> i32 {
    let limit = if value < 0 { i32::MIN } else { i32::MAX };
    i32::try_from(i64::from(value) << bits.min(31)).unwrap_or(limit)
}

fn checked_shift_left(
    value: i32,
    bits: u32,
    operation: &'static str,
) -> Result<i32, OutputFormatError> {
    value
        .checked_shl(bits)
        .and_then(|shifted| (shifted >> bits == value).then_some(shifted))
        .ok_or_else(|| OutputFormatError::arithmetic(operation))
}

#[cfg(test)]
mod tests {
    use crate::types::ColorFormat;

    use super::scale_integer_component;
    use crate::native::output_format::OutputBitDepth;

    #[test]
    fn scaled_u8_adds_bias_then_rounds_down() {
        assert_eq!(
            scale_integer_component(-1, 0, ColorFormat::Luma, OutputBitDepth::U8, true).unwrap(),
            128
        );
        assert_eq!(
            scale_integer_component(-5, 0, ColorFormat::Luma, OutputBitDepth::U8, true).unwrap(),
            127
        );
    }

    #[test]
    fn integer_postshift_follows_scaling() {
        assert_eq!(
            scale_integer_component(
                7,
                0,
                ColorFormat::Luma,
                OutputBitDepth::I16 { shift_bits: 3 },
                true,
            )
            .unwrap(),
            8
        );
    }

    #[test]
    fn a_postscaled_sample_past_the_32_bit_limit_is_clipped_to_it() {
        let scale = |sample| {
            scale_integer_component(
                sample,
                0,
                ColorFormat::Luma,
                OutputBitDepth::I32 { shift_bits: 10 },
                false,
            )
            .unwrap()
        };
        assert_eq!(scale((1 << 21) - 1), i32::MAX & !0x3ff);
        assert_eq!(scale(1 << 21), i32::MAX);
        assert_eq!(scale(i32::MAX), i32::MAX);
        assert_eq!(scale(-(1 << 21)), i32::MIN);
        assert_eq!(scale(-(1 << 21) - 1), i32::MIN);
    }
}
