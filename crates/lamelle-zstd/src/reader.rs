//! Sequences read one by one from their bitstream.

use crate::array::At;
use crate::tables::{
    LITERAL_LENGTH, MATCH_LENGTH, OFFSET, REFILLED, ROWS_MAX, Tables, extra_bits_and_prefix,
    next_state, state_bits,
};

/// How many sequences go together in the kernels.
pub(crate) const GROUP: usize = 8;
pub(crate) const MIN_MATCH: u32 = 3;

#[derive(Clone, Copy, Default)]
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
    /// Without BMI2 (`bzhi`), a load is cheaper than a shift.
    #[expect(clippy::indexing_slicing, reason = "evaluated by the compiler")]
    static MASKS: [u32; 256] = {
        let (mut masks, mut count) = ([0; _], 0);
        while count < 32 {
            masks[count] = (1 << count) - 1;
            count += 1;
        }
        masks
    };

    if cfg!(all(target_arch = "x86_64", not(target_feature = "bmi2"))) {
        value & u64::from(*MASKS.at(count as usize % 256))
    } else {
        // `count` is below 64: `bzhi` with BMI2.
        value & 1u64.wrapping_shl(count).wrapping_sub(1)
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

/// The bits below `end`, from a load that has at least `REFILLED` of them.
struct Bits<'a> {
    src: &'a [u8],
    word: u64,
    /// How many bits of `word` are below `end`.
    avail: u32,
    /// The bit of `src` that is bit 0 of `word`.
    base: isize,
}

impl<'a> Bits<'a> {
    #[inline(always)]
    fn new(src: &'a [u8], end: isize) -> Self {
        let mut bits = Self {
            src,
            word: 0,
            avail: 0,
            base: end,
        };
        bits.refill();
        bits
    }

    /// Where the unread bits end.
    #[inline(always)]
    fn end(&self) -> isize {
        self.base + self.avail as isize
    }

    #[inline(always)]
    fn refill(&mut self) {
        let end = self.end();
        let start = (end - REFILLED as isize) >> 3;
        self.word = load(self.src, start);
        self.base = 8 * start;
        self.avail = (end - self.base) as u32;
    }

    /// Unless `count` bits are there.
    #[inline(always)]
    fn refill_below(&mut self, count: u32) {
        if self.avail < count {
            self.refill();
        }
    }

    /// `count` bits, as `read_below` reads them. There are so many in `word`.
    #[inline(always)]
    fn read(&mut self, count: u32) -> u32 {
        self.avail = self.avail.wrapping_sub(count);
        // `count` is below 32: `bzhi` with BMI2.
        (self.word.wrapping_shr(self.avail) as u32) & 1u32.wrapping_shl(count).wrapping_sub(1)
    }
}

/// A row as [`decode_portable`] reads it, a field at a time.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(crate) struct Entry {
    /// What the extra bits are added to (with the shortest match for a match length).
    base: u32,
    /// What the state bits are added to.
    next: u16,
    state_bits: u8,
    extra_bits: u8,
}

impl Entry {
    #[inline(always)]
    pub(crate) fn new(row: u64, kind: usize) -> Self {
        let (count, prefix) = extra_bits_and_prefix((row >> 32) as u32, kind);
        Self {
            base: (prefix << count) + if kind == MATCH_LENGTH { MIN_MATCH } else { 0 },
            next: next_state(row) as u16,
            state_bits: state_bits(row) as u8,
            extra_bits: count as u8,
        }
    }
}

/// By kind and state.
pub(crate) struct Entries {
    pub(crate) literal_lengths: [Entry; ROWS_MAX],
    pub(crate) offsets: [Entry; ROWS_MAX / 2],
    pub(crate) match_lengths: [Entry; ROWS_MAX],
}

/// What [`decode`] decodes, from the [`Entry`] of each state's row.
#[inline(always)]
pub(crate) fn decode_portable(
    entries: &Entries,
    src: &[u8],
    (end, states): (&mut isize, &mut [usize; 3]),
    has_next: bool,
    repeats: &mut [u32; GROUP],
) -> Sequence {
    let [a, b, c] = *states;
    let literal_length = entries.literal_lengths.at(a);
    let offset = entries.offsets.at(b);
    let match_length = entries.match_lengths.at(c);
    let mut bits = Bits::new(src, *end);
    let number =
        |bits: &mut Bits<'_>, entry: &Entry| entry.base + bits.read(u32::from(entry.extra_bits));
    let value = number(&mut bits, offset);
    bits.refill_below(32);
    let match_len = number(&mut bits, match_length);
    let literal_len = number(&mut bits, literal_length);
    if has_next {
        bits.refill_below(26);
        let next = |bits: &mut Bits<'_>, entry: &Entry| {
            usize::from(entry.next) + bits.read(u32::from(entry.state_bits)) as usize
        };
        let literal_lengths = next(&mut bits, literal_length);
        let match_lengths = next(&mut bits, match_length);
        let offsets = next(&mut bits, offset);
        *states = [literal_lengths, offsets, match_lengths];
    }
    *end = bits.end();
    Sequence {
        literal_len,
        match_len,
        offset: resolve(repeats, value, literal_len),
    }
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

    #[inline(always)]
    fn next(&mut self) -> Option<Sequence> {
        self.left = self.left.checked_sub(1)?;
        let row = |kind: usize| self.tables.at(kind).row(kind, *self.states.at(kind));
        let rows = [row(0), row(1), row(2)];
        let has_next = self.left != 0;
        Some(decode(
            rows,
            self.src,
            (&mut self.bits_left, &mut self.states),
            has_next,
            &mut self.repeats,
        ))
    }
}

/// The sequence of the states' `rows`, and the next states unless it is the last. Moves `end`
/// down by the bits it reads.
#[inline(always)]
pub(crate) fn decode(
    rows: [u64; 3],
    src: &[u8],
    (end, states): (&mut isize, &mut [usize; 3]),
    has_next: bool,
    repeats: &mut [u32; GROUP],
) -> Sequence {
    // The extra bits of a sequence are at most 31 + 16 + 16, its state bits 9 + 8 + 9: a load
    // for the offset, one for the lengths if the offset took more than 24, one for the states.
    // The bits are those `read_below` reads.
    let mut bits = Bits::new(src, *end);
    let number = |bits: &mut Bits<'_>, kind: usize| {
        let (count, prefix) = extra_bits_and_prefix((rows.at(kind) >> 32) as u32, kind);
        prefix << count | bits.read(count)
    };
    let value = number(&mut bits, OFFSET);
    bits.refill_below(32);
    let match_len = number(&mut bits, MATCH_LENGTH) + MIN_MATCH;
    let literal_len = number(&mut bits, LITERAL_LENGTH);
    if has_next {
        bits.refill_below(26);
        for kind in [LITERAL_LENGTH, MATCH_LENGTH, OFFSET] {
            let row = *rows.at(kind);
            *states.at_mut(kind) = next_state(row) + bits.read(state_bits(row)) as usize;
        }
    }
    *end = bits.end();
    Sequence {
        literal_len,
        match_len,
        offset: resolve(repeats, value, literal_len),
    }
}
