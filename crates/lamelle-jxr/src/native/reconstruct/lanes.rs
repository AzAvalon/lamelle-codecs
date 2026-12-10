//! Four-lane wrapping forms of the core transform and 4-by-4 overlap filter,
//! in both directions, applied in place to horizontally adjacent plane blocks.
//!
//! Decoding and encoding run the same plane traversal, grouping, threading,
//! and SIMD dispatch; a [`BlockKernel`] supplies only the operator.
//!
//! Each kernel repeats the operation order of the checked `jxr-math` oracle with
//! wrapping arithmetic. A group of four blocks uses a kernel only when every
//! input magnitude is below that kernel's bound, which the tests derive by
//! interval arithmetic so that no intermediate can leave `i32`; wrapping and
//! checked results are then identical. Other groups run the checked scalar
//! operators, so every value and error matches the oracle.

#![expect(
    clippy::inline_always,
    reason = "a kernel's lifting steps must be inlined into it for its values to stay in \
              registers, on one-sample lanes as on vectors; LLVM keeps steps used twice \
              apart, and passes their values through memory"
)]

use core::sync::atomic::{AtomicBool, Ordering};

use crate::math::tables::INVERSE_PERMUTATION;
use crate::native::cpu::Level;

use crate::math::{
    overlap::{forward_overlap_filter_4x4, inverse_overlap_filter_4x4},
    transform::forward_core_transform,
};

use super::{ReconstructionError, transform::inverse_core_transform};
use crate::native::executor::Executor;

/// Exclusive input magnitude bound for the core-transform lane kernels.
const TRANSFORM_BOUND: u32 = 1 << 25;
/// Exclusive input magnitude bound for the overlap-filter lane kernels.
const OVERLAP_BOUND: u32 = 1 << 23;

/// One 4-by-4 block operator: its lane form, the checked scalar oracle it
/// mirrors, and the input bound below which the two agree.
///
/// Groups whose inputs reach the bound run the oracle instead, so every
/// value and error is the oracle's.
pub(crate) trait BlockKernel {
    /// Exclusive magnitude bound keeping every lane intermediate in `i32`.
    const BOUND: u32;

    fn lanes<L: Lane>(values: &mut [L; 16]);

    fn checked(values: &mut [i32; 16]) -> Result<(), ReconstructionError>;
}

/// Inverse core transform of reconstruction.
pub(crate) struct InverseTransform;
/// Forward core transform of analysis.
pub(crate) struct ForwardTransform;
/// Overlap postfilter of reconstruction.
pub(crate) struct Postfilter;
/// Overlap prefilter of analysis.
pub(crate) struct Prefilter;

impl BlockKernel for InverseTransform {
    const BOUND: u32 = TRANSFORM_BOUND;

    #[inline]
    fn lanes<L: Lane>(values: &mut [L; 16]) {
        inverse_core_transform_lanes(values);
    }

    #[inline]
    fn checked(values: &mut [i32; 16]) -> Result<(), ReconstructionError> {
        inverse_core_transform(values)
    }
}

impl BlockKernel for ForwardTransform {
    const BOUND: u32 = TRANSFORM_BOUND;

    #[inline]
    fn lanes<L: Lane>(values: &mut [L; 16]) {
        forward_core_transform_lanes(values);
    }

    #[inline]
    fn checked(values: &mut [i32; 16]) -> Result<(), ReconstructionError> {
        forward_core_transform(values)
            .map_err(|_| ReconstructionError::ArithmeticOverflow("forward core transform"))
    }
}

impl BlockKernel for Postfilter {
    const BOUND: u32 = OVERLAP_BOUND;

    #[inline]
    fn lanes<L: Lane>(values: &mut [L; 16]) {
        inverse_overlap_filter_4x4_lanes(values);
    }

    #[inline]
    fn checked(values: &mut [i32; 16]) -> Result<(), ReconstructionError> {
        inverse_overlap_filter_4x4(values)
            .map_err(|_| ReconstructionError::ArithmeticOverflow("overlap postfilter"))
    }
}

impl BlockKernel for Prefilter {
    const BOUND: u32 = OVERLAP_BOUND;

    #[inline]
    fn lanes<L: Lane>(values: &mut [L; 16]) {
        forward_overlap_filter_4x4_lanes(values);
    }

    #[inline]
    fn checked(values: &mut [i32; 16]) -> Result<(), ReconstructionError> {
        forward_overlap_filter_4x4(values)
            .map_err(|_| ReconstructionError::ArithmeticOverflow("overlap prefilter"))
    }
}
/// Macroblocks from which the per-macroblock stages of reconstruction and
/// analysis share their work out; fewer stay on the calling thread.
pub(crate) const PARALLEL_MACROBLOCKS: usize = 64;
/// Samples from which the plane traversals share their work out: those of
/// [`PARALLEL_MACROBLOCKS`] full-resolution macroblocks.
pub(crate) const PARALLEL_SAMPLES: usize = PARALLEL_MACROBLOCKS * 256;

pub(crate) type SimdReporter = AtomicBool;

#[inline]
pub(crate) fn simd_used(reporter: &SimdReporter) -> bool {
    reporter.load(Ordering::Relaxed)
}

/// Runs `operation` over consecutive `band`-sized chunks, through `executor`
/// for planes large enough to share out.
///
/// A traversal is written once, for a strip of block rows; a whole plane is
/// the strip that covers it. A strip a decoder streams through is already
/// the unit one thread runs, and is given the calling thread.
fn try_for_each_band(
    executor: Executor,
    samples: &mut [i32],
    band: usize,
    operation: impl Fn(&mut [i32]) -> Result<(), ReconstructionError> + Sync + Send,
) -> Result<(), ReconstructionError> {
    executor
        .if_worth(samples.len() >= PARALLEL_SAMPLES)
        .try_for_each_chunk(samples, band, |_, band| operation(band))
}

/// Lane-wise integer operations used by the lifting kernels.
pub(crate) trait Lane: Copy {
    fn add(self, other: Self) -> Self;
    fn sub(self, other: Self) -> Self;
    fn add_const(self, value: i32) -> Self;
    fn shr(self, bits: u32) -> Self;
    fn mul3(self) -> Self;
    fn neg(self) -> Self;
}

/// One sample: the lane of a target without vectors, with the wrapping
/// arithmetic of a vector lane.
impl Lane for i32 {
    #[inline]
    fn add(self, other: Self) -> Self {
        self.wrapping_add(other)
    }

    #[inline]
    fn sub(self, other: Self) -> Self {
        self.wrapping_sub(other)
    }

    #[inline]
    fn add_const(self, value: i32) -> Self {
        self.wrapping_add(value)
    }

    #[inline]
    fn shr(self, bits: u32) -> Self {
        self >> bits
    }

    #[inline]
    fn mul3(self) -> Self {
        self.wrapping_mul(3)
    }

    #[inline]
    fn neg(self) -> Self {
        self.wrapping_neg()
    }
}

/// Applies `operation` to the four elements `indices` of `values`, each
/// read and written by its own index so that every one keeps a place of
/// its own wherever the compiler does not unroll a loop over them.
#[inline(always)]
fn group<L: Lane>(
    values: &mut [L; 16],
    [a, b, c, d]: [usize; 4],
    operation: impl FnOnce(&mut [L; 4]),
) {
    let mut lanes = [values[a], values[b], values[c], values[d]];
    operation(&mut lanes);
    [values[a], values[b], values[c], values[d]] = lanes;
}

/// [`group`] for two elements.
#[inline(always)]
fn pair<L: Lane>(values: &mut [L; 16], [a, b]: [usize; 2], operation: impl FnOnce(&mut [L; 2])) {
    let mut lanes = [values[a], values[b]];
    operation(&mut lanes);
    [values[a], values[b]] = lanes;
}

/// Mirrors `crate::math::transform::inverse_core_transform`.
#[inline(always)]
pub(super) fn inverse_core_transform_lanes<L: Lane>(values: &mut [L; 16]) {
    let input = *values;
    for (source, destination) in INVERSE_PERMUTATION.into_iter().enumerate() {
        values[destination] = input[source];
    }
    group(values, [0, 1, 4, 5], |lanes| t2x2h(lanes, 1));
    group(values, [2, 3, 6, 7], inverse_todd);
    group(values, [8, 12, 9, 13], inverse_todd);
    group(values, [10, 11, 14, 15], inverse_todd_odd);
    for indices in [[0, 3, 12, 15], [5, 6, 9, 10], [1, 2, 13, 14], [4, 7, 8, 11]] {
        group(values, indices, |lanes| t2x2h(lanes, 0));
    }
}

/// Mirrors `crate::math::transform::forward_core_transform`.
#[inline(always)]
pub(super) fn forward_core_transform_lanes<L: Lane>(values: &mut [L; 16]) {
    for indices in [[4, 7, 8, 11], [1, 2, 13, 14], [5, 6, 9, 10], [0, 3, 12, 15]] {
        group(values, indices, |lanes| t2x2h(lanes, 0));
    }
    group(values, [10, 11, 14, 15], forward_todd_odd);
    group(values, [8, 12, 9, 13], forward_todd);
    group(values, [2, 3, 6, 7], forward_todd);
    group(values, [0, 1, 4, 5], |lanes| t2x2h(lanes, 1));
    let input = *values;
    for (destination, source) in INVERSE_PERMUTATION.into_iter().enumerate() {
        values[destination] = input[source];
    }
}

/// Mirrors `crate::math::overlap::forward_overlap_filter_4x4`.
#[inline(always)]
pub(super) fn forward_overlap_filter_4x4_lanes<L: Lane>(values: &mut [L; 16]) {
    for indices in [[0, 3, 12, 15], [1, 2, 13, 14], [4, 7, 8, 11], [5, 6, 9, 10]] {
        group(values, indices, forward_hadamard_pre);
    }
    for indices in [[0, 15], [1, 14], [4, 11], [5, 10]] {
        pair(values, indices, forward_scale);
    }
    group(values, [10, 11, 14, 15], forward_todd_odd_pre);
    for indices in [[13, 12], [9, 8], [7, 3], [6, 2]] {
        pair(values, indices, forward_rotate);
    }
    for indices in [[0, 3, 12, 15], [1, 2, 13, 14], [4, 7, 8, 11], [5, 6, 9, 10]] {
        group(values, indices, |lanes| t2x2h(lanes, 0));
    }
}

/// Mirrors `crate::math::overlap::inverse_overlap_filter_4x4`.
#[inline(always)]
pub(super) fn inverse_overlap_filter_4x4_lanes<L: Lane>(values: &mut [L; 16]) {
    for indices in [[0, 3, 12, 15], [1, 2, 13, 14], [4, 7, 8, 11], [5, 6, 9, 10]] {
        group(values, indices, |lanes| t2x2h(lanes, 0));
    }
    for indices in [[13, 12], [9, 8], [7, 3], [6, 2]] {
        pair(values, indices, inverse_rotate);
    }
    group(values, [10, 11, 14, 15], inverse_todd_odd_post);
    for indices in [[0, 15], [1, 14], [4, 11], [5, 10]] {
        pair(values, indices, inverse_scale);
    }
    for indices in [[0, 3, 12, 15], [1, 2, 13, 14], [4, 7, 8, 11], [5, 6, 9, 10]] {
        group(values, indices, inverse_hadamard_post);
    }
}

#[inline(always)]
fn t2x2h<L: Lane>(v: &mut [L; 4], rounding: i32) {
    v[0] = v[0].add(v[3]);
    v[1] = v[1].sub(v[2]);
    let first = v[0].sub(v[1]).add_const(rounding).shr(1);
    let second = v[2];
    v[2] = first.sub(v[3]);
    v[3] = first.sub(second);
    v[0] = v[0].sub(v[3]);
    v[1] = v[1].add(v[2]);
}

#[inline(always)]
fn inverse_todd<L: Lane>(v: &mut [L; 4]) {
    v[1] = v[1].add(v[3]);
    v[0] = v[0].sub(v[2]);
    v[3] = v[3].sub(v[1].shr(1));
    v[2] = v[2].add(v[0].add_const(1).shr(1));
    v[0] = v[0].sub(v[1].mul3().add_const(4).shr(3));
    v[1] = v[1].add(v[0].mul3().add_const(4).shr(3));
    v[2] = v[2].sub(v[3].mul3().add_const(4).shr(3));
    v[3] = v[3].add(v[2].mul3().add_const(4).shr(3));
    v[2] = v[2].sub(v[1].add_const(1).shr(1));
    v[3] = v[0].add_const(1).shr(1).sub(v[3]);
    v[1] = v[1].add(v[2]);
    v[0] = v[0].sub(v[3]);
}

#[inline(always)]
fn inverse_todd_odd<L: Lane>(v: &mut [L; 4]) {
    v[3] = v[3].add(v[0]);
    v[2] = v[2].sub(v[1]);
    let first = v[3].shr(1);
    let second = v[2].shr(1);
    v[0] = v[0].sub(first);
    v[1] = v[1].add(second);
    v[0] = v[0].sub(v[1].mul3().add_const(3).shr(3));
    v[1] = v[1].add(v[0].mul3().add_const(3).shr(2));
    v[0] = v[0].sub(v[1].mul3().add_const(4).shr(3));
    v[1] = v[1].sub(second);
    v[0] = v[0].add(first);
    v[2] = v[2].add(v[1]);
    v[3] = v[3].sub(v[0]);
    v[1] = v[1].neg();
    v[2] = v[2].neg();
}

#[inline(always)]
fn forward_todd<L: Lane>(v: &mut [L; 4]) {
    v[0] = v[0].add(v[3]);
    v[1] = v[1].sub(v[2]);
    v[3] = v[0].add_const(1).shr(1).sub(v[3]);
    v[2] = v[2].add(v[1].add_const(1).shr(1));
    v[3] = v[3].sub(v[2].mul3().add_const(4).shr(3));
    v[2] = v[2].add(v[3].mul3().add_const(4).shr(3));
    v[1] = v[1].sub(v[0].mul3().add_const(4).shr(3));
    v[0] = v[0].add(v[1].mul3().add_const(4).shr(3));
    v[2] = v[2].sub(v[0].add_const(1).shr(1));
    v[3] = v[3].add(v[1].shr(1));
    v[0] = v[0].add(v[2]);
    v[1] = v[1].sub(v[3]);
}

#[inline(always)]
fn forward_todd_odd<L: Lane>(v: &mut [L; 4]) {
    v[1] = v[1].neg();
    v[2] = v[2].neg();
    v[3] = v[3].add(v[0]);
    v[2] = v[2].sub(v[1]);
    let first = v[3].shr(1);
    let second = v[2].shr(1);
    v[0] = v[0].sub(first);
    v[1] = v[1].add(second);
    v[0] = v[0].add(v[1].mul3().add_const(4).shr(3));
    v[1] = v[1].sub(v[0].mul3().add_const(3).shr(2));
    v[0] = v[0].add(v[1].mul3().add_const(3).shr(3));
    v[1] = v[1].sub(second);
    v[0] = v[0].add(first);
    v[2] = v[2].add(v[1]);
    v[3] = v[3].sub(v[0]);
}

#[inline(always)]
fn forward_rotate<L: Lane>(v: &mut [L; 2]) {
    v[1] = v[1].sub(v[0].add_const(1).shr(1));
    v[0] = v[0].add(v[1].add_const(1).shr(1));
}

#[inline(always)]
fn forward_scale<L: Lane>(v: &mut [L; 2]) {
    v[1] = v[1].add(v[0].shr(10));
    v[1] = v[1].sub(v[0].shr(7));
    v[1] = v[1].sub(v[0].mul3().shr(4));
    v[0] = v[0].sub(v[1].mul3().shr(3));
    v[1] = v[0].shr(1).sub(v[1]);
    v[0] = v[0].sub(v[1]);
}

#[inline(always)]
fn forward_hadamard_pre<L: Lane>(v: &mut [L; 4]) {
    v[1] = v[1].sub(v[2]);
    v[0] = v[0].add(v[3]);
    v.swap(2, 3);
    v[2] = v[0].sub(v[1]).shr(1).sub(v[2]);
    v[3] = v[3].add(v[1].shr(1));
    v[0] = v[0].sub(v[3].mul3().add_const(4).shr(3));
    v[1] = v[1].add(v[2]);
}

#[inline(always)]
fn forward_todd_odd_pre<L: Lane>(v: &mut [L; 4]) {
    v[3] = v[3].add(v[0]);
    v[2] = v[2].sub(v[1]);
    let first = v[3].shr(1);
    let second = v[2].shr(1);
    v[0] = v[0].sub(first);
    v[1] = v[1].add(second);
    v[0] = v[0].add(v[1].mul3().add_const(4).shr(3));
    v[1] = v[1].sub(v[0].mul3().add_const(2).shr(2));
    v[0] = v[0].add(v[1].mul3().add_const(6).shr(3));
    v[1] = v[1].sub(second);
    v[0] = v[0].add(first);
    v[2] = v[2].add(v[1]);
    v[3] = v[3].sub(v[0]);
}

#[inline(always)]
fn inverse_rotate<L: Lane>(v: &mut [L; 2]) {
    v[0] = v[0].sub(v[1].add_const(1).shr(1));
    v[1] = v[1].add(v[0].add_const(1).shr(1));
}

#[inline(always)]
fn inverse_scale<L: Lane>(v: &mut [L; 2]) {
    v[0] = v[0].add(v[1]);
    v[1] = v[0].shr(1).sub(v[1]);
    v[0] = v[0].add(v[1].mul3().shr(3));
    v[1] = v[1].add(v[0].mul3().shr(4));
    v[1] = v[1].add(v[0].shr(7));
    v[1] = v[1].sub(v[0].shr(10));
}

#[inline(always)]
fn inverse_hadamard_post<L: Lane>(v: &mut [L; 4]) {
    v[1] = v[1].sub(v[2]);
    v[0] = v[0].add(v[3].mul3().add_const(4).shr(3));
    v[3] = v[3].sub(v[1].shr(1));
    v[2] = v[0].sub(v[1]).shr(1).sub(v[2]);
    v.swap(2, 3);
    v[0] = v[0].sub(v[3]);
    v[1] = v[1].add(v[2]);
}

#[inline(always)]
fn inverse_todd_odd_post<L: Lane>(v: &mut [L; 4]) {
    v[3] = v[3].add(v[0]);
    v[2] = v[2].sub(v[1]);
    let first = v[3].shr(1);
    let second = v[2].shr(1);
    v[0] = v[0].sub(first);
    v[1] = v[1].add(second);
    v[0] = v[0].sub(v[1].mul3().add_const(6).shr(3));
    v[1] = v[1].add(v[0].mul3().add_const(2).shr(2));
    v[0] = v[0].sub(v[1].mul3().add_const(4).shr(3));
    v[1] = v[1].sub(second);
    v[0] = v[0].add(first);
    v[2] = v[2].add(v[1]);
    v[3] = v[3].sub(v[0]);
}

/// Applies a scalar operator to one 4-by-4 window at column `x`.
#[inline(always)]
pub(crate) fn checked_window(
    rows: &mut [&mut [i32]; 4],
    x: usize,
    operation: impl Fn(&mut [i32; 16]) -> Result<(), ReconstructionError>,
) -> Result<(), ReconstructionError> {
    let mut values = [0; 16];
    for (row, samples) in rows.iter().enumerate() {
        values[row * 4..row * 4 + 4].copy_from_slice(&samples[x..x + 4]);
    }
    operation(&mut values)?;
    for (row, samples) in rows.iter_mut().enumerate() {
        samples[x..x + 4].copy_from_slice(&values[row * 4..row * 4 + 4]);
    }
    Ok(())
}

/// Splits one four-row band into its rows.
pub(crate) fn band_rows(band: &mut [i32], stride: usize) -> [&mut [i32]; 4] {
    let (first, rest) = band.split_at_mut(stride);
    let (second, rest) = rest.split_at_mut(stride);
    let (third, fourth) = rest.split_at_mut(stride);
    [first, second, third, &mut fourth[..stride]]
}

/// [`filter_band`] where there are no vectors: applies one 4-by-4 operator
/// to the windows `left, left + 4, ...` below `right` of a band's rows one
/// at a time, through the lane kernel on one-sample lanes where a window's
/// inputs are below the kernel's bound, and through the checked oracle
/// otherwise. Grouping them into lanes of emulated vectors would only move
/// their samples through memory, which the target's registers spare.
fn filter_windows<K: BlockKernel>(
    rows: &mut [&mut [i32]; 4],
    left: usize,
    right: usize,
) -> Result<(), ReconstructionError> {
    let mut x = left;
    while x + 4 <= right {
        checked_window(rows, x, apply_block::<K>)?;
        x += 4;
    }
    Ok(())
}

/// Applies `K` to one 4-by-4 block `values`: through the lane kernel on
/// one-sample lanes where its inputs are below the kernel's bound, and
/// through the checked oracle otherwise.
#[inline]
pub(crate) fn apply_block<K: BlockKernel>(
    values: &mut [i32; 16],
) -> Result<(), ReconstructionError> {
    // Each value with its bits inverted when negative is its magnitude,
    // less one for a negative value; their OR is below the power-of-two
    // bound exactly when every magnitude is at most the bound, which the
    // kernels hold (see the bound test). `i32::MIN` inverts to `i32::MAX`.
    let magnitude = values
        .iter()
        .fold(0, |bits, &value| bits | (value ^ (value >> 31)));
    if magnitude.cast_unsigned() < K::BOUND {
        K::lanes(values);
        Ok(())
    } else {
        K::checked(values)
    }
}

/// Applies `K` to the windows `left, left + 4, ...` below `right` in one
/// band: on the vectors of `level`, or, on a target that has none, on
/// one-sample lanes. `level` is the same on every call on such a target,
/// which therefore compiles one of the two.
#[inline]
fn filter_band_at<K: BlockKernel>(
    level: Level,
    band: &mut [i32],
    stride: usize,
    left: usize,
    right: usize,
    used_simd: Option<&SimdReporter>,
) -> Result<(), ReconstructionError> {
    let _ = level;
    #[cfg(feature = "simd")]
    if let Some(result) = crate::simd::filter_band::<K>(band, stride, left, right) {
        if let Some(flag) = used_simd {
            flag.store(true, Ordering::Relaxed);
        }
        return result;
    }
    let _ = used_simd;
    filter_windows::<K>(&mut band_rows(band, stride), left, right)
}

/// Applies `K` to every 4-by-4 block of a strip of whole block rows in place.
///
/// The blocks of a plane are independent, so any run of its block rows is
/// transformed as the plane is, and a plane is the strip of all of them,
/// which `executor` may run in parallel by block row.
pub(crate) fn transform_rows<K: BlockKernel>(
    level: Level,
    samples: &mut [i32],
    width: usize,
    executor: Executor,
    used_simd: Option<&SimdReporter>,
) -> Result<(), ReconstructionError> {
    if width == 0 {
        return Ok(());
    }
    if !samples.len().is_multiple_of(width * 4) {
        return Err(ReconstructionError::InvalidPlaneGeometry(
            "plane height is not a whole number of blocks",
        ));
    }
    try_for_each_band(executor, samples, width * 4, |band| {
        filter_band_at::<K>(level, band, width, 0, width, used_simd)
    })
}

/// Applies `K` to every interior 4-by-4 window of the regions bounded by
/// `columns` in a strip of whole window rows, four sample rows each.
///
/// Region boundaries must be multiples of four. Windows start two samples
/// inside each region and are mutually disjoint, so their order does not
/// affect the result.
pub(crate) fn filter_window_rows<K: BlockKernel>(
    level: Level,
    samples: &mut [i32],
    stride: usize,
    columns: &[usize],
    executor: Executor,
    used_simd: Option<&SimdReporter>,
) -> Result<(), ReconstructionError> {
    try_for_each_band(executor, samples, stride * 4, |band| {
        columns.windows(2).try_for_each(|region| {
            filter_band_at::<K>(level, band, stride, region[0] + 2, region[1] - 2, used_simd)
        })
    })
}
