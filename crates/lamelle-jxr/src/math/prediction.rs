//! Exact high-pass coefficient prediction shared by reconstruction backends.

/// Coefficients of a 4-by-4 block that prediction from the block to its
/// left changes: the vertical frequencies of its first column.
///
/// The low-pass band of a macroblock is a 4-by-4 block of its own, and its
/// prediction from the macroblock to the left changes the same positions.
pub const PREDICTED_FROM_LEFT: [usize; 3] = [4, 8, 12];

/// Coefficients of a 4-by-4 block that prediction from the block above it
/// changes: the horizontal frequencies of its first row. As for
/// [`PREDICTED_FROM_LEFT`], low-pass prediction from the macroblock above
/// changes the same positions.
pub const PREDICTED_FROM_TOP: [usize; 3] = [1, 2, 3];
