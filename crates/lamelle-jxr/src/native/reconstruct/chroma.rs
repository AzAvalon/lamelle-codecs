//! Full-resolution chroma reconstruction for T.832 4:2:0 and 4:2:2 planes,
//! and the subsampling an encoder forms those planes with, both as streams
//! of rows.

use crate::math::sampling::{
    ChromaCentering, short_samples, upsample_chroma_pair, upsample_short_pair,
};
use crate::types::ChromaSampling;

use core::ops::Range;

use crate::native::ImagePlaneHeader;

use super::{
    PlanarSamples, ReconstructionError,
    strip::{ComponentStrip, RowWindow},
};

/// Geometry and parsed chroma-grid positioning for one reconstruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChromaReconstructionConfig {
    /// Coded chroma subsampling mode.
    pub sampling: ChromaSampling,
    /// Full-resolution luma width in samples, including coded margins.
    pub full_width: u32,
    /// Full-resolution luma height in samples, including coded margins.
    pub full_height: u32,
    /// Horizontal quarter-sample chroma-grid offset.
    pub centering_x: u8,
    /// Vertical quarter-sample chroma-grid offset.
    pub centering_y: u8,
}

impl ChromaReconstructionConfig {
    /// Build reconstruction geometry directly from a parsed image-plane header.
    pub fn from_header(
        header: &ImagePlaneHeader,
        full_width: u32,
        full_height: u32,
    ) -> Result<Self, ReconstructionError> {
        let sampling = match header.internal_color_format {
            1 => ChromaSampling::Cs420,
            2 => ChromaSampling::Cs422,
            _ => {
                return Err(ReconstructionError::Unsupported(
                    "chroma reconstruction requires YUV420 or YUV422",
                ));
            }
        };
        Ok(Self {
            sampling,
            full_width,
            full_height,
            centering_x: header.chroma_centering_x,
            centering_y: header.chroma_centering_y,
        })
    }
}

/// Reconstruct U and V to full resolution using the T.832 example filter.
///
/// The returned planes are YUV444 geometry and can be passed directly to the
/// output formatter together with a full-resolution luma plane.
pub fn reconstruct_chroma_444(
    u: &PlanarSamples,
    v: &PlanarSamples,
    config: ChromaReconstructionConfig,
) -> Result<[PlanarSamples; 2], ReconstructionError> {
    validate_matching_chroma(u, v)?;
    Ok([reconstruct_plane(u, config)?, reconstruct_plane(v, config)?])
}

/// One chroma plane at full resolution: the [`ChromaStrip`] of the whole
/// plane, every row of which is finished.
fn reconstruct_plane(
    input: &PlanarSamples,
    config: ChromaReconstructionConfig,
) -> Result<PlanarSamples, ReconstructionError> {
    validate_plane(input)?;
    let width = usize::try_from(input.width)
        .map_err(|_| ReconstructionError::ArithmeticOverflow("chroma width conversion"))?;
    let height = usize::try_from(input.height)
        .map_err(|_| ReconstructionError::ArithmeticOverflow("chroma height conversion"))?;
    let mut strip = ChromaStrip::default();
    // The strip checks the centering codes and the sampling.
    strip.begin(config, [width, height], 0, 0)?;
    let rows: u32 = if config.sampling == ChromaSampling::Cs420 {
        2
    } else {
        1
    };
    validate_geometry(
        input,
        config.full_width,
        config.full_height,
        true,
        rows == 2,
    )?;
    strip.reserve_rows(height * rows as usize);
    strip.advance(&mut WholePlane {
        samples: &input.samples,
        width,
        height,
    })?;
    Ok(PlanarSamples {
        origin_x: input
            .origin_x
            .checked_mul(2)
            .ok_or(ReconstructionError::ArithmeticOverflow(
                "upsampled x origin",
            ))?,
        origin_y: input.origin_y.checked_mul(rows).ok_or(
            ReconstructionError::ArithmeticOverflow("upsampled y origin"),
        )?,
        width: config.full_width,
        height: config.full_height,
        samples: strip.window.take(),
    })
}

/// The rows of a chroma plane a [`ChromaStrip`] interpolates.
pub(crate) trait ChromaRows {
    /// Samples across the plane.
    fn width(&self) -> usize;
    /// Rows from the top of the plane that are finished.
    fn finished(&self) -> usize;
    /// The rows `rows`, which must be finished and held.
    fn rows(&self, rows: Range<usize>) -> &[i32];
    /// Lets go of the finished rows above `row`.
    fn release(&mut self, row: usize);
}

impl ChromaRows for ComponentStrip {
    fn width(&self) -> usize {
        Self::width(self)
    }

    fn finished(&self) -> usize {
        Self::finished(self)
    }

    fn rows(&self, rows: Range<usize>) -> &[i32] {
        Self::rows(self, rows)
    }

    fn release(&mut self, row: usize) {
        Self::release(self, row);
    }
}

/// A whole chroma plane, every row of it finished and held.
struct WholePlane<'a> {
    samples: &'a [i32],
    width: usize,
    height: usize,
}

impl ChromaRows for WholePlane<'_> {
    fn width(&self) -> usize {
        self.width
    }

    fn finished(&self) -> usize {
        self.height
    }

    fn rows(&self, rows: Range<usize>) -> &[i32] {
        &self.samples[rows.start * self.width..rows.end * self.width]
    }

    fn release(&mut self, _: usize) {}
}

/// Interpolates one chroma row to `output`, twice as wide. The row's end
/// samples stand in for the neighbours beyond them.
fn widen_row(row: &[i32], centering: ChromaCentering, output: &mut [i32]) {
    let pairs = output.as_chunks_mut::<2>().0;
    debug_assert_eq!(pairs.len(), row.len());
    let Some(last) = row.len().min(pairs.len()).checked_sub(1) else {
        return;
    };
    pairs[0] = upsample_chroma_pair(row[0], row[0], row[1.min(last)], centering);
    // Between the ends every sample has both neighbours, and the loop is
    // one the compiler writes with vectors.
    if last >= 2 {
        let middle = pairs[1..last].iter_mut();
        let sources = row[..last - 1]
            .iter()
            .zip(&row[1..last])
            .zip(&row[2..=last]);
        if short_samples(row) {
            let weights = centering.coefficients();
            for (pair, ((&previous, &current), &next)) in middle.zip(sources) {
                *pair = upsample_short_pair(previous, current, next, weights);
            }
        } else {
            for (pair, ((&previous, &current), &next)) in middle.zip(sources) {
                *pair = upsample_chroma_pair(previous, current, next, centering);
            }
        }
    }
    if last > 0 {
        pairs[last] = upsample_chroma_pair(row[last - 1], row[last], row[last], centering);
    }
}

/// Interpolates the chroma row `current` to the two rows `even` and `odd`
/// that take its place, from the rows above and below it.
fn double_row(
    [previous, current, next]: [&[i32]; 3],
    centering: ChromaCentering,
    even: &mut [i32],
    odd: &mut [i32],
) {
    let outputs = even.iter_mut().zip(odd);
    let sources = previous.iter().zip(current).zip(next);
    if short_samples(previous) && short_samples(current) && short_samples(next) {
        let weights = centering.coefficients();
        for ((even, odd), ((&previous, &current), &next)) in outputs.zip(sources) {
            [*even, *odd] = upsample_short_pair(previous, current, next, weights);
        }
    } else {
        for ((even, odd), ((&previous, &current), &next)) in outputs.zip(sources) {
            [*even, *odd] = upsample_chroma_pair(previous, current, next, centering);
        }
    }
}

/// One chroma component interpolated to full resolution as its rows are
/// finished: [`reconstruct_chroma_444`] as a stream.
///
/// Rows are counted from the top of the plane the component's strip runs
/// down. A 4:2:0 row is interpolated from the rows above and below it, so
/// it waits for the row below to be finished, and the row above is held
/// back from release until then. At the top and bottom of the plane the
/// end row stands in for the missing neighbour, as it does plane-wide.
#[derive(Debug, Default)]
pub(crate) struct ChromaStrip {
    /// Full-resolution rows not yet released.
    window: RowWindow,
    /// A 4:2:0 row doubled vertically, before it is widened.
    doubled: Vec<i32>,
    geometry: Option<ChromaStripGeometry>,
    /// Chroma rows interpolated.
    interpolated: usize,
}

#[derive(Debug, Clone, Copy)]
struct ChromaStripGeometry {
    centering_x: ChromaCentering,
    /// Vertical centering of 4:2:0, or `None` for 4:2:2.
    centering_y: Option<ChromaCentering>,
    /// Rows of the chroma plane.
    height: usize,
}

impl ChromaStrip {
    /// Begins at chroma row `first_row` of a chroma plane `width` samples
    /// wide and `height` rows tall, interpolated as `config` says.
    pub(crate) fn begin(
        &mut self,
        config: ChromaReconstructionConfig,
        [width, height]: [usize; 2],
        first_row: usize,
        slack: usize,
    ) -> Result<(), ReconstructionError> {
        let centering_x = centering(config.centering_x, "horizontal chroma centering")?;
        let centering_y = match config.sampling {
            ChromaSampling::Cs422 => None,
            ChromaSampling::Cs420 => {
                Some(centering(config.centering_y, "vertical chroma centering")?)
            }
            ChromaSampling::Cs444 => {
                return Err(ReconstructionError::Unsupported(
                    "YUV444 chroma does not require upsampling",
                ));
            }
        };
        self.geometry = Some(ChromaStripGeometry {
            centering_x,
            centering_y,
            height,
        });
        let rows = if centering_y.is_some() { 2 } else { 1 };
        self.window.begin(width * 2, first_row * rows, slack);
        self.doubled.clear();
        self.doubled.resize(width * 2, 0);
        self.interpolated = first_row;
        Ok(())
    }

    /// Interpolates every chroma row of `source` that is finished and, for
    /// 4:2:0, has a finished row below it or is the last of the plane.
    /// Rows of `source` that no later row needs are released.
    pub(crate) fn advance(
        &mut self,
        source: &mut impl ChromaRows,
    ) -> Result<(), ReconstructionError> {
        let Some(geometry) = self.geometry else {
            return Err(ReconstructionError::InvalidPlaneGeometry(
                "chroma strip has no plane",
            ));
        };
        let width = source.width();
        let finished = source.finished().min(geometry.height);
        let Some(centering_y) = geometry.centering_y else {
            for row in self.interpolated..finished {
                let output = self.window.append(1);
                widen_row(source.rows(row..row + 1), geometry.centering_x, output);
            }
            self.interpolated = self.interpolated.max(finished);
            source.release(self.interpolated);
            return Ok(());
        };
        while self.interpolated < finished
            && (self.interpolated + 1 < finished || self.interpolated + 1 == geometry.height)
        {
            let row = self.interpolated;
            let above = row.saturating_sub(1);
            let below = (row + 1).min(geometry.height - 1);
            let line = |row: usize| source.rows(row..row + 1);
            let (even, odd) = self.doubled.split_at_mut(width);
            double_row(
                [line(above), line(row), line(below)],
                centering_y,
                even,
                odd,
            );
            let output = self.window.append(2);
            let (first, second) = output.split_at_mut(width * 2);
            widen_row(even, geometry.centering_x, first);
            widen_row(odd, geometry.centering_x, second);
            self.interpolated += 1;
        }
        source.release(self.interpolated.saturating_sub(1));
        Ok(())
    }

    /// Makes room for `rows` full-resolution rows, so that taking them in
    /// does not move those already held.
    fn reserve_rows(&mut self, rows: usize) {
        self.window.reserve_rows(rows);
    }

    /// Full-resolution rows from the top of the plane that are finished.
    pub(crate) const fn finished(&self) -> usize {
        self.window.end()
    }

    /// Samples across the full-resolution plane.
    pub(crate) const fn width(&self) -> usize {
        self.window.width()
    }

    /// The full-resolution rows `rows`, which must be finished and held.
    pub(crate) fn rows(&self, rows: Range<usize>) -> &[i32] {
        self.window.rows(rows)
    }

    /// Lets go of the full-resolution rows above `row`.
    pub(crate) fn release(&mut self, row: usize) {
        self.window.discard_before(row);
    }
}

fn validate_matching_chroma(
    u: &PlanarSamples,
    v: &PlanarSamples,
) -> Result<(), ReconstructionError> {
    if u.width != v.width
        || u.height != v.height
        || u.origin_x != v.origin_x
        || u.origin_y != v.origin_y
    {
        return Err(ReconstructionError::InvalidPlaneGeometry(
            "U and V dimensions differ",
        ));
    }
    Ok(())
}

fn validate_plane(plane: &PlanarSamples) -> Result<(), ReconstructionError> {
    if plane.width == 0 || plane.height == 0 {
        return Err(ReconstructionError::InvalidPlaneGeometry(
            "chroma plane is empty",
        ));
    }
    let expected = usize::try_from(plane.width)
        .ok()
        .and_then(|width| {
            usize::try_from(plane.height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .ok_or(ReconstructionError::ArithmeticOverflow(
            "chroma plane extent",
        ))?;
    if plane.samples.len() < expected {
        return Err(ReconstructionError::BufferTooSmall {
            required: expected,
            available: plane.samples.len(),
        });
    }
    if plane.samples.len() > expected {
        return Err(ReconstructionError::InvalidPlaneGeometry(
            "chroma plane has trailing samples",
        ));
    }
    Ok(())
}

fn validate_geometry(
    input: &PlanarSamples,
    full_width: u32,
    full_height: u32,
    double_width: bool,
    double_height: bool,
) -> Result<(), ReconstructionError> {
    let width_factor = if double_width { 2 } else { 1 };
    let height_factor = if double_height { 2 } else { 1 };
    let expected_width = input
        .width
        .checked_mul(width_factor)
        .ok_or(ReconstructionError::ArithmeticOverflow("full chroma width"))?;
    let expected_height =
        input
            .height
            .checked_mul(height_factor)
            .ok_or(ReconstructionError::ArithmeticOverflow(
                "full chroma height",
            ))?;
    if expected_width != full_width || expected_height != full_height {
        return Err(ReconstructionError::InvalidPlaneGeometry(
            "subsampled chroma dimensions do not match luma geometry",
        ));
    }
    Ok(())
}

fn centering(value: u8, operation: &'static str) -> Result<ChromaCentering, ReconstructionError> {
    ChromaCentering::new(value).ok_or(ReconstructionError::Unsupported(operation))
}

#[cfg(test)]
mod tests {
    use crate::types::ChromaSampling;

    use super::{ChromaReconstructionConfig, PlanarSamples, reconstruct_chroma_444};

    fn plane(width: u32, height: u32, samples: &[i32]) -> PlanarSamples {
        PlanarSamples {
            origin_x: 0,
            origin_y: 0,
            width,
            height,
            samples: samples.to_vec(),
        }
    }

    #[test]
    fn reconstructs_422_horizontally_with_clamped_edges() {
        let input = plane(2, 1, &[8, 16]);
        let [u, v] = reconstruct_chroma_444(
            &input,
            &input,
            ChromaReconstructionConfig {
                sampling: ChromaSampling::Cs422,
                full_width: 4,
                full_height: 1,
                centering_x: 0,
                centering_y: 0,
            },
        )
        .unwrap();
        assert_eq!(u.samples, [8, 12, 16, 16]);
        assert_eq!(v, u);
    }

    #[test]
    fn reconstructs_420_vertically_then_horizontally() {
        let input = plane(1, 2, &[0, 16]);
        let [u, _] = reconstruct_chroma_444(
            &input,
            &input,
            ChromaReconstructionConfig {
                sampling: ChromaSampling::Cs420,
                full_width: 2,
                full_height: 4,
                centering_x: 0,
                centering_y: 0,
            },
        )
        .unwrap();
        assert_eq!(u.samples, [0, 0, 8, 8, 16, 16, 16, 16]);
    }

    #[test]
    fn rejects_unknown_centering_and_mismatched_geometry() {
        let input = plane(1, 1, &[0]);
        let mut config = ChromaReconstructionConfig {
            sampling: ChromaSampling::Cs422,
            full_width: 2,
            full_height: 1,
            centering_x: 7,
            centering_y: 0,
        };
        assert!(reconstruct_chroma_444(&input, &input, config).is_err());
        config.centering_x = 0;
        config.full_width = 3;
        assert!(reconstruct_chroma_444(&input, &input, config).is_err());
    }
}
