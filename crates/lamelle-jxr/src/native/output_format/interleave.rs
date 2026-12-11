//! Row-parallel interleaved integer stores for the common luma and RGB
//! layouts, and the loads that run them backwards for the encoder.
//!
//! The store kernels use wrapping arithmetic and accumulate an upper bound of
//! every input magnitude. Inputs below [`SAFE_MAGNITUDE`] cannot overflow any
//! checked step of the normative conversion, bias, rounding, or postscaling,
//! so wrapping and checked results are identical. Callers rerun the checked
//! scalar packer when a kernel declines, which keeps every error and value
//! bit-exact. A load reads stored integers, whose range bounds every value
//! it forms, so it is resolved only where wrapping is exact for all of them.

use crate::types::{ChannelLayout, ColorFormat, PixelFormat};

use super::{
    OutputBitDepth,
    color::inverse_yuv_lanes,
    packing::{FormatContext, layout, strided_length},
    scaling::ChannelScale,
};

/// Exclusive input magnitude bound for which wrapping arithmetic is exact.
const SAFE_MAGNITUDE: u32 = 1 << 26;
/// Rows are grouped so that each parallel task stores at least this many pixels.
const PIXELS_PER_TASK: usize = 16 * 1024;

/// Integer storage written by the interleaved stores and read by the loads.
pub(crate) trait InterleavedSample: Copy + Default + Send + Sync + Into<i32> {
    fn from_clamped(value: i32) -> Self;

    /// The samples as bytes, for the 8-bit vector stores.
    #[cfg(feature = "simd")]
    #[inline]
    fn as_bytes(_samples: &mut [Self]) -> Option<&mut [u8]> {
        None
    }
}

impl InterleavedSample for u8 {
    #[cfg(feature = "simd")]
    #[inline]
    fn as_bytes(samples: &mut [Self]) -> Option<&mut [u8]> {
        Some(samples)
    }

    #[inline]
    fn from_clamped(value: i32) -> Self {
        Self::try_from(value).unwrap_or_default()
    }
}

impl InterleavedSample for u16 {
    #[inline]
    fn from_clamped(value: i32) -> Self {
        Self::try_from(value).unwrap_or_default()
    }
}

/// Bias, rounding, shift, postscale, and clip for one channel.
#[derive(Clone, Copy)]
struct IntegerScale {
    addition: i32,
    shift: u32,
    post_shift: u32,
    maximum: i32,
}

impl IntegerScale {
    fn resolve(scale: &ChannelScale, maximum: i32) -> Option<Self> {
        let ChannelScale::Integer {
            shifted_bias,
            rounding,
            shift,
            post_shift,
        } = *scale
        else {
            return None;
        };
        let scale = Self {
            addition: shifted_bias.checked_add(rounding)?,
            shift,
            post_shift: post_shift.unwrap_or(0),
            maximum,
        };
        // Bound every intermediate for the largest admitted input, including
        // the fourfold growth of the inverse YUV transform.
        let largest = i64::from(SAFE_MAGNITUDE) * 4 + 2 + i64::from(scale.addition.unsigned_abs());
        let shifted = (largest >> scale.shift.min(63)) + 1;
        (scale.shift < 32
            && scale.post_shift < 32
            && shifted << scale.post_shift <= i64::from(i32::MAX))
        .then_some(scale)
    }

    #[inline]
    fn apply<T: InterleavedSample>(self, sample: i32) -> T {
        let scaled = (sample.wrapping_add(self.addition) >> self.shift) << self.post_shift;
        T::from_clamped(scaled.clamp(0, self.maximum))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Conversion {
    Luma,
    LumaToRgb,
    YuvToRgb,
}

#[derive(Clone, Copy)]
struct Plan<'a> {
    conversion: Conversion,
    color: IntegerScale,
    alpha: Option<IntegerScale>,
    planes: [Rows<'a>; 3],
    alpha_rows: Option<Rows<'a>>,
    width: usize,
}

/// Cropped row access into one borrowed component plane.
#[derive(Clone, Copy)]
struct Rows<'a> {
    samples: &'a [i32],
    stride: usize,
    first: usize,
}

impl<'a> Rows<'a> {
    fn new(plane: super::ComponentPlane<'a>, crop_x: u32, crop_y: u32) -> Option<Self> {
        let x = usize::try_from(crop_x.checked_sub(plane.origin_x)?).ok()?;
        let y = usize::try_from(crop_y.checked_sub(plane.origin_y)?).ok()?;
        Some(Self {
            samples: plane.samples,
            stride: plane.stride,
            first: y.checked_mul(plane.stride)?.checked_add(x)?,
        })
    }

    #[inline]
    fn row(self, y: usize, width: usize) -> &'a [i32] {
        let start = self.first + y * self.stride;
        &self.samples[start..start + width]
    }
}

/// Stores the cropped image when its layout has an interleaved kernel.
///
/// Returns `false` without a meaningful partial result when the request is not
/// covered or an input sample is outside the exact wrapping range; the caller
/// must then run the checked scalar packer over the whole output.
pub(super) fn try_store<T: InterleavedSample>(
    context: FormatContext<'_>,
    output: &mut [T],
) -> bool {
    let Some((plan, shape)) = plan(context) else {
        return false;
    };
    let channels = shape.channels();
    let row_length = plan.width * channels;
    if row_length != context.row
        || output.len() != strided_length(context.height, row_length, context.stride)
    {
        return false;
    }
    if plan.width == 0 || context.height == 0 {
        return true;
    }
    let rows_per_task = (PIXELS_PER_TASK / plan.width).max(1);
    let store_task = |task: usize, rows: &mut [T]| {
        rows.chunks_mut(context.stride)
            .enumerate()
            .fold(0, |bits, (row, destination)| {
                let destination = &mut destination[..row_length];
                bits | store_row(plan, shape, task * rows_per_task + row, destination)
            })
    };
    // Small images stay on the calling thread rather than entering the pool.
    let magnitude = context
        .executor
        .if_worth(plan.width * context.height >= PIXELS_PER_TASK * 4)
        .fold_chunks(
            output,
            rows_per_task * context.stride,
            0,
            store_task,
            |left, right| left | right,
        );
    magnitude < SAFE_MAGNITUDE
}

#[derive(Clone, Copy)]
enum Shape {
    Luma,
    LumaAlpha,
    Rgb { reverse: bool },
    RgbPadding { reverse: bool },
    RgbAlpha { reverse: bool },
}

impl Shape {
    const fn channels(self) -> usize {
        match self {
            Self::Luma => 1,
            Self::LumaAlpha => 2,
            Self::Rgb { .. } => 3,
            Self::RgbPadding { .. } | Self::RgbAlpha { .. } => 4,
        }
    }
}

impl Shape {
    /// The layout of `format`'s pixels whose colour channels convert to and
    /// from `internal` components through the interleaved kernels, with the
    /// largest value a channel of `bit_depth` stores in it.
    fn resolve(
        (internal, output): (ColorFormat, ColorFormat),
        format: PixelFormat,
        bit_depth: OutputBitDepth,
    ) -> Option<(Conversion, Self, i32)> {
        let maximum = match (bit_depth, format) {
            (OutputBitDepth::U8, PixelFormat::U8(_))
            | (OutputBitDepth::U10 | OutputBitDepth::U16 { .. }, PixelFormat::U16(_)) => {
                i32::from(bit_depth.maximum()?)
            }
            _ => return None,
        };
        let conversion = match (internal, output) {
            (ColorFormat::Luma, ColorFormat::Luma) => Conversion::Luma,
            (ColorFormat::Luma, ColorFormat::Rgb) => Conversion::LumaToRgb,
            (ColorFormat::Yuv(crate::types::ChromaSampling::Cs444), ColorFormat::Rgb) => {
                Conversion::YuvToRgb
            }
            _ => return None,
        };
        let shape = match (conversion, layout(format)) {
            (Conversion::Luma, ChannelLayout::Luma) => Self::Luma,
            (Conversion::Luma, ChannelLayout::LumaAlpha) => Self::LumaAlpha,
            (Conversion::Luma, _) => return None,
            (_, ChannelLayout::Rgb) => Self::Rgb { reverse: false },
            (_, ChannelLayout::Bgr) => Self::Rgb { reverse: true },
            (_, ChannelLayout::Rgbx) => Self::RgbPadding { reverse: false },
            (_, ChannelLayout::Bgrx) => Self::RgbPadding { reverse: true },
            (_, ChannelLayout::Rgba) => Self::RgbAlpha { reverse: false },
            (_, ChannelLayout::Bgra) => Self::RgbAlpha { reverse: true },
            _ => return None,
        };
        Some((conversion, shape, maximum))
    }

    const fn has_alpha(self) -> bool {
        matches!(self, Self::LumaAlpha | Self::RgbAlpha { .. })
    }
}

fn plan(context: FormatContext<'_>) -> Option<(Plan<'_>, Shape)> {
    let request = context.request;
    let (conversion, shape, maximum) = Shape::resolve(
        (request.internal_color, request.output_color),
        request.pixel_format,
        request.bit_depth,
    )?;
    let has_alpha = shape.has_alpha();
    if has_alpha != context.alpha.is_some() || context.planes.is_empty() {
        return None;
    }
    let primaries = shape.channels() - usize::from(has_alpha);
    // Every color channel of these layouts resolves to one shared scale.
    let color = IntegerScale::resolve(&context.channel_scale(0, false), maximum)?;
    let alpha = if has_alpha {
        Some(IntegerScale::resolve(
            &context.channel_scale(primaries, true),
            maximum,
        )?)
    } else {
        None
    };
    let crop = request.crop;
    let first = Rows::new(context.planes[0], crop.x, crop.y)?;
    let mut planes = [first; 3];
    if conversion == Conversion::YuvToRgb {
        for (rows, &plane) in planes.iter_mut().zip(context.planes).skip(1) {
            *rows = Rows::new(plane, crop.x, crop.y)?;
        }
    }
    let alpha_rows = context
        .alpha
        .map(|plane| Rows::new(plane, crop.x, crop.y))
        .map_or(Some(None), |rows| rows.map(Some))?;
    Some((
        Plan {
            conversion,
            color,
            alpha,
            planes,
            alpha_rows,
            width: context.width,
        },
        shape,
    ))
}

/// Stores one output row and returns the OR of its input magnitudes.
fn store_row<T: InterleavedSample>(
    plan: Plan<'_>,
    shape: Shape,
    y: usize,
    output: &mut [T],
) -> u32 {
    let width = plan.width;
    let alpha = plan.alpha_rows.map(|rows| rows.row(y, width));
    match (plan.conversion, shape) {
        (Conversion::Luma, Shape::Luma) => {
            store_luma(plan.planes[0].row(y, width), plan.color, output)
        }
        (Conversion::Luma, Shape::LumaAlpha) => store_luma_alpha(
            plan.planes[0].row(y, width),
            alpha.unwrap_or_default(),
            plan.color,
            plan.alpha.unwrap_or(plan.color),
            output,
        ),
        (conversion, shape) => {
            let rows = [
                plan.planes[0].row(y, width),
                plan.planes[1].row(y, width),
                plan.planes[2].row(y, width),
            ];
            let gray = conversion == Conversion::LumaToRgb;
            match shape {
                Shape::Rgb { reverse } => {
                    store_rgb::<T, 3>(rows, gray, reverse, None, plan.color, output)
                }
                Shape::RgbPadding { reverse } => {
                    store_rgb::<T, 4>(rows, gray, reverse, None, plan.color, output)
                }
                Shape::RgbAlpha { reverse } => store_rgb::<T, 4>(
                    rows,
                    gray,
                    reverse,
                    alpha.zip(plan.alpha),
                    plan.color,
                    output,
                ),
                // luma shapes use the luma conversion: all bits set fails the range check
                Shape::Luma | Shape::LumaAlpha => u32::MAX,
            }
        }
    }
}

#[inline]
fn store_luma<T: InterleavedSample>(source: &[i32], scale: IntegerScale, output: &mut [T]) -> u32 {
    let mut bits = 0;
    for (destination, &sample) in output.iter_mut().zip(source) {
        bits |= sample.unsigned_abs();
        *destination = scale.apply(sample);
    }
    bits
}

#[inline]
fn store_luma_alpha<T: InterleavedSample>(
    source: &[i32],
    alpha: &[i32],
    color: IntegerScale,
    alpha_scale: IntegerScale,
    output: &mut [T],
) -> u32 {
    let mut bits = 0;
    for ((destination, &sample), &opacity) in output
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(source)
        .zip(alpha)
    {
        bits |= sample.unsigned_abs() | opacity.unsigned_abs();
        destination[0] = color.apply(sample);
        destination[1] = alpha_scale.apply(opacity);
    }
    bits
}

#[inline]
fn store_rgb<T: InterleavedSample, const CHANNELS: usize>(
    rows: [&[i32]; 3],
    gray: bool,
    reverse: bool,
    alpha: Option<(&[i32], IntegerScale)>,
    scale: IntegerScale,
    output: &mut [T],
) -> u32 {
    let mut bits = 0;
    #[cfg_attr(
        not(feature = "simd"),
        expect(unused_mut, reason = "only the vector path advances them")
    )]
    let mut rows = rows;
    #[cfg_attr(
        not(feature = "simd"),
        expect(unused_mut, reason = "only the vector path advances them")
    )]
    let mut output = output;
    #[cfg(feature = "simd")]
    if CHANNELS == 3
        && !gray
        && alpha.is_none()
        && let Some(bytes) = T::as_bytes(output)
    {
        let vector = crate::simd::Scale8 {
            addition: scale.addition,
            shift: scale.shift,
            post_shift: scale.post_shift,
            maximum: scale.maximum,
        };
        if let Some((done, vector_bits)) = crate::simd::yuv_rgb8(rows, bytes, reverse, vector) {
            bits |= vector_bits;
            rows = rows.map(|row| row.get(done..).unwrap_or_default());
            output = output.get_mut(done * CHANNELS..).unwrap_or_default();
        }
    }
    let pixels = output.as_chunks_mut::<CHANNELS>().0.iter_mut();
    if gray {
        for (destination, &luma) in pixels.zip(rows[0]) {
            bits |= luma.unsigned_abs();
            let value = scale.apply(luma);
            destination[..3].fill(value);
            if CHANNELS == 4 {
                destination[3] = T::default();
            }
        }
    } else {
        for (((destination, &y), &u), &v) in pixels.zip(rows[0]).zip(rows[1]).zip(rows[2]) {
            bits |= y.unsigned_abs() | u.unsigned_abs() | v.unsigned_abs();
            let [red, green, blue] = inverse_yuv_lanes([y, u, v]);
            let (first, last) = if reverse { (blue, red) } else { (red, blue) };
            destination[0] = scale.apply(first);
            destination[1] = scale.apply(green);
            destination[2] = scale.apply(last);
            if CHANNELS == 4 {
                destination[3] = T::default();
            }
        }
    }
    if let Some((alpha, alpha_scale)) = alpha {
        for (destination, &opacity) in output.as_chunks_mut::<CHANNELS>().0.iter_mut().zip(alpha) {
            bits |= opacity.unsigned_abs();
            destination[CHANNELS - 1] = alpha_scale.apply(opacity);
        }
    }
    bits
}
