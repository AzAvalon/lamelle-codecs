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
        let Some(out) = out.get_mut(position..position + len) else {
            return false;
        };
        let mut regions = out.chunks_mut(share.max(1));
        let mut outs: [&mut [u8]; N] = core::array::from_fn(|_| regions.next().unwrap_or_default());
        let starts = starts.map(|it| it as isize);
        let mut ats = ends.map(|it| it as isize);
        let mut written = [0; N];
        if self.pair_log != 0 {
            self.decode_pairs::<N>(src, &starts, &mut ats, &mut outs, &mut written);
        }
        if self.log <= QUICK_LOG {
            self.decode_bulk::<N, 5>(src, &starts, &mut ats, &mut outs, &mut written);
        } else {
            self.decode_bulk::<N, 4>(src, &starts, &mut ats, &mut outs, &mut written);
        }
        let shift = 64 - self.log;
        for stream in 0..N {
            let (end, mut at) = (*starts.at(stream), *ats.at(stream));
            let out = outs.at_mut(stream);
            for byte in out.get_mut(*written.at(stream)..).unwrap_or_default() {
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

    /// The same with the table of pairs: up to two symbols a lookup, five lookups a load.
    #[inline(always)]
    fn decode_pairs<const N: usize>(
        &self,
        src: &[u8],
        starts: &[isize; N],
        ats: &mut [isize; N],
        outs: &mut [&mut [u8]; N],
        written: &mut [usize; N],
    ) {
        /// Lookups a load: their codes take at most `pair_log` bits each, 55 in all.
        const LOOKUPS: usize = 5;
        let shift = 64 - self.pair_log;
        let most = (LOOKUPS as u32 * self.pair_log) as isize;
        let filler = u32::from(*self.fillers.at(0));
        loop {
            let rounds = (0..N)
                .map(|stream| {
                    let bits = *ats.at(stream) - *starts.at(stream) - 64;
                    let by_bits = if bits < 0 { 0 } else { bits / most + 1 };
                    let left = outs.at(stream).len() - *written.at(stream);
                    (by_bits as usize).min(left / (2 * LOOKUPS))
                })
                .min()
                .unwrap_or(0);
            if rounds == 0 {
                return;
            }
            for _ in 0..rounds {
                let mut bits = [0u64; N];
                for stream in 0..N {
                    let at = *ats.at(stream);
                    let top = ((at - 1) >> 3) as usize;
                    let word = src
                        .get(top.wrapping_sub(7)..top + 1)
                        .and_then(<[u8]>::first_chunk);
                    let word = u64::from_le_bytes(word.copied().unwrap_or_default());
                    *bits.at_mut(stream) = word << (7 - ((at - 1) & 7));
                }
                let mut symbols = [[0u8; 2 * LOOKUPS + 2]; N];
                let mut counts = [0usize; N];
                for _ in 0..LOOKUPS {
                    for stream in 0..N {
                        let code = *bits.at(stream);
                        let row = *self.pairs.at((code >> shift) as usize);
                        let (length, count) = (row % 64, *counts.at(stream));
                        let out = symbols.at_mut(stream);
                        *out.at_mut(count) = (row >> 16) as u8;
                        *out.at_mut(count + 1) = (row >> 24) as u8;
                        *counts.at_mut(stream) = count + 1 + usize::from(row >> 24 != filler);
                        *bits.at_mut(stream) = code << length;
                        *ats.at_mut(stream) -= length as isize;
                    }
                }
                for stream in 0..N {
                    let (at, count) = (*written.at(stream), *counts.at(stream));
                    if let Some(to) = outs.at_mut(stream).get_mut(at..at + 2 * LOOKUPS)
                        && let Some(from) = symbols.at(stream).first_chunk::<{ 2 * LOOKUPS }>()
                    {
                        to.copy_from_slice(from);
                    }
                    *written.at_mut(stream) = at + count;
                }
            }
        }
    }

    /// The bulk of the streams, `ROUND` symbols of each stream from one load, the streams
    /// interleaved, as long as every stream has 64 bits and `ROUND` symbols left. `ROUND` codes
    /// fit in the 57 bits a load has at least. Moves `ats` and `written` on; what is left is for
    /// the symbol-by-symbol loop, which ends where this would have.
    #[inline(always)]
    fn decode_bulk<const N: usize, const ROUND: usize>(
        &self,
        src: &[u8],
        starts: &[isize; N],
        ats: &mut [isize; N],
        outs: &mut [&mut [u8]; N],
        written: &mut [usize; N],
    ) {
        let shift = 64 - self.log;
        let most = ROUND as isize * self.log as isize;
        loop {
            // So many rounds stay within every stream's bits and output.
            let rounds = (0..N)
                .map(|stream| {
                    let bits = *ats.at(stream) - *starts.at(stream) - 64;
                    let by_bits = if bits < 0 { 0 } else { bits / most + 1 };
                    let left = outs.at(stream).len() - *written.at(stream);
                    (by_bits as usize).min(left / ROUND)
                })
                .min()
                .unwrap_or(0);
            if rounds == 0 {
                return;
            }
            for _ in 0..rounds {
                let mut bits = [0u64; N];
                for stream in 0..N {
                    let at = *ats.at(stream);
                    // The 8 bytes that end with the one of bit `at - 1`, that bit at the top.
                    let top = ((at - 1) >> 3) as usize;
                    let word = src
                        .get(top.wrapping_sub(7)..top + 1)
                        .and_then(<[u8]>::first_chunk);
                    let word = u64::from_le_bytes(word.copied().unwrap_or_default());
                    *bits.at_mut(stream) = word << (7 - ((at - 1) & 7));
                }
                let mut symbols = [[0u8; ROUND]; N];
                for symbol in 0..ROUND {
                    for stream in 0..N {
                        let code = *bits.at(stream);
                        let [length, byte] = self.rows.at((code >> shift) as usize);
                        *symbols.at_mut(stream).at_mut(symbol) = *byte;
                        *bits.at_mut(stream) = code << (u32::from(*length) % 64);
                        *ats.at_mut(stream) -= isize::from(*length);
                    }
                }
                for stream in 0..N {
                    let at = *written.at(stream);
                    if let Some(to) = outs.at_mut(stream).get_mut(at..at + ROUND) {
                        to.copy_from_slice(symbols.at(stream));
                    }
                    *written.at_mut(stream) = at + ROUND;
                }
            }
        }
    }
}
