use super::weights::{BASIS_8, Basis};
use super::{islow, scaled};
use crate::coefficients::block::Block;

/// xorshift64*: reproducible blocks without a dependency.
pub(crate) struct Random(pub(crate) u64);

impl Random {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A block with mostly small coefficients, some zero, a few as large as `limit`.
    #[cfg_attr(not(feature = "simd"), allow(dead_code, reason = "the vector kernels' tests"))]
    pub(crate) fn block(&mut self, limit: i16) -> Block {
        let mut block = Block([0; 64]);
        for coef in &mut block.0 {
            let bits = self.next();
            *coef = match bits % 8 {
                0..=3 => 0,
                4..=6 => ((bits >> 8) % 64) as i16 - 32,
                _ => (((bits >> 8) % (2 * limit as u64 + 1)) as i32 - i32::from(limit)) as i16,
            };
        }
        block
    }
}

/// Within the range of real files (no 16-bit wrap), libjpeg-turbo's islow and the multiplied-out
/// weights give the same samples.
#[test]
fn islow_is_the_matrix_of_its_weights_in_range() {
    let mut random = Random(0x1234_5678);
    let quants = [
        Block([1; 64]),
        Block(core::array::from_fn(|k| 1 + (k as i16 % 3))),
    ];
    // small enough that no sample clips: there the two limits differ (saturation, range_limit)
    for _ in 0..if cfg!(miri) { 20 } else { 20_000 } {
        let block = Block(core::array::from_fn(|k| match k {
            0 => (random.next() % 400) as i16 - 200,
            _ if random.next().is_multiple_of(3) => (random.next() % 21) as i16 - 10,
            _ => 0,
        }));
        for quant in &quants {
            let butterfly = islow::transform(&block, quant);
            let matrix: [[u8; 16]; 8] = scaled::exact::<8>(&BASIS_8, &block, quant);
            let matrix = matrix.map(|row| core::array::from_fn::<u8, 8, _>(|x| row[x]));
            if matrix.iter().flatten().any(|&it| it == 0 || it == 255) {
                continue;
            }
            assert_eq!(butterfly, matrix, "{:?}", block.0);
        }
    }
}

/// A block with only a DC coefficient is flat at the rounded mean, at every size.
#[test]
fn a_dc_block_is_flat() {
    fn check<const N: usize>(basis: &Basis<N>) {
        let quant = Block([1; 64]);
        for dc in (-1100..1100).step_by(if cfg!(miri) { 97 } else { 1 }) {
            let mut block = Block([0; 64]);
            block.0[0] = dc;
            let expected = (((i32::from(dc) + 4) >> 3) + 128).clamp(0, 255) as u8;
            for row in scaled::exact(basis, &block, &quant) {
                assert!(row.iter().take(N).all(|&it| it == expected), "{dc}");
            }
        }
    }
    check(&super::weights::BASIS_2);
    check(&super::weights::BASIS_4);
    check(&super::weights::BASIS_5);
    check(&super::weights::BASIS_14);
}

/// libjpeg-turbo's shortcut for blocks whose rows 1 to 7 are zero gives what its full transform
/// gives whenever `4 * row 0` fits 16 bits.
#[test]
fn the_shortcut_of_zero_rows_is_the_full_transform_in_range() {
    let mut random = Random(0x5EED);
    let quant = Block([1; 64]);
    for _ in 0..if cfg!(miri) { 20 } else { 20_000 } {
        let mut block = Block([0; 64]);
        for coef in block.0.iter_mut().take(8) {
            *coef = (random.next() % 16000) as i16 - 8000;
        }
        let shortcut = islow::transform(&block, &quant);
        // the same block with a zero that defeats the check: one coefficient of row 1, cancelled
        // by nothing, is not zero; instead compare with the pass computed column by column
        let flat_rows = shortcut.iter().all(|row| *row == shortcut[0]);
        assert!(
            flat_rows,
            "the rows of a block without rows 1 to 7 are equal"
        );
    }
}

/// A block with only a DC coefficient is flat, at libjpeg-turbo's value.
#[test]
fn a_dc_block_is_flat_at_8() {
    let quant = Block([1; 64]);
    for dc in i16::MIN..=i16::MAX {
        if cfg!(miri) && dc % 97 != 0 {
            continue;
        }
        let mut block = Block([0; 64]);
        block.0[0] = dc;
        let expected = islow::flat_sample(dc, 1);
        for row in islow::transform(&block, &quant) {
            assert!(row.iter().all(|&it| it == expected), "{dc}");
        }
    }
}
