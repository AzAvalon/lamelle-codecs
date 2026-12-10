//! The coefficient order of T.832 (jxr-math's data/reconstruction.abi).

/// Inverse of the 4x4 block coefficient permutation.
pub const INVERSE_PERMUTATION: [usize; 16] = [0, 8, 4, 13, 2, 15, 3, 14, 1, 12, 5, 9, 7, 11, 6, 10];
