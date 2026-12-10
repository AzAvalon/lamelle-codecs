//! Every kernel of every instruction set the processor has gives the bytes of the scalar code.

use super::idct::{WEIGHTS_2, WEIGHTS_4, WEIGHTS_8, transform};
use super::vector::Simd;
use crate::coefficients::block::Block;
use crate::idct::inverse_transform_scalar;
use crate::idct::tests::Random;

/// Blocks: random of growing range, extreme values, and a few by hand.
fn blocks() -> Vec<Block> {
    let mut random = Random(0x9E37_79B9);
    let mut blocks = Vec::new();
    for limit in [16, 256, 1024, 2047, 8191, i16::MAX] {
        blocks.extend((0..4000).map(|_| random.block(limit)));
    }
    for value in [i16::MIN, -1, 1, i16::MAX] {
        blocks.push(Block([value; 64]));
        let mut dc = Block([0; 64]);
        dc.0[0] = value;
        blocks.push(dc);
    }
    blocks.push(Block(core::array::from_fn(|k| {
        if k % 2 == 0 { i16::MAX } else { i16::MIN }
    })));
    blocks
}

fn quants() -> [Block; 3] {
    [
        Block([1; 64]),
        Block(core::array::from_fn(|k| 1 + k as i16)),
        Block([255; 64]),
    ]
}

fn scalar(size: usize, block: &Block, quant: &Block) -> [[u8; 8]; 8] {
    let mut out = [0; 64];
    inverse_transform_scalar(core::slice::from_ref(block), quant, size, &mut out, 8).unwrap();
    let mut rows = [[0; 8]; 8];
    for (row, from) in rows.iter_mut().zip(out.as_chunks::<8>().0) {
        row[..size].copy_from_slice(&from[..size]);
    }
    rows
}

fn trim(size: usize, mut rows: [[u8; 8]; 8]) -> [[u8; 8]; 8] {
    for (y, row) in rows.iter_mut().enumerate() {
        for (x, sample) in row.iter_mut().enumerate() {
            if x >= size || y >= size {
                *sample = 0;
            }
        }
    }
    rows
}

#[inline(always)]
fn check<S: Simd<L>, const L: usize>(s: S) {
    for quant in &quants() {
        for chunk in blocks().as_chunks::<L>().0 {
            let refs: [&Block; L] = chunk.each_ref();
            let results = [
                (8, transform::<S, L, 4, 11, 18>(s, &WEIGHTS_8, refs, quant)),
                (4, transform::<S, L, 2, 12, 19>(s, &WEIGHTS_4, refs, quant)),
                (2, transform::<S, L, 1, 13, 20>(s, &WEIGHTS_2, refs, quant)),
            ];
            for (size, samples) in results {
                for (block, samples) in chunk.iter().zip(samples) {
                    assert_eq!(
                        trim(size, samples),
                        scalar(size, block, quant),
                        "size {size}: {:?}",
                        block.0
                    );
                }
            }
        }
    }
}

#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse2"
))]
#[test]
fn sse2_idct_is_the_scalar_one() {
    check(super::vector::Sse2);
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
fn check_avx2(s: super::vector::Avx2) {
    check(s);
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[test]
fn avx2_idct_is_the_scalar_one() {
    let Some(s) = super::vector::Avx2::detect() else {
        eprintln!("no AVX2 here: not tested");
        return;
    };
    // SAFETY: the processor has AVX2.
    unsafe { check_avx2(s) };
}

#[cfg(target_arch = "aarch64")]
#[test]
fn neon_idct_is_the_scalar_one() {
    check(super::vector::Neon);
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[test]
fn simd128_idct_is_the_scalar_one() {
    check(super::vector::Wasm);
}
