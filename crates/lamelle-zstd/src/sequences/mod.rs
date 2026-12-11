//! The sequences section of a compressed block.

mod descriptions;

use crate::array::At;
use crate::bits::bits_below_mark;
use crate::destination::{Destination, OVERSHOOT};
use crate::error::{Error, Result};
use crate::format::CodeKind;
use crate::literals::LITERALS_PADDING;
use crate::reader::{Entries, Entry, Reader, Sequence, decode_portable};
use crate::tables::{LITERAL_LENGTH, MATCH_LENGTH, OFFSET, Tables};

pub(crate) use descriptions::{predefined_tables, read_rle_table, read_table};

/// How many bytes behind its end a copy of the kernels may read and write.
pub(crate) const CHUNK: usize = 32;

const _: () = assert!(CHUNK == OVERSHOOT && CHUNK == LITERALS_PADDING);
const _: () = assert!(CodeKind::Offset as usize == 1 && CodeKind::MatchLength as usize == 2);

/// Up to so many are not worth more than one at a time.
#[cfg(feature = "simd")]
pub(crate) const FEW_SEQUENCES: usize = 4;

/// Runs `run`, and what is inlined into it, compiled for AVX2 if the processor has it (the
/// tables are written with wider stores). The result is the same.
#[inline(always)]
pub(crate) fn with_avx2<R>(run: impl FnOnce() -> R) -> R {
    #[cfg(feature = "simd")]
    return crate::simd::with_avx2(run);
    #[cfg(not(feature = "simd"))]
    run()
}

/// At `positions` in the literals and on the tape. Returns those behind it. `padded` starts
/// with `literals`.
#[inline(always)]
pub(crate) fn run_one(
    sequence: &Sequence,
    (literal_start, start): (usize, usize),
    [padded, literals]: [&[u8]; 2],
    destination: &mut Destination<'_, '_>,
) -> Result<(usize, usize)> {
    let (literal_len, match_len) = (sequence.literal_len as usize, sequence.match_len as usize);
    let (before, len) = (start - destination.position(), literal_len + match_len);
    destination.check_block_len(before + len)?;
    let ends = (literal_start + literal_len, start + len);
    let literals = literals.get(literal_start..ends.0);
    let literals = literals.filter(|_| sequence.offset != 0);
    let literals = literals.ok_or(Error::CorruptionDetected)?;
    #[cfg(feature = "simd")]
    {
        /// For as much, `memcpy()` is quicker.
        const LONG_LEN: usize = 2 << 10;

        if len < LONG_LEN {
            let padded = padded.get(literal_start..).ok_or(Error::Internal)?;
            if crate::simd::write_sequence(destination.tape(), start, sequence, padded) {
                return Ok(ends);
            }
        }
    }
    let _ = padded;
    destination.write(before, literals, sequence.offset as usize, match_len)?;
    Ok(ends)
}

/// Until the source is used up: in batches, decoded first and then written, as long as they
/// are valid and the quick copies have room, else one by one.
fn run_one_by_one(
    reader: &mut Reader<'_>,
    literals: [&[u8]; 2],
    destination: &mut Destination<'_, '_>,
    kept: &mut KeptEntries,
) -> Result<(usize, usize)> {
    let mut positions = (0, destination.position());
    let mut batch = [Sequence::default(); BATCH];
    // For a few, the entries are not worth making.
    let entries = (reader.left >= BATCH).then(|| kept.of(reader.tables));
    loop {
        let count = match &entries {
            Some(entries) => decode_batch(reader, entries, &mut batch),
            None => {
                let mut count = 0;
                while count < BATCH
                    && reader.bits_left() >= 0
                    && let Some(sequence) = reader.next()
                {
                    *batch.at_mut(count) = sequence;
                    count += 1;
                }
                count
            }
        };
        let decoded = batch.get(..count).unwrap_or_default();
        let written = write_batch(decoded, literals, destination, &mut positions);
        for sequence in decoded.get(written..).unwrap_or_default() {
            positions = run_one(sequence, positions, literals, destination)?;
        }
        if count < BATCH {
            return Ok(positions);
        }
    }
}

/// The entries of the tables of the last blocks, kept from one block and one frame to the next
/// while the tables stay the same.
#[derive(Default)]
pub(crate) struct KeptEntries {
    entries: Option<Box<Entries>>,
    /// By kind: the address of the tables that the entries are of, 0 for none.
    of: [usize; 3],
}

impl KeptEntries {
    /// The tables of `kind` that the block decoder owns change.
    pub(crate) fn forget(&mut self, kind: usize) {
        *self.of.at_mut(kind) = 0;
    }

    /// The entries of `tables`, for the states that they have. Those of a kind whose tables are
    /// the same as last time are kept.
    fn of(&mut self, tables: [&Tables; 3]) -> &Entries {
        let entries = self.entries.get_or_insert_with(|| {
            Box::new(Entries {
                literal_lengths: [Entry::default(); _],
                offsets: [Entry::default(); _],
                match_lengths: [Entry::default(); _],
            })
        });
        for (kind, tables) in [LITERAL_LENGTH, OFFSET, MATCH_LENGTH]
            .into_iter()
            .zip(tables)
        {
            let address = core::ptr::from_ref(tables).addr();
            if *self.of.at(kind) == address {
                continue;
            }
            let to: &mut [Entry] = match kind {
                LITERAL_LENGTH => &mut entries.literal_lengths,
                OFFSET => &mut entries.offsets,
                _ => &mut entries.match_lengths,
            };
            let states = 1usize << tables.log(kind);
            for (state, entry) in to.iter_mut().enumerate().take(states) {
                *entry = Entry::new(tables.row(kind, state), kind);
            }
            *self.of.at_mut(kind) = address;
        }
        entries
    }
}

/// How many sequences are decoded before they are written. Decoding ahead does not change what
/// is written; a block that fails is decoded again to tell why.
const BATCH: usize = 64;

/// Decodes up to `BATCH` sequences into `batch`, as the reader would, while the source is not
/// overread. Returns how many.
#[inline(never)]
fn decode_batch(
    reader: &mut Reader<'_>,
    entries: &Entries,
    batch: &mut [Sequence; BATCH],
) -> usize {
    let src = reader.src;
    let (mut end, mut states, left) = (reader.bits_left, reader.states, reader.left);
    let mut repeats = reader.repeats;
    let most = left.min(BATCH);
    let mut count = 0;
    while count < most && end >= 0 {
        count += 1;
        let has_next = count != left;
        let sequence = decode_portable(
            entries,
            src,
            (&mut end, &mut states),
            has_next,
            &mut repeats,
        );
        *batch.at_mut(count - 1) = sequence;
    }
    (reader.bits_left, reader.states, reader.left, reader.repeats) =
        (end, states, left - count, repeats);
    count
}

/// What a quick copy may write behind its end.
const WIDE: usize = 16;
const _: () = assert!(2 * WIDE <= LITERALS_PADDING);

/// By offset below 16: where each of the first 8 bytes of a match is among the first 8 behind it.
#[expect(clippy::indexing_slicing, reason = "evaluated by the compiler")]
static NEAR: [[u8; 8]; 16] = {
    let (mut all, mut offset) = ([[0; 8]; 16], 1);
    while offset < 16 {
        let mut at = 0;
        while at < 8 {
            all[offset][at] = (at % offset) as u8;
            at += 1;
        }
        offset += 1;
    }
    all
};

/// By offset below 16: its smallest multiple that is at least 8.
#[expect(clippy::indexing_slicing, reason = "evaluated by the compiler")]
static BACK: [u8; 16] = {
    let (mut all, mut offset) = ([8; 16], 1);
    while offset < 16 {
        all[offset] = (offset * 8usize.div_ceil(offset)) as u8;
        offset += 1;
    }
    all
};

/// `N` bytes of `src` from `from` on to `to` on the tape.
#[inline(always)]
fn copy<const N: usize>(tape: &mut [u8], to: usize, src: &[u8], from: usize) {
    if let (Some(piece), Some(target)) = (
        src.get(from..).and_then(<[u8]>::first_chunk::<N>),
        tape.get_mut(to..).and_then(<[u8]>::first_chunk_mut::<N>),
    ) {
        *target = *piece;
    }
}

/// The same within the tape, `from` at least `N` before `to`.
#[inline(always)]
fn copy_within<const N: usize>(tape: &mut [u8], from: usize, to: usize) {
    if let Some((before, after)) = tape.split_at_mut_checked(to)
        && let Some(piece) = before.get(from..).and_then(<[u8]>::first_chunk::<N>)
        && let Some(target) = after.first_chunk_mut::<N>()
    {
        *target = *piece;
    }
}

/// A sequence that the quick copies can write: where its literals are, where it goes.
#[derive(Clone, Copy, Default)]
struct Planned {
    literal_start: usize,
    start: usize,
    literal_len: usize,
    match_len: usize,
    offset: usize,
}

/// Writes `planned`, whose copies fit on the tape and in `padded`.
#[inline(always)]
fn write_planned(tape: &mut [u8], padded: &[u8], planned: Planned) {
    let Planned {
        literal_start,
        start,
        literal_len,
        match_len,
        offset,
    } = planned;
    let ahead = start + literal_len;
    let from = ahead - offset;
    // Most: short, and far enough that the match comes from before the sequence. On arrays,
    // with few bounds to check.
    if literal_len <= WIDE
        && match_len <= WIDE
        && offset >= 2 * WIDE
        && let Some((before, after)) = tape.split_at_mut_checked(start)
        && let Some(window) = after.first_chunk_mut::<{ 2 * WIDE }>()
        && let Some(piece) = padded
            .get(literal_start..)
            .and_then(<[u8]>::first_chunk::<WIDE>)
        && let Some(source) = before.get(from..).and_then(<[u8]>::first_chunk::<WIDE>)
    {
        if let Some(target) = window.first_chunk_mut::<WIDE>() {
            *target = *piece;
        }
        // `literal_len` is at most `WIDE`: always there.
        if let Some(target) = window.get_mut(literal_len..literal_len + WIDE) {
            target.copy_from_slice(source);
        }
        return;
    }
    // The first piece whatever the length: most are not longer.
    copy::<WIDE>(tape, start, padded, literal_start);
    let mut at = WIDE;
    while at < literal_len {
        copy::<{ 2 * WIDE }>(tape, start + at, padded, literal_start + at);
        at += 2 * WIDE;
    }
    if offset >= WIDE {
        copy_within::<WIDE>(tape, from, ahead);
        let mut at = WIDE;
        if offset >= 2 * WIDE {
            while at < match_len {
                copy_within::<{ 2 * WIDE }>(tape, from + at, ahead + at);
                at += 2 * WIDE;
            }
        } else {
            while at < match_len {
                copy_within::<WIDE>(tape, from + at, ahead + at);
                at += WIDE;
            }
        }
    } else {
        // The first 8 repeat the first `offset`, then pieces of 8 from a multiple of the
        // offset back, which is at least 8.
        let first = tape.get(from..).and_then(<[u8]>::first_chunk::<8>);
        let first = first.copied().unwrap_or_default();
        let indices = NEAR.at(offset);
        let pattern: [u8; 8] = core::array::from_fn(|at| *first.at(usize::from(*indices.at(at))));
        if let Some(target) = tape.get_mut(ahead..).and_then(<[u8]>::first_chunk_mut::<8>) {
            *target = pattern;
        }
        let back = usize::from(*BACK.at(offset));
        let mut at = 8;
        while at < match_len {
            copy_within::<8>(tape, ahead + at - back, ahead + at);
            at += 8;
        }
    }
}

/// Writes the first `sequences` as [`run_one`] would, with copies of 16 and 32 bytes (8 for near
/// matches), while they are valid and leave room for that behind them on the tape and in the
/// literals. Returns how many; [`run_one`] runs the next, which does not.
#[inline(never)]
fn write_batch(
    sequences: &[Sequence],
    [padded, literals]: [&[u8]; 2],
    destination: &mut Destination<'_, '_>,
    positions: &mut (usize, usize),
) -> usize {
    debug_assert!(padded.len() <= literals.len() + LITERALS_PADDING);
    let end_max = destination.end();
    let tape = destination.tape();
    let room_end = tape.len().saturating_sub(2 * WIDE).min(end_max);
    let (mut literal_start, mut start) = *positions;
    let mut written = 0;
    for sequence in sequences {
        let (literal_len, match_len) = (sequence.literal_len as usize, sequence.match_len as usize);
        let offset = sequence.offset as usize;
        let ahead = start + literal_len;
        let end_of_sequence = ahead + match_len;
        let literal_end = literal_start + literal_len;
        // `padded` is at most `LITERALS_PADDING` longer than `literals`, which it starts with.
        if end_of_sequence > room_end
            || offset.wrapping_sub(1) >= ahead
            || literal_end + 2 * WIDE > padded.len()
        {
            break;
        }
        let planned = Planned {
            literal_start,
            start,
            literal_len,
            match_len,
            offset,
        };
        write_planned(tape, padded, planned);
        (literal_start, start) = (literal_end, end_of_sequence);
        written += 1;
    }
    *positions = (literal_start, start);
    written
}

/// Runs the `count` sequences in `src[start..]`. Returns how many bytes they wrote, and how many
/// literals they took.
pub(crate) fn run_sequences(
    tables: [&Tables; 3],
    (src, start): (&[u8], usize),
    count: usize,
    (padded, literal_count): (&[u8], usize),
    repeat_offsets: &mut [u32; 3],
    destination: &mut Destination<'_, '_>,
    kept: &mut KeptEntries,
) -> Result<(usize, usize)> {
    debug_assert!(padded.len() <= literal_count + LITERALS_PADDING);
    let literals = [padded, padded.get(..literal_count).ok_or(Error::Internal)?];
    let (end, position) = (bits_below_mark(src, start)?, destination.position());
    let reader = Reader::new(tables, (src, end), count, *repeat_offsets);
    #[cfg(feature = "simd")]
    let (result, mut reader) = match count > FEW_SEQUENCES {
        true => crate::simd::run_sequences(reader, literals, destination),
        false => (None, reader),
    };
    #[cfg(not(feature = "simd"))]
    let (result, mut reader) = (None, reader);
    let result = match result {
        Some(result) => result,
        None => run_one_by_one(&mut reader, literals, destination, kept),
    };
    match (result, reader.bits_left() - 8 * start as isize) {
        (Ok((used_literals, end)), 0) => {
            *repeat_offsets = reader.repeats();
            Ok((end - position, used_literals))
        }
        (Ok(_), 1..) => Err(Error::CorruptionDetected),
        // The error does not depend on what is in front of the stream.
        (Ok(_) | Err(Error::CorruptionDetected | Error::DstSizeTooSmall), _) => {
            let stream = (src.get(start..).ok_or(Error::Internal)?, end - 8 * start);
            let mut reader = Reader::new(tables, stream, count, *repeat_offsets);
            run_one_by_one(&mut reader, literals, destination, kept)?;
            Err(Error::CorruptionDetected)
        }
        (Err(error), _) => Err(error),
    }
}
