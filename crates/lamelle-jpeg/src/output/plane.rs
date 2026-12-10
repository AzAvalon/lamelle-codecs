//! The rows of samples of one component, and their upsampling (jdsample.c).

use crate::coefficients::block::{Block, Zigzag};
use crate::idct::inverse_transform;
#[cfg(feature = "simd")]
use crate::simd;
use crate::slices::fill_up;
use crate::{Error, Result};

/// Rows are padded to whole groups of this many samples, for the vector kernels.
pub(super) const JPEG_PIXEL_GROUP: usize = 32;
/// The bytes that a kernel may touch past what it needs of a row.
pub(super) const JPEG_ROW_SLACK: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Upsampling {
    Repeat {
        h: usize,
        v: usize,
    },
    /// libjpeg's "fancy upsampling": a sample becomes 2 by 1, 1 by 2 or 2 by 2, blended with its nearest neighbors.
    BlendH2V1,
    BlendH1V2,
    BlendH2V2,
}

impl Default for Upsampling {
    fn default() -> Self {
        Self::Repeat { h: 1, v: 1 }
    }
}

/// Room for a copy of the first sample of a row.
pub(super) const LEFT_MARGIN: usize = 16;

/// The rows of a component that wait for color conversion.
#[derive(Default)]
pub(crate) struct Plane {
    /// How many samples wide and high a block is.
    pub(super) block_size: usize,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) upsampling: Upsampling,
    pub(super) stride: usize,
    /// Rows in a strip, which is a row of MCUs.
    pub(super) strip_height: usize,
    /// The row above `top`, then `top` and those below.
    pub(super) samples: Vec<u8>,
    pub(super) top: usize,
    pub(super) upsampled: Vec<u8>,
}

impl Plane {
    /// For several strips at once.
    pub(crate) fn make_room(&mut self, strips: usize) -> Result<()> {
        let len = (1 + strips * self.strip_height) * self.stride;
        fill_up(&mut self.samples, len, 0)
    }

    /// Where row `y` starts in `samples`.
    fn offset(&self, y: usize) -> usize {
        (y + 1 - self.top) * self.stride + LEFT_MARGIN
    }

    /// From the start of row `y` to the end of the last row.
    pub(crate) fn rows_from_mut(&mut self, y: usize) -> &mut [u8] {
        let start = self.offset(y);
        self.samples.get_mut(start..).unwrap_or_default()
    }

    /// Transforms `blocks`, the first of which is at `x` and `y`, counted in blocks.
    pub(crate) fn put(
        &mut self,
        blocks: &[Block],
        quant: &Block,
        x: usize,
        y: usize,
    ) -> Result<()> {
        let (size, stride) = (self.block_size, self.stride);
        let out = self.rows_from_mut(y * size).get_mut(x * size..);
        let out = out.unwrap_or_default();
        if size > 1 {
            inverse_transform(blocks, quant, size, out, stride)?;
            return Ok(());
        }
        #[cfg(feature = "fuzzing")]
        crate::fuzzing::record_coefficients(blocks, quant);
        let out = out.get_mut(..blocks.len()).ok_or(Error::Internal)?;
        for (sample, block) in out.iter_mut().zip(blocks) {
            let mean = (i32::from(block.dc()) * i32::from(quant.dc()) + 4) >> 3;
            *sample = (mean + 128).clamp(0, 255) as u8;
        }
        Ok(())
    }

    /// From `before` samples left of row `y` to the end of the last row.
    fn row(&self, y: usize, before: usize) -> &[u8] {
        let row = self.samples.get(self.offset(y) - before..);
        row.unwrap_or_default()
    }

    /// For 2x vertical upsampling: the two rows around row `y` of the image, the nearer first.
    fn nearest_rows(&self, y: usize, before: usize) -> [&[u8]; 2] {
        let far = match y % 2 {
            0 => (y / 2).saturating_sub(1),
            _ => (y / 2 + 1).min(self.height - 1),
        };
        [self.row(y / 2, before), self.row(far, before)]
    }

    /// Repeats the first and last sample of each row, for blending.
    pub(super) fn fill_margins(&mut self) {
        if !matches!(
            self.upsampling,
            Upsampling::BlendH2V1 | Upsampling::BlendH2V2
        ) {
            return;
        }
        for row in self.samples.chunks_exact_mut(self.stride) {
            let row = row.get_mut(LEFT_MARGIN - 1..LEFT_MARGIN + self.width + 1);
            if let Some([before, first, .., last, after]) = row {
                (*before, *after) = (*first, *last);
            }
        }
    }

    pub(super) fn advance(&mut self, keep_last_row: bool) {
        if keep_last_row {
            let start = self.strip_height * self.stride;
            self.samples.copy_within(start..start + self.stride, 0);
        }
        self.top += self.strip_height;
    }

    /// For the fused upsampling and colour kernels: the chroma rows of pixel row `y`, starting one
    /// sample early (margins filled), and whether they blend two rows (2 by 2) or one (2 by 1).
    #[cfg(feature = "simd")]
    pub(super) fn chroma_rows(&self, y: usize) -> Option<([&[u8]; 2], bool)> {
        match self.upsampling {
            Upsampling::BlendH2V2 => Some((self.nearest_rows(y, 1), true)),
            Upsampling::BlendH2V1 => {
                let row = self.row(y, 1);
                Some(([row, row], false))
            }
            _ => None,
        }
    }

    /// One sample for each pixel of row `y` of the image.
    #[inline(always)]
    pub(super) fn full_row(&mut self, y: usize) -> &[u8] {
        match self.upsampling {
            Upsampling::Repeat { h: 1, v: 1 } => self.row(y, 0),
            Upsampling::Repeat { h: 1, v } => self.row(y / v, 0),
            _ => self.upsample(y),
        }
    }

    fn upsample(&mut self, y: usize) -> &[u8] {
        fn repeat<const N: usize>(out: &mut [u8], row: &[u8]) {
            for (out, &sample) in out.as_chunks_mut::<N>().0.iter_mut().zip(row) {
                *out = [sample; N];
            }
        }
        /// `sums` yields each sample, weighted vertically, between its left and right neighbors.
        fn blend_across<const SHIFT: u32>(
            out: &mut [u8],
            [left_bias, right_bias]: [u16; 2],
            sums: impl Iterator<Item = [u16; 3]>,
        ) {
            for (out, [left, this, right]) in out.as_chunks_mut().0.iter_mut().zip(sums) {
                *out = [
                    ((3 * this + left + left_bias) >> SHIFT) as u8,
                    ((3 * this + right + right_bias) >> SHIFT) as u8,
                ];
            }
        }
        /// Unlike `array_windows()`, this is vectorized.
        fn neighbors(row: &[u8]) -> impl Iterator<Item = [u16; 3]> {
            let from = |x| row.iter().skip(x).map(|&sample| u16::from(sample));
            let all = from(0).zip(from(1)).zip(from(2));
            all.map(|((left, this), right)| [left, this, right])
        }

        let mut out = core::mem::take(&mut self.upsampled);
        match self.upsampling {
            // `out` still has it from the row above.
            Upsampling::Repeat { v, .. } if !y.is_multiple_of(v) => {}
            Upsampling::Repeat { h, v } => {
                let row = self.row(y / v, 0).get(..self.width).unwrap_or_default();
                match h {
                    2 => repeat::<2>(&mut out, row),
                    3 => repeat::<3>(&mut out, row),
                    _ => repeat::<4>(&mut out, row),
                }
            }
            Upsampling::BlendH2V1 => {
                let row = self.row(y, 1);
                #[cfg(feature = "simd")]
                let done = simd::upsample_h2v1(row, self.width, &mut out);
                #[cfg(not(feature = "simd"))]
                let done = 0;
                let rest = out.get_mut(2 * done..).unwrap_or_default();
                blend_across::<2>(rest, [1, 2], neighbors(row).skip(done));
            }
            Upsampling::BlendH1V2 => {
                let [near, far] = self.nearest_rows(y, 0);
                let bias = 1 + (y % 2) as u16;
                for ((out, &near), &far) in out.iter_mut().zip(near).zip(far) {
                    *out = ((3 * u16::from(near) + u16::from(far) + bias) >> 2) as u8;
                }
            }
            Upsampling::BlendH2V2 => {
                let [near, far] = self.nearest_rows(y, 1);
                #[cfg(feature = "simd")]
                let done = simd::upsample_h2v2(near, far, self.width, &mut out);
                #[cfg(not(feature = "simd"))]
                let done = 0;
                let [near, far] = [near, far].map(|row| neighbors(row).skip(done));
                let sums = near
                    .zip(far)
                    .map(|([a, b, c], [d, e, f])| [3 * a + d, 3 * b + e, 3 * c + f]);
                let rest = out.get_mut(2 * done..).unwrap_or_default();
                blend_across::<4>(rest, [8, 7], sums);
            }
        }
        self.upsampled = out;
        &self.upsampled
    }
}
