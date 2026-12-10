//! Every vector kernel against the scalar code, on random and extreme inputs, at every
//! instruction set of the processor (`isa::with`). Under Miri the inputs are fewer.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::isa;
use crate::native::reconstruct::lanes::{BlockKernel, InverseTransform, Postfilter, apply_block};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A value of magnitude below `bound`, or an extreme one now and then.
    fn value(&mut self, bound: u32) -> i32 {
        let r = self.next();
        match r % 64 {
            0 => i32::MAX,
            1 => i32::MIN,
            2 => bound.cast_signed(),
            3 => -bound.cast_signed(),
            _ => {
                let magnitude = ((r >> 8) % u64::from(bound)) as i32;
                if r & 1 == 0 { magnitude } else { -magnitude }
            }
        }
    }
}

fn rounds() -> usize {
    if cfg!(miri) { 4 } else { 300 }
}

/// The ISAs of this processor but scalar.
fn vector_isas() -> Vec<&'static str> {
    isa::available()
        .into_iter()
        .filter(|it| *it != "scalar")
        .collect()
}

fn band_matches<K: BlockKernel>(bound: u32) {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for round in 0..rounds() {
        // widths that leave remainders of every size after groups of 16 and 32
        let width = 4 * (1 + round % 23);
        let limit = if round % 3 == 0 { bound } else { 4096 };
        let band: Vec<i32> = (0..width * 4).map(|_| rng.value(limit)).collect();
        let mut expected = band.clone();
        let mut rows = crate::native::reconstruct::lanes::band_rows(&mut expected, width);
        let mut x = 0;
        let mut expected_error = None;
        while x + 4 <= width {
            if let Err(error) =
                crate::native::reconstruct::lanes::checked_window(&mut rows, x, apply_block::<K>)
            {
                expected_error = Some(error);
                break;
            }
            x += 4;
        }
        for name in vector_isas() {
            let mut actual = band.clone();
            let result = isa::with(name, || {
                super::filter_band::<K>(&mut actual, width, 0, width)
            });
            let result = result.unwrap();
            match &expected_error {
                Some(_) => assert!(result.is_err(), "{name} round {round}: no error"),
                None => {
                    assert!(result.is_ok(), "{name} round {round}: {result:?}");
                    assert_eq!(actual, expected, "{name} round {round} width {width}");
                }
            }
        }
    }
}

#[test]
fn transform_lanes_match_scalar() {
    band_matches::<InverseTransform>(InverseTransform::BOUND);
}

#[test]
fn overlap_lanes_match_scalar() {
    band_matches::<Postfilter>(Postfilter::BOUND);
}

#[test]
fn pack_matches_scalar() {
    let mut rng = Rng(7);
    for round in 0..rounds() {
        let len = round % 100;
        let source: Vec<i32> = (0..len).map(|_| rng.value(1 << 12)).collect();
        let (addition, shift) = if round % 2 == 0 { (128, 0) } else { (1027, 3) };
        let expected: Vec<u8> = source
            .iter()
            .map(|&s| ((s.wrapping_add(addition) >> shift).clamp(0, 255)) as u8)
            .collect();
        for name in vector_isas() {
            let mut out = vec![0; len];
            let (done, peak) =
                isa::with(name, || super::pack_u8(&source, &mut out, addition, shift)).unwrap();
            assert_eq!(out[..done], expected[..done], "{name} round {round}");
            assert_eq!(
                peak,
                source[..done].iter().copied().max().unwrap_or(i32::MIN),
                "{name}"
            );
        }
    }
}

#[test]
fn yuv_rgb_matches_scalar() {
    let mut rng = Rng(11);
    for round in 0..rounds() {
        let pixels = round % 70;
        let planes: [Vec<i32>; 3] =
            core::array::from_fn(|_| (0..pixels).map(|_| rng.value(1 << 11)).collect());
        let scale = super::Scale8 {
            addition: if round % 2 == 0 { 128 } else { 1027 },
            shift: (round % 2 * 3) as u32,
            post_shift: 0,
            maximum: 255,
        };
        let reverse = round % 4 < 2;
        let mut expected = vec![0_u8; pixels * 3];
        let mut bits = 0_u32;
        for (i, pixel) in expected.chunks_mut(3).enumerate() {
            let (y, u, v) = (planes[0][i], planes[1][i], planes[2][i]);
            bits |= y.unsigned_abs() | u.unsigned_abs() | v.unsigned_abs();
            let t = u.wrapping_neg();
            let g = y.wrapping_sub(t >> 1);
            let r = t.wrapping_add(g).wrapping_sub(v.wrapping_sub(v >> 1));
            let b = v.wrapping_add(r);
            let (first, last) = if reverse { (b, r) } else { (r, b) };
            let s = |c: i32| {
                (((c.wrapping_add(scale.addition)) >> scale.shift) << scale.post_shift)
                    .clamp(0, 255) as u8
            };
            pixel.copy_from_slice(&[s(first), s(g), s(last)]);
        }
        for name in vector_isas() {
            let mut out = vec![0; pixels * 3];
            let rows = [&planes[0][..], &planes[1][..], &planes[2][..]];
            let Some((done, got)) =
                isa::with(name, || super::yuv_rgb8(rows, &mut out, reverse, scale))
            else {
                continue;
            };
            assert_eq!(
                out[..done * 3],
                expected[..done * 3],
                "{name} round {round}"
            );
            let want = (0..done).fold(0, |want, i| {
                want | planes[0][i].unsigned_abs()
                    | planes[1][i].unsigned_abs()
                    | planes[2][i].unsigned_abs()
            });
            assert_eq!(got, want, "{name} round {round}");
            let _ = bits;
        }
    }
}
