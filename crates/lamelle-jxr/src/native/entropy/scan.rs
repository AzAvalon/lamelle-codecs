//! Adaptive inverse scans from T.832 Tables 107 through 114.

use crate::types::PredictionMode;

use super::EntropyError;

const SCAN_ORDER_0: [u8; 16] = [0, 4, 1, 5, 8, 2, 9, 6, 12, 3, 10, 13, 7, 14, 11, 15];
const SCAN_ORDER_1: [u8; 16] = [0, 1, 2, 5, 4, 3, 6, 9, 8, 7, 12, 15, 13, 10, 11, 14];
const SCAN_TOTALS: [i32; 16] = [0, 32, 30, 28, 26, 24, 22, 20, 18, 16, 14, 12, 10, 8, 6, 4];

/// One adaptive inverse scan: the raster position of each scan index, and
/// how many coefficients each scan index has held.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Scan {
    order: [u8; 16],
    totals: [i32; 16],
}

impl Scan {
    const fn new(order: [u8; 16]) -> Self {
        Self {
            order,
            totals: SCAN_TOTALS,
        }
    }

    /// Counts a coefficient at scan index `index` and moves that index's
    /// raster position one place earlier once it has held more coefficients
    /// than its predecessor.
    ///
    /// This is the whole of scan adaptation; placing a parsed coefficient
    /// and scanning a block to write both end in it.
    #[inline]
    fn adapt(&mut self, index: usize) {
        let index = index & 15;
        self.totals[index] += 1;
        if index > 1 && self.totals[index] > self.totals[index - 1] {
            self.totals.swap(index, index - 1);
            self.order.swap(index, index - 1);
        }
    }

    /// Places one parsed coefficient and adapts to it.
    #[inline]
    fn place(
        &mut self,
        output: &mut [i32; 16],
        scan_index: u8,
        value: i32,
    ) -> Result<(), EntropyError> {
        if !(1..=15).contains(&scan_index) {
            return Err(EntropyError::InvalidParameter {
                parameter: "adaptive scan index",
                value: i64::from(scan_index),
            });
        }
        let index = usize::from(scan_index);
        output[usize::from(self.order[index] & 15)] = value;
        self.adapt(index);
        Ok(())
    }
}

/// Tile-local adaptive inverse scan for LP coefficients.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdaptiveLpScan(Scan);

impl Default for AdaptiveLpScan {
    fn default() -> Self {
        Self::new()
    }
}

impl AdaptiveLpScan {
    /// Creates the scan defined by T.832 Tables 107 through 109.
    #[must_use]
    pub const fn new() -> Self {
        Self(Scan::new(SCAN_ORDER_0))
    }

    /// Restores only the totals at a 16-macroblock column boundary.
    pub fn reset_totals(&mut self) {
        self.0.totals = SCAN_TOTALS;
    }

    /// Places one parsed coefficient and performs the adjacent scan update.
    #[inline]
    pub fn place(
        &mut self,
        output: &mut [i32; 16],
        scan_index: u8,
        value: i32,
    ) -> Result<(), EntropyError> {
        self.0.place(output, scan_index, value)
    }
}

/// HP prediction direction selecting one of the two adaptive scans.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HpScanDirection {
    /// The scan of a macroblock predicted from the left or not at all.
    Horizontal,
    /// The scan of a macroblock predicted from the top.
    Vertical,
}

impl HpScanDirection {
    /// The scan the high-pass blocks of a macroblock whose high-pass
    /// prediction direction is `mode` are coded in.
    pub(crate) const fn for_mode(mode: PredictionMode) -> Self {
        match mode {
            PredictionMode::FromTop => Self::Vertical,
            _ => Self::Horizontal,
        }
    }
}

/// Tile-local horizontal and vertical inverse scans for HP coefficients.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdaptiveHpScan {
    horizontal: Scan,
    vertical: Scan,
}

impl Default for AdaptiveHpScan {
    fn default() -> Self {
        Self::new()
    }
}

impl AdaptiveHpScan {
    /// Creates both scans defined by T.832 Tables 107, 108, and 110.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            horizontal: Scan::new(SCAN_ORDER_0),
            vertical: Scan::new(SCAN_ORDER_1),
        }
    }

    /// Restores only both totals lists at a 16-macroblock column boundary.
    pub fn reset_totals(&mut self) {
        self.horizontal.totals = SCAN_TOTALS;
        self.vertical.totals = SCAN_TOTALS;
    }

    const fn selected(&mut self, direction: HpScanDirection) -> &mut Scan {
        match direction {
            HpScanDirection::Horizontal => &mut self.horizontal,
            HpScanDirection::Vertical => &mut self.vertical,
        }
    }

    /// Places one parsed coefficient into the selected HP scan.
    #[inline]
    pub fn place(
        &mut self,
        direction: HpScanDirection,
        output: &mut [i32; 16],
        scan_index: u8,
        value: i32,
    ) -> Result<(), EntropyError> {
        self.selected(direction).place(output, scan_index, value)
    }
}
