//! The decoding table of Huffman-coded literals, and the scalar decoder of their streams.

use core::hint::select_unpredictable;

use crate::array::At;
use crate::reader::load;

pub(crate) const LOG_MAX: u32 = 12;
/// Longer codes are rare.
pub(crate) const QUICK_LOG: u32 = 11;
/// How many rows the kernels may write behind the last.
pub(crate) const FILL: usize = 16;

/// By the next `log` bits: the length of the code that they start with, and its symbol.
#[repr(C, align(64))]
pub(crate) struct HuffmanTable {
    /// The first `1 << log` are set, with lengths from 1 to `log`.
    pub(crate) rows: [[u8; 2]; (1 << LOG_MAX) + FILL],
    /// The same for `pair_log` bits, with two symbols in the upper half. If only one fits, the
    /// filler follows.
    pub(crate) pairs: [u32; 1 << QUICK_LOG],
    pub(crate) lengths_by_symbol: [u8; 256],
    /// It has no code.
    pub(crate) fillers: [u8; 16],
    pub(crate) pair_log: u32,
    /// How many of 256 bytes in the stages are likely to count.
    pub(crate) pair_yield: usize,
    /// All lengths are a multiple of it.
    pub(crate) step: u32,
    /// 0 as long as there are none.
    pub(crate) log: u32,
}

const _: () = assert!(core::mem::offset_of!(HuffmanTable, fillers) % 16 == 0);

impl HuffmanTable {
    const EMPTY: Self = Self {
        rows: [[0; 2]; _],
        pairs: [0; _],
        lengths_by_symbol: [0; _],
        fillers: [0; _],
        pair_log: 0,
        pair_yield: 0,
        step: 1,
        log: 0,
    };

    pub(crate) fn allocate() -> Box<Self> {
        Box::new(Self::EMPTY)
    }

    /// By weight, there are `counts` of `symbols` from `starts` on. Returns whether they make a
    /// table.
    pub(crate) fn fill(
        &mut self,
        log: u32,
        (symbols, starts, counts): (&[u8; 2048], &[u16; 16], &[u32; 16]),
        weights: &[u8; 256],
    ) -> bool {
        (self.log, self.pair_log, self.pair_yield) = (0, 0, 256);
        let counts = counts
            .get(1..=log.min(LOG_MAX) as usize)
            .unwrap_or_default();
        let rows = counts
            .iter()
            .zip(0..)
            .map(|(&count, log)| u64::from(count) << log);
        if rows.sum::<u64>() != 1 << counts.len() || log == 0 {
            return false;
        }
        let log = counts.len() as u8;
        let (tops, unused) = (0x8080_8080_8080_8080, [(log + 1) | 0x80; 8]);
        let lengths = self.lengths_by_symbol.as_chunks_mut::<8>().0;
        for (lengths, weights) in lengths.iter_mut().zip(weights.as_chunks::<8>().0) {
            // No byte borrows from the next.
            let weights = u64::from_ne_bytes(*weights);
            let rest = u64::from_ne_bytes(unused).wrapping_sub(weights & !tops);
            *lengths = (rest ^ (!weights & tops)).to_ne_bytes();
        }
        let mut to = 0;
        let starts = starts.get(1..).unwrap_or_default();
        for ((&count, &start), shorter_by) in counts.iter().zip(starts).zip(0..) {
            let (count, length, start) = (count as usize, log - shorter_by, usize::from(start));
            let Some(symbols) = symbols.get(start..start + count) else {
                return false;
            };
            let repeats = 1 << shorter_by;
            for &symbol in symbols {
                let Some(rows) = self.rows.get_mut(to..to + repeats) else {
                    return false;
                };
                rows.fill([length, symbol]);
                to += repeats;
            }
        }
        self.log = log.into();
        self.step = if counts.first() == Some(&(1 << log)) {
            self.log
        } else {
            1
        };
        true
    }

    /// What a table of pairs saves and costs here: symbols per byte of codes (in sixteenths) that
    /// a single lookup handles anyway, and the cost of a row.
    fn pair_costs() -> (usize, usize) {
        #[cfg(feature = "simd")]
        return crate::simd::pair_costs();
        #[cfg(not(feature = "simd"))]
        (22, 2)
    }

    /// Adds the table of pairs if it pays for `count` symbols in `len` bytes.
    #[inline]
    pub(crate) fn add_pairs(&mut self, count: usize, len: usize) {
        let log = (2 * self.log).min(QUICK_LOG);
        let (per_byte, per_row) = Self::pair_costs();
        if (1..=log).contains(&self.log)
            && count.saturating_sub(len * per_byte / 16) > 300 + (per_row << log) / 4
        {
            self.fill_pairs(log);
        }
    }

    #[inline(never)]
    fn fill_pairs(&mut self, log: u32) {
        let is_unused = |&length| u32::from(length) > self.log;
        let Some(filler) = self.lengths_by_symbol.iter().position(is_unused) else {
            return;
        };
        let (shift, size, alone) = (64 - self.log, 1usize << log, (filler as u32) << 24);
        let (mut start, mut last) = (0, 0u32);
        while start < size {
            let (length, symbol) = self.row((start as u64) << (64 - log), shift);
            let (left, first) = (log - length % 64, (length % 64) | u32::from(symbol) << 16);
            if last % 64 == length % 64 {
                for index in start..start + (1 << left) {
                    let from = *self.pairs.at(index - (1 << left));
                    *self.pairs.at_mut(index) = from.wrapping_sub(last).wrapping_add(first);
                }
            } else {
                for index in 0..1 << left {
                    let (more, next) = self.row((index as u64) << (63 - left) << 1, shift);
                    let second = (more % 64) | u32::from(next) << 24;
                    let second = select_unpredictable(more % 64 <= left, second, alone);
                    *self.pairs.at_mut(start + index) = first + second;
                }
            }
            (start, last) = (start + (1 << left), first);
        }
        let pairs = self.pairs.get(..size).unwrap_or_default().iter();
        let useful = size
            + pairs
                .map(|it| u32::from(it >> 24 != alone >> 24))
                .sum::<u32>() as usize;
        *self.lengths_by_symbol.at_mut(filler) = 0;
        (self.fillers, self.pair_log, self.pair_yield) =
            ([filler as u8; _], log, (useful * 128) >> log);
    }

    /// The length of the next code and its symbol. `shift` is `64 - log`, which is not 64.
    #[inline(always)]
    pub(crate) fn row(&self, bits: u64, shift: u32) -> (u32, u8) {
        let [length, symbol] = (self.rows)
            .get(bits.wrapping_shr(shift) as usize)
            .copied()
            .unwrap_or_default();
        (length.into(), symbol)
    }

    #[cfg(all(feature = "simd", any(target_arch = "x86_64", target_arch = "aarch64")))]
    #[inline(always)]
    pub(crate) fn bits_of(&self, symbols: &[u8]) -> isize {
        let lengths = symbols
            .iter()
            .map(|&it| *self.lengths_by_symbol.at(it.into()));
        lengths.map(isize::from).sum()
    }

    /// Returns whether `len` symbols use up the bits from `starts` to `ends`, and writes them to
    /// `out` from `position` on. Four streams have 8 bytes in front. What is `lead` bytes ahead of
    /// the output may be prefetched.
    pub(crate) fn decode_streams<const N: usize>(
        &self,
        src: &[u8],
        [starts, ends]: [[usize; N]; 2],
        (out, position): (&mut [u8], usize),
        len: usize,
        lead: usize,
    ) -> bool {
        let share = len.div_ceil(N);
        if self.log == 0
            || (starts.iter().zip(&ends)).any(|(start, end)| start > end || *end > 8 * src.len())
            || position > out.len()
            || len > out.len() - position
            || (N - 1) * share > len
            || (N != 1 && starts.first().is_some_and(|&it| it < 64))
        {
            return false;
        }
        #[cfg(feature = "simd")]
        if let Some(is_valid) =
            crate::simd::decode_literals(self, src, [starts, ends], (out, position), len, lead)
        {
            return is_valid;
        }
        let _ = lead;
        let shift = 64 - self.log;
        for stream in 0..N {
            let start = position + stream * share;
            let Some(out) = out.get_mut(start..start + share.min(len - stream * share)) else {
                return false;
            };
            let (end, mut at) = (*starts.at(stream) as isize, *ends.at(stream) as isize);
            for byte in out {
                // The bits below `at`, the highest at the top.
                let top = (at + 7) >> 3;
                let bits = load(src, top - 8) << (-at).rem_euclid(8);
                let (length, symbol) = self.row(bits, shift);
                *byte = symbol;
                at -= length as isize;
            }
            if at != end {
                return false;
            }
        }
        true
    }
}
