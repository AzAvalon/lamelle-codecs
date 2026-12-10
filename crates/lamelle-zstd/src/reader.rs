//! Sequences read one by one from their bitstream.

use crate::array::At;
use crate::tables::{
    LITERAL_LENGTH, MATCH_LENGTH, OFFSET, REFILLED, Tables, extra_bits_and_prefix, next_state,
    state_bits,
};

/// How many sequences go together in the kernels.
pub(crate) const GROUP: usize = 8;
pub(crate) const MIN_MATCH: u32 = 3;

pub(crate) struct Sequence {
    pub(crate) literal_len: u32,
    pub(crate) match_len: u32,
    /// 0 is not valid.
    pub(crate) offset: u32,
}

/// Reads them one by one. The kernels read its fields by their offsets.
#[repr(C, align(32))]
pub(crate) struct Reader<'a> {
    /// The offsets to repeat are in the upper half.
    pub(crate) repeats: [u32; GROUP],
    pub(crate) tables: [&'a Tables; 3],
    pub(crate) src: &'a [u8],
    pub(crate) states: [usize; 3],
    /// How many of `src` are unread.
    pub(crate) bits_left: isize,
    pub(crate) left: usize,
}

/// 8 bytes from `start` on. Zeros are around `src`.
#[inline(always)]
pub(crate) fn load(src: &[u8], start: isize) -> u64 {
    #[cold]
    fn near_an_end(src: &[u8], start: isize) -> u64 {
        let bytes = src.iter().skip(start.max(0) as usize).take(8);
        let word = bytes.rfold(0, |word, &byte| word << 8 | u64::from(byte));
        word.unbounded_shl(8 * start.clamp(-8, 0).unsigned_abs() as u32)
    }

    match src.get(start as usize..).and_then(<[u8]>::first_chunk) {
        Some(word) if start >= 0 => u64::from_le_bytes(*word),
        _ => near_an_end(src, start),
    }
}

#[inline(always)]
pub(crate) fn low_bits(value: u64, count: u32) -> u64 {
    /// Without BMI2, a load is cheaper than a shift.
    #[expect(clippy::indexing_slicing, reason = "evaluated by the compiler")]
    static MASKS: [u32; 256] = {
        let (mut masks, mut count) = ([0; _], 0);
        while count < 32 {
            masks[count] = (1 << count) - 1;
            count += 1;
        }
        masks
    };

    if cfg!(target_arch = "x86_64") {
        value & u64::from(*MASKS.at(count as usize % 256))
    } else {
        value & !u64::MAX.wrapping_shl(count)
    }
}

/// `count` bits of `src` below bit `end`, which moves down.
#[inline(always)]
fn read_below(src: &[u8], end: &mut isize, count: u32) -> u32 {
    let word = load(src, (*end - REFILLED as isize) >> 3);
    let unread = REFILLED + *end as u32 % 8 - count;
    *end -= count as isize;
    low_bits(word.wrapping_shr(unread), count) as u32
}

/// The offset that `value` stands for.
#[inline(always)]
pub(crate) fn resolve(repeats: &mut [u32; GROUP], value: u32, literal_len: u32) -> u32 {
    let [.., a, b, c, _] = repeats;
    if value > 3 {
        (*a, *b, *c) = (value - 3, *a, *b);
    } else {
        match value + u32::from(literal_len == 0) {
            1 => {}
            2 => (*a, *b) = (*b, *a),
            3 => (*a, *b, *c) = (*c, *a, *b),
            _ => (*a, *b, *c) = (a.saturating_sub(1), *a, *b),
        }
    }
    *a
}

impl<'a> Reader<'a> {
    /// `count` of them, in a stream that ends below bit `end` of `src`.
    #[inline(always)]
    pub(crate) fn new(
        tables: [&'a Tables; 3],
        (src, end): (&'a [u8], usize),
        count: usize,
        [first, second, third]: [u32; 3],
    ) -> Self {
        let mut bits_left = (end.min(8 * src.len()) as isize).min(8 * src.len() as isize - 1);
        let mut state =
            |kind: usize| read_below(src, &mut bits_left, tables.at(kind).log(kind)) as usize;
        Self {
            repeats: [0, 0, 0, 0, first, second, third, 0],
            tables,
            states: [state(0), state(1), state(2)],
            src,
            bits_left,
            // So that positions do not wrap around.
            left: count.min(u32::MAX as usize),
        }
    }

    pub(crate) fn repeats(&self) -> [u32; 3] {
        let [.., first, second, third, _] = self.repeats;
        [first, second, third]
    }

    /// How many bits of the source are unread. Negative once more were read than it has.
    pub(crate) fn bits_left(&self) -> isize {
        self.bits_left
    }
}

impl Iterator for Reader<'_> {
    type Item = Sequence;

    fn next(&mut self) -> Option<Sequence> {
        self.left = self.left.checked_sub(1)?;
        let row = |kind: usize| self.tables.at(kind).row(kind, *self.states.at(kind));
        let rows = [row(0), row(1), row(2)];
        let (src, bits_left) = (self.src, &mut self.bits_left);
        let mut read = |count| read_below(src, bits_left, count);
        let mut number = |kind: usize| {
            let (count, prefix) = extra_bits_and_prefix((rows.at(kind) >> 32) as u32, kind);
            prefix << count | read(count)
        };
        let (value, match_len) = (number(OFFSET), number(MATCH_LENGTH) + MIN_MATCH);
        let literal_len = number(LITERAL_LENGTH);
        if self.left != 0 {
            for kind in [LITERAL_LENGTH, MATCH_LENGTH, OFFSET] {
                let row = *rows.at(kind);
                *self.states.at_mut(kind) = next_state(row) + read(state_bits(row)) as usize;
            }
        }
        Some(Sequence {
            literal_len,
            match_len,
            offset: resolve(&mut self.repeats, value, literal_len),
        })
    }
}
