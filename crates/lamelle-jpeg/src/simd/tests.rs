//! Every kernel of every instruction set the processor has gives the bytes of the scalar code.

use super::idct::{WEIGHTS_2, WEIGHTS_4, WEIGHTS_8, transform};
use super::vector::Simd;
use crate::coefficients::block::Block;
use crate::color::ycc::ycc_to_rgb;
use crate::idct::inverse_transform_scalar;
use crate::idct::tests::Random;

/// Blocks: random of growing range, extreme values, and a few by hand.
fn blocks() -> Vec<Block> {
    let mut random = Random(0x9E37_79B9);
    let mut blocks = Vec::new();
    for limit in [16, 256, 1024, 2047, 8191, i16::MAX] {
        // Miri runs ~100x slower: fewer blocks
        blocks.extend((0..if cfg!(miri) { 8 } else { 4000 }).map(|_| random.block(limit)));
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

/// Every (Cb, Cr) with several Y, and every Y with several (Cb, Cr): RGB and RGBA.
#[inline(always)]
fn check_colour<S: Simd<L>, const L: usize>(s: S) {
    let mut triples = Vec::new();
    for y in [0u8, 1, 16, 77, 128, 200, 235, 254, 255] {
        // Miri runs ~100x slower: every 17th (Cb, Cr)
        let step = if cfg!(miri) { 17 } else { 1 };
        for cb in (0..=255u8).step_by(step) {
            triples.extend((0..=255u8).step_by(step).map(|cr| [y, cb, cr]));
        }
    }
    for (cb, cr) in [(0u8, 0u8), (255, 255), (0, 255), (128, 128), (90, 200)] {
        triples.extend((0..=255u8).map(|y| [y, cb, cr]));
    }
    // A width that is not a whole number of steps: the kernel leaves the rest.
    let triples = &triples[..triples.len() - 7];
    let [y, cb, cr] = [0, 1, 2].map(|i| triples.iter().map(|it| it[i]).collect::<Vec<_>>());
    let expected: Vec<[u8; 3]> = triples
        .iter()
        .map(|&[y, cb, cr]| ycc_to_rgb(y, cb, cr))
        .collect();

    let mut rgb = vec![0; 3 * y.len()];
    let done = super::rows::ycc::<S, L, 3>(s, &y, &cb, &cr, &mut rgb);
    assert_eq!(done, y.len() / (16 * L) * 16 * L);
    assert_eq!(rgb[..3 * done], expected[..done].as_flattened()[..]);
    let mut rgba = vec![0; 4 * y.len()];
    let done = super::rows::ycc::<S, L, 4>(s, &y, &cb, &cr, &mut rgba);
    let expected_rgba: Vec<u8> = expected[..done]
        .iter()
        .flat_map(|&[r, g, b]| [r, g, b, 255])
        .collect();
    assert_eq!(rgba[..4 * done], expected_rgba[..]);

    // Interleaving alone, from three rows.
    let mut out = vec![0; 3 * y.len()];
    let done = super::rows::interleave::<S, L, 3>(s, &y, &cb, &cr, &mut out);
    let expected: Vec<u8> = triples[..done].as_flattened().to_vec();
    assert_eq!(out[..3 * done], expected[..]);
}

/// Fancy upsampling of random rows, against libjpeg's formulas.
#[inline(always)]
fn check_upsampling<S: Simd<L>, const L: usize>(s: S) {
    let mut random = Random(0xDEAD_BEEF);
    for width in [16, 31, 32, 64, 100, 257] {
        let mut row = |len: usize| (0..len).map(|_| random.next() as u8).collect::<Vec<u8>>();
        // One sample before, and room after, as the planes have.
        let (near, far) = (row(width + 40), row(width + 40));
        let mut out = vec![0; 2 * width + 64];
        let done = super::rows::h2v1(s, &near, width, &mut out);
        for i in 0..done {
            let (left, this, right) = (
                u16::from(near[i]),
                u16::from(near[i + 1]),
                u16::from(near[i + 2]),
            );
            assert_eq!(
                out[2 * i],
                ((3 * this + left + 1) >> 2) as u8,
                "h2v1 width {width} at {i}"
            );
            assert_eq!(
                out[2 * i + 1],
                ((3 * this + right + 2) >> 2) as u8,
                "h2v1 width {width} at {i}"
            );
        }
        let done = super::rows::h2v2(s, &near, &far, width, &mut out);
        let sum = |i: usize| 3 * u16::from(near[i]) + u16::from(far[i]);
        for i in 0..done {
            assert_eq!(
                out[2 * i],
                ((3 * sum(i + 1) + sum(i) + 8) >> 4) as u8,
                "h2v2 width {width} at {i}"
            );
            assert_eq!(
                out[2 * i + 1],
                ((3 * sum(i + 1) + sum(i + 2) + 7) >> 4) as u8,
                "h2v2 width {width} at {i}"
            );
        }
        assert!(done >= (width / (16 * L) * 16 * L).saturating_sub(16 * L));
    }
}

/// Fused upsampling and colour conversion, against libjpeg's formulas then the scalar colour code.
#[inline(always)]
fn check_fused<S: Simd<L>, const L: usize>(s: S) {
    let mut random = Random(0xFACE);
    for width in [32, 64, 96, 128] {
        let mut row = |len: usize| (0..len).map(|_| random.next() as u8).collect::<Vec<u8>>();
        let y = row(width);
        // chroma rows start one sample early, with room after
        let (cb, cr) = (
            [row(width / 2 + 40), row(width / 2 + 40)],
            [row(width / 2 + 40), row(width / 2 + 40)],
        );
        for two_rows in [true, false] {
            let upsampled = |[near, far]: &[Vec<u8>; 2], x: usize| -> u8 {
                let (i, odd) = (x / 2 + 1, x % 2 == 1);
                let side = if odd { i + 1 } else { i - 1 };
                if two_rows {
                    let sum = |j: usize| 3 * u16::from(near[j]) + u16::from(far[j]);
                    ((3 * sum(i) + sum(side) + if odd { 7 } else { 8 }) >> 4) as u8
                } else {
                    ((3 * u16::from(near[i]) + u16::from(near[side]) + if odd { 2 } else { 1 })
                        >> 2) as u8
                }
            };
            let expected: Vec<[u8; 3]> = (0..width)
                .map(|x| ycc_to_rgb(y[x], upsampled(&cb, x), upsampled(&cr, x)))
                .collect();
            let mut rgb = vec![0; 3 * width];
            let done = if two_rows {
                super::rows::h2v2_rgb::<S, L>(
                    s,
                    &y,
                    [&cb[0][..], &cb[usize::from(two_rows)][..]],
                    [&cr[0][..], &cr[usize::from(two_rows)][..]],
                    &mut rgb,
                )
            } else {
                super::rows::h2v1_rgb::<S, L>(
                    s,
                    &y,
                    [&cb[0][..], &cb[usize::from(two_rows)][..]],
                    [&cr[0][..], &cr[usize::from(two_rows)][..]],
                    &mut rgb,
                )
            };
            assert_eq!(done, width / (16 * L) * 16 * L, "width {width}");
            assert_eq!(
                rgb[..3 * done],
                expected[..done].as_flattened()[..],
                "width {width}, two rows {two_rows}"
            );
        }
    }
}

#[inline(always)]
fn check<S: Simd<L>, const L: usize>(s: S) {
    check_colour(s);
    check_fused(s);
    check_upsampling(s);
    for quant in &quants() {
        for chunk in blocks().as_chunks::<L>().0 {
            let refs: [&Block; L] = chunk.each_ref();
            let mut results = vec![
                (
                    8,
                    transform::<S, L, 4, 11, 18, false>(s, &WEIGHTS_8, refs, quant),
                ),
                (
                    4,
                    transform::<S, L, 2, 12, 19, false>(s, &WEIGHTS_4, refs, quant),
                ),
                (
                    2,
                    transform::<S, L, 1, 13, 20, false>(s, &WEIGHTS_2, refs, quant),
                ),
            ];
            let is_quarter = |block: &&Block| {
                block
                    .0
                    .iter()
                    .enumerate()
                    .all(|(k, &it)| it == 0 || (k / 8 < 4 && k % 8 < 4))
            };
            if refs.iter().all(is_quarter) {
                results.extend([
                    (
                        8,
                        transform::<S, L, 4, 11, 18, true>(s, &WEIGHTS_8, refs, quant),
                    ),
                    (
                        4,
                        transform::<S, L, 2, 12, 19, true>(s, &WEIGHTS_4, refs, quant),
                    ),
                    (
                        2,
                        transform::<S, L, 1, 13, 20, true>(s, &WEIGHTS_2, refs, quant),
                    ),
                ]);
            }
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
fn sse2_kernels_are_the_scalar_code() {
    check(super::vector::Sse2);
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
fn check_avx2(s: super::vector::Avx2) {
    check(s);
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[test]
fn avx2_kernels_are_the_scalar_code() {
    let Some(s) = super::vector::Avx2::detect() else {
        eprintln!("no AVX2 here: not tested");
        return;
    };
    // SAFETY: the processor has AVX2.
    unsafe { check_avx2(s) };
}

#[cfg(target_arch = "aarch64")]
#[test]
fn neon_kernels_are_the_scalar_code() {
    check(super::vector::Neon);
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[test]
fn simd128_kernels_are_the_scalar_code() {
    check(super::vector::Wasm);
}

/// [`blocks`], and the same with only some coefficients kept: the DC alone, one column or row,
/// the top-left 4 by 4, one coefficient: the shapes the kernels pick shortcuts for.
fn sparse_blocks() -> Vec<Block> {
    let keeps: [fn(usize) -> bool; 6] = [
        |k| k == 0,
        |k| k % 8 == 0,
        |k| k < 8,
        |k| k / 8 < 4 && k % 8 < 4,
        |k| k / 8 < 2 && k % 8 < 2,
        |k| k == 0 || k == 36,
    ];
    let mut out = blocks();
    let some: Vec<Block> = out.iter().step_by(7).copied().collect();
    for keep in keeps {
        out.extend(some.iter().map(|block| {
            Block(core::array::from_fn(
                |k| if keep(k) { block.0[k] } else { 0 },
            ))
        }));
    }
    let mut random = Random(0x5EED);
    for _ in 0..if cfg!(miri) { 20 } else { 2000 } {
        let mut block = Block([0; 64]);
        let k = (random.next() % 64) as usize;
        block.0[k] = (random.next() % 4096) as i16 - 2048;
        out.push(block);
    }
    out
}

/// What the dispatch picks on this processor (at most `LAMELLE_JPEG_SIMD`), on rows of blocks.
#[test]
fn dispatched_transform_is_the_scalar_code() {
    let blocks = sparse_blocks();
    for quant in &quants() {
        for size in [8, 4, 2] {
            for row in blocks.chunks(37) {
                let stride = size * row.len() + 3;
                let mut expected = vec![0; stride * size];
                inverse_transform_scalar(row, quant, size, &mut expected, stride).unwrap();
                let mut got = vec![0; stride * size];
                let mut out = super::Out {
                    samples: &mut got,
                    stride,
                    size,
                    misfit: false,
                };
                if super::inverse_transform(size, row, quant, &mut out) {
                    assert!(!out.misfit);
                    assert_eq!(got, expected, "size {size}");
                }
            }
        }
    }
}
