//! Forward transform and quantization: the exact inverse of [`crate::native::reconstruct`].
//!
//! Every stage undoes the matching reconstruction stage in reverse order, on
//! the same block and tile geometry, so a quantization step of one reproduces
//! the input samples exactly. The plane traversals, overlap window schedules,
//! and low-pass plane layout are reconstruction's own functions run with the
//! forward operators, so both directions share one vector and thread path.
//! This holds for full-resolution components and for the half-width and
//! half-size macroblocks of YUV 4:2:2 and 4:2:0 chroma alike.
//!
//! A component is analyzed as a stream down its plane, [`AnalysisStrip`],
//! which is reconstruction's
//! [`ComponentStrip`](crate::native::reconstruct::ComponentStrip) run backwards
//! through the same strip entries: rows of samples go in, and each
//! macroblock row comes out quantized once no row still to come can change
//! it. The whole plane is the strip given every row at once.

use core::ops::Range;

use crate::math::{
    quantization::Quantizer,
    transform::{forward_chroma_420, forward_chroma_422, forward_core_transform},
};
use crate::types::{BandPresence, OverlapMode, QuantizerSet};

use crate::native::{
    CpuCapabilities,
    executor::Executor,
    reconstruct::{
        ForwardTransform, NOT_BEGUN, PARALLEL_MACROBLOCKS, PARALLEL_SAMPLES, Prefilter,
        QuantizedMacroblock, ReconstructionConfig, ReconstructionError, RowWindow, StripPlan,
        quantize_coefficients, transform_rows,
    },
};

/// Samples across and down one transform block.
const BLOCK_SAMPLES: usize = 4;

/// Transform and quantize one component plane.
///
/// `config` gives the component's macroblock shape exactly as reconstruction
/// takes it: four blocks square at full resolution, two across and four down
/// for YUV 4:2:2 chroma, two square for YUV 4:2:0 chroma. `samples` is the
/// row-major extended plane, a whole number of such macroblocks in each
/// direction, holding signed values after input bias and scaling.
///
/// The result is in raster macroblock order with prediction not yet applied.
/// High-pass element zero of every block is unused and zero, as is every
/// DC/low-pass entry and high-pass block beyond the component's block count.
///
/// This is an [`AnalysisStrip`] given the whole plane at once, which runs
/// each stage over the plane with `cpu`'s vectors and executor. The encoder
/// streams its planes; the whole plane is what the reduced-decode scale
/// probe inverts.
pub(crate) fn analyze_component(
    samples: Vec<i32>,
    config: &ReconstructionConfig,
    quantizers: QuantizerSet,
    bands: BandPresence,
    cpu: CpuCapabilities,
) -> Result<Vec<QuantizedMacroblock>, ReconstructionError> {
    let rows = usize::try_from(config.macroblocks_y)
        .map_err(|_| ReconstructionError::ArithmeticOverflow("macroblock height conversion"))?;
    let mut strip = AnalysisStrip::default();
    strip.begin(config, quantizers, bands, 0, cpu)?;
    let plan = strip.plan.as_ref().ok_or(NOT_BEGUN)?;
    let expected = rows
        .checked_mul(plan.strip.macroblock_height())
        .and_then(|height| height.checked_mul(plan.strip.width()))
        .ok_or(ReconstructionError::ArithmeticOverflow("plane size"))?;
    if samples.len() != expected {
        return Err(ReconstructionError::InvalidPlaneGeometry(
            "sample count differs from the macroblock grid",
        ));
    }
    let mut macroblocks = Vec::with_capacity(rows * plan.strip.macroblocks_x);
    strip.put_back(samples);
    if strip.advance()? != rows {
        return Err(ReconstructionError::InvalidPlaneGeometry(
            "plane not analyzed to its end",
        ));
    }
    strip.quantize_rows(0..rows, &mut macroblocks)?;
    Ok(macroblocks)
}

/// Macroblock rows an [`AnalysisStrip`] under `overlap` keeps below the
/// rows it has ready, at most, once it has taken in whole macroblock rows:
/// one for each level of overlap filtering that reaches across them.
pub(crate) const fn waiting_rows(overlap: OverlapMode) -> usize {
    match overlap {
        OverlapMode::None => 0,
        OverlapMode::One => 1,
        OverlapMode::Two => 2,
    }
}

/// What an [`AnalysisStrip`] runs over: its plane, and how it quantizes.
struct AnalysisPlan {
    strip: StripPlan,
    steps: Steps,
    /// A macroblock with the component's quantizers and bands, and no
    /// coefficients.
    template: QuantizedMacroblock,
    /// Where each stage runs the rows it is given.
    executor: Executor,
}

/// One component analyzed down its plane, a few rows at a time:
/// reconstruction's [`ComponentStrip`](crate::native::reconstruct::ComponentStrip)
/// run backwards, through the same strip entries.
///
/// Sample rows are taken in at the bottom. The overlap prefilter of the
/// samples runs every window wholly within the rows taken in and leaves the
/// rows above its last window final ([`StripPlan::filter_samples`]). A
/// macroblock row wholly above them is transformed, which waits for two
/// sample rows of the row below. Under second-level overlap the block DC
/// coefficients of each transformed row join a plane of them, which the
/// prefilter of the low-pass level runs down in the same way
/// ([`StripPlan::filter_low`]), so that a row waits for the row below it to
/// be transformed. A macroblock row whose block DCs are final is ready: the
/// caller quantizes it and then releases it.
///
/// Every window and block is run once, when the rows it reads have arrived,
/// and a strip holds only the rows taken in that are not yet released: a
/// macroblock row and four sample rows more, at most, than the caller lets
/// build up before it quantizes what is ready. Rows are counted from the top
/// of the plane, macroblock rows going out and sample rows coming in.
#[derive(Default)]
pub(crate) struct AnalysisStrip {
    plan: Option<AnalysisPlan>,
    /// Samples taken in: prefiltered, and then transformed, in place.
    samples: RowWindow,
    /// Sample rows above this are as the overlap prefilter leaves them.
    prefiltered: usize,
    /// Macroblock rows whose blocks have been transformed.
    transformed: usize,
    /// Under second-level overlap, the block DC coefficients of the
    /// macroblock rows transformed and not yet released.
    low: RowWindow,
    /// Rows of `low` above this are as the low-pass-level prefilter leaves
    /// them.
    low_finished: usize,
}

impl AnalysisStrip {
    /// Begins a strip at the top of the plane `config` describes, which
    /// quantizes with the decoder's steps `quantizers` and
    /// zeroes the bands `bands` leaves out. Storage is retained from the
    /// last strip.
    ///
    /// `rows` is the most macroblock rows the caller takes in at a time.
    /// Between them a strip that quantizes what is ready keeps at most the
    /// rows its filters wait on, a macroblock row for each overlap level,
    /// so storage for both is made once, and does not grow and move as rows
    /// arrive. Each stage runs the rows it is given on `cpu`'s vectors and
    /// through its executor.
    pub(crate) fn begin(
        &mut self,
        config: &ReconstructionConfig,
        quantizers: QuantizerSet,
        bands: BandPresence,
        rows: usize,
        cpu: CpuCapabilities,
    ) -> Result<(), ReconstructionError> {
        let strip = StripPlan::new(config, Some(cpu))?;
        let steps = Steps::new(quantizers, config.scale_after_first_transform, cpu)?;
        let height = strip.macroblock_height();
        let waiting = waiting_rows(config.overlap);
        self.samples.begin(strip.width(), 0, waiting * height);
        if rows > 0 {
            self.samples.reserve_rows((rows + waiting) * height);
        }
        self.prefiltered = 0;
        self.transformed = 0;
        self.low.begin(strip.low_width(), 0, 4 * strip.block_rows);
        self.low_finished = 0;
        self.plan = Some(AnalysisPlan {
            strip,
            steps,
            template: QuantizedMacroblock {
                dc_low_pass: [0; 16],
                high_pass: [0; 256],
                quantizers,
                bands,
            },
            executor: cpu.executor(),
        });
        Ok(())
    }

    /// Gives back the storage [`Self::take_storage`] took, every whole row
    /// of which the strip now holds: the rows it held, then those the
    /// caller wrote below them.
    pub(crate) fn put_back(&mut self, samples: Vec<i32>) {
        self.samples.put_back(samples);
    }

    /// Runs every stage as far as the rows taken in allow, and returns how
    /// many macroblock rows from the top of the plane are ready to quantize.
    ///
    /// At the bottom of the plane and of a hard tile every window ends, so
    /// a strip that has taken in the plane's last row has every row ready.
    pub(crate) fn advance(&mut self) -> Result<usize, ReconstructionError> {
        let Self {
            plan,
            samples,
            prefiltered,
            transformed,
            low,
            low_finished,
        } = self;
        let AnalysisPlan {
            strip, executor, ..
        } = plan.as_ref().ok_or(NOT_BEGUN)?;
        let (overlap, executor) = (strip.config.overlap, *executor);
        let height = strip.macroblock_height();
        let end = samples.end();
        if overlap == OverlapMode::None {
            *prefiltered = end;
        } else if end > *prefiltered {
            let held = *prefiltered..end;
            let rows = samples.rows_mut(held.clone());
            *prefiltered = strip.filter_samples::<Prefilter>(rows, held, executor, None)?;
        }
        let transformable = *prefiltered / height;
        if transformable > *transformed {
            let rows = *transformed * height..transformable * height;
            let width = strip.width();
            transform_rows::<ForwardTransform>(
                strip.level,
                samples.rows_mut(rows.clone()),
                width,
                executor,
                None,
            )?;
            if overlap == OverlapMode::Two {
                let dcs = low.append((transformable - *transformed) * strip.block_rows);
                // The DC coefficient of each block is the first sample of
                // the first of its rows.
                let block_rows = samples.rows(rows).chunks_exact(width * BLOCK_SAMPLES);
                for (row, block_row) in dcs.chunks_exact_mut(strip.low_width()).zip(block_rows) {
                    for (dc, &value) in row.iter_mut().zip(block_row.iter().step_by(BLOCK_SAMPLES))
                    {
                        *dc = value;
                    }
                }
            }
            *transformed = transformable;
        }
        let low_end = *transformed * strip.block_rows;
        if overlap != OverlapMode::Two {
            *low_finished = low_end;
        } else if low_end > *low_finished {
            let held = *low_finished..low_end;
            let rows = low.rows_mut(held.clone());
            *low_finished = strip.filter_low::<Prefilter>(rows, held, executor, None)?;
        }
        Ok(*low_finished / strip.block_rows)
    }

    /// Quantizes the macroblock rows `rows` of the plane, which must be
    /// ready and not released, and appends their macroblocks to `output`
    /// in raster order.
    pub(crate) fn quantize_rows(
        &self,
        rows: Range<usize>,
        output: &mut Vec<QuantizedMacroblock>,
    ) -> Result<(), ReconstructionError> {
        let plan = self.plan.as_ref().ok_or(NOT_BEGUN)?;
        let strip = &plan.strip;
        let (height, block_rows) = (strip.macroblock_height(), strip.block_rows);
        if rows.start > rows.end
            || rows.start * height < self.samples.held().start
            || rows.end * block_rows > self.low_finished
        {
            return Err(ReconstructionError::InvalidPlaneGeometry(
                "macroblock rows that are not ready",
            ));
        }
        if rows.is_empty() {
            return Ok(());
        }
        let samples = self.samples.rows(rows.start * height..rows.end * height);
        let low = (strip.config.overlap == OverlapMode::Two).then(|| {
            self.low
                .rows(rows.start * block_rows..rows.end * block_rows)
        });
        let first = output.len();
        let rows = Gathered {
            samples,
            low,
            count: rows.len(),
        };
        gather_macroblocks(&rows, plan, output);
        let (steps, bands) = (&plan.steps, plan.template.bands);
        let second_level = |macroblock: &mut QuantizedMacroblock| {
            forward_first_level(&mut macroblock.dc_low_pass, strip)?;
            steps.quantize(macroblock, bands);
            Ok(())
        };
        let quantized = &mut output[first..];
        plan.executor
            .if_worth(quantized.len() >= PARALLEL_MACROBLOCKS)
            .try_for_each(quantized, |_, macroblock| second_level(macroblock))
    }
}

/// Transformed macroblock rows of a strip, as [`gather_macroblocks`] reads
/// them.
struct Gathered<'a> {
    /// The transformed samples of the rows.
    samples: &'a [i32],
    /// The block DC coefficients of the rows after the low-pass-level
    /// prefilter, under second-level overlap.
    low: Option<&'a [i32]>,
    /// Macroblock rows.
    count: usize,
}

/// Collects transformed macroblock rows into raster-ordered macroblocks
/// appended to `output`, each block's DC with its other coefficients or,
/// where the low-pass level is filtered, as that filter leaves it.
///
/// Each macroblock is made where it is filled, so on a large band the
/// macroblocks, which are larger than the samples they come from, are
/// written once and by every thread rather than cleared by one first.
fn gather_macroblocks(
    rows: &Gathered<'_>,
    plan: &AnalysisPlan,
    output: &mut Vec<QuantizedMacroblock>,
) {
    let strip = &plan.strip;
    let row_samples = strip.width() * strip.macroblock_height();
    let (block_columns, block_rows) = (strip.block_columns, strip.block_rows);
    let low_width = strip.low_width();
    let gather = |index: usize| {
        let row = index / strip.macroblocks_x;
        let column = index % strip.macroblocks_x;
        let mut macroblock = plan.template.clone();
        gather_blocks(
            &rows.samples[row * row_samples..(row + 1) * row_samples],
            strip,
            column * block_columns * BLOCK_SAMPLES,
            &mut macroblock,
        );
        if let Some(low) = rows.low {
            let low = &low[row * block_rows * low_width..];
            for (block_row, dcs) in macroblock.dc_low_pass[..block_columns * block_rows]
                .chunks_exact_mut(block_columns)
                .enumerate()
            {
                let start = block_row * low_width + column * block_columns;
                dcs.copy_from_slice(&low[start..start + block_columns]);
            }
        }
        macroblock
    };
    plan.executor
        .if_worth(rows.samples.len() >= PARALLEL_SAMPLES)
        .extend_with(
            output,
            strip.macroblocks_x * rows.count,
            strip.macroblocks_x,
            gather,
        );
}

/// Splits the transformed blocks of one macroblock: each block's DC into the
/// low-pass array and its other fifteen coefficients into high-pass. This is
/// the block placement of reconstruction's second level, reversed; blocks the
/// component's macroblock does not have are left untouched.
fn gather_blocks(
    band: &[i32],
    strip: &StripPlan,
    origin_x: usize,
    macroblock: &mut QuantizedMacroblock,
) {
    let width = strip.width();
    for block in 0..strip.block_columns * strip.block_rows {
        let x = origin_x + block % strip.block_columns * BLOCK_SAMPLES;
        let y = block / strip.block_columns * BLOCK_SAMPLES;
        let coefficients = &mut macroblock.high_pass[block * 16..block * 16 + 16];
        for row in 0..BLOCK_SAMPLES {
            let start = (y + row) * width + x;
            coefficients[row * BLOCK_SAMPLES..(row + 1) * BLOCK_SAMPLES]
                .copy_from_slice(&band[start..start + BLOCK_SAMPLES]);
        }
        macroblock.dc_low_pass[block] = coefficients[0];
        coefficients[0] = 0;
    }
}

/// Transforms the block DCs of one macroblock into its DC and low-pass
/// coefficients with the operator reconstruction inverts for the same shape.
fn forward_first_level(low: &mut [i32; 16], strip: &StripPlan) -> Result<(), ReconstructionError> {
    match (strip.block_columns, strip.block_rows) {
        (4, 4) => forward_core_transform(low)
            .map_err(|_| ReconstructionError::ArithmeticOverflow("forward core transform")),
        (2, 4) => {
            let mut samples = [0; 8];
            samples.copy_from_slice(&low[..8]);
            forward_chroma_422(&mut samples).map_err(|_| {
                ReconstructionError::ArithmeticOverflow("YUV422 first forward transform")
            })?;
            low[..8].copy_from_slice(&samples);
            Ok(())
        }
        (2, 2) => {
            let mut samples = [0; 4];
            samples.copy_from_slice(&low[..4]);
            forward_chroma_420(&mut samples).map_err(|_| {
                ReconstructionError::ArithmeticOverflow("YUV420 first forward transform")
            })?;
            low[..4].copy_from_slice(&samples);
            Ok(())
        }
        _ => Err(ReconstructionError::InvalidPlaneGeometry(
            "unsupported first-level transform shape",
        )),
    }
}

/// The quantizer of one band with the rounding offset the band uses.
#[derive(Clone, Copy)]
struct BandQuantizer {
    quantizer: Quantizer,
    /// Added to a magnitude before the division.
    offset: u32,
}

impl BandQuantizer {
    const fn new(quantizer: Quantizer, offset: u32) -> Self {
        Self { quantizer, offset }
    }

    /// Quantizes every coefficient in place, on `vectors` where it can.
    ///
    /// A step of one divides nothing, so a lossless band is left as it is
    /// without a division for each of its coefficients.
    #[inline]
    fn quantize_all(self, vectors: Option<()>, coefficients: &mut [i32]) {
        if self.quantizer.step() != 1 {
            quantize_coefficients(vectors, self.quantizer, self.offset, coefficients);
        }
    }
}

/// The quantizer of each band.
struct Steps {
    dc: BandQuantizer,
    low_pass: BandQuantizer,
    high_pass: BandQuantizer,
    /// The vector set the bands are quantized on, where there is one.
    vectors: Option<()>,
}

impl Steps {
    /// Resolve the divisors for the decoder's `quantizers`.
    ///
    /// When reconstruction doubles the result of its DC/low-pass transform,
    /// those two bands are divided by twice their step instead: the decoder
    /// then recovers the same magnitude, and no value is halved and rounded
    /// before the transform that follows. The bands are quantized on the
    /// vectors of `cpu`, where it has them.
    fn new(
        quantizers: QuantizerSet,
        doubled_after_transform: bool,
        _cpu: CpuCapabilities,
    ) -> Result<Self, ReconstructionError> {
        let low_band = |step: u32, band: &'static str| {
            let divisor = if doubled_after_transform {
                step.checked_mul(2)
                    .ok_or(ReconstructionError::ArithmeticOverflow("quantizer scaling"))?
            } else {
                step
            };
            let quantizer =
                Quantizer::new(divisor).ok_or(ReconstructionError::ZeroQuantizer(band))?;
            // DC and low-pass round to nearest.
            Ok(BandQuantizer::new(quantizer, divisor / 2))
        };
        let high_pass = Quantizer::new(quantizers.high_pass)
            .ok_or(ReconstructionError::ZeroQuantizer("high-pass"))?;
        Ok(Self {
            dc: low_band(quantizers.dc, "DC")?,
            low_pass: low_band(quantizers.low_pass, "low-pass")?,
            // High-pass uses a 3/8 offset: its coefficients cluster near
            // zero, so a wider zero bin costs little distortion and saves
            // the bits of many isolated ones.
            high_pass: BandQuantizer::new(high_pass, quantizers.high_pass / 8 * 3),
            vectors: None,
        })
    }

    /// Quantizes in place and zeroes the bands the codestream will not carry.
    fn quantize(&self, macroblock: &mut QuantizedMacroblock, bands: BandPresence) {
        let (dc, low) = macroblock.dc_low_pass.split_at_mut(1);
        self.dc.quantize_all(self.vectors, dc);
        if bands.has_low_pass() {
            self.low_pass.quantize_all(self.vectors, low);
        } else {
            low.fill(0);
        }
        if bands.has_high_pass() {
            // Element zero of each block is not a high-pass coefficient and
            // is already zero.
            self.high_pass
                .quantize_all(self.vectors, &mut macroblock.high_pass);
        } else {
            macroblock.high_pass.fill(0);
        }
    }
}
