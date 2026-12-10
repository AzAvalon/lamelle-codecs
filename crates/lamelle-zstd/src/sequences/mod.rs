//! The sequences section of a compressed block.

mod descriptions;

use crate::bits::bits_below_mark;
use crate::destination::{Destination, OVERSHOOT};
use crate::error::{Error, Result};
use crate::format::CodeKind;
use crate::literals::LITERALS_PADDING;
use crate::reader::{Reader, Sequence};
use crate::tables::Tables;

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

/// Until the source is used up.
fn run_one_by_one(
    reader: &mut Reader<'_>,
    literals: [&[u8]; 2],
    destination: &mut Destination<'_, '_>,
) -> Result<(usize, usize)> {
    let mut positions = (0, destination.position());
    while reader.bits_left() >= 0
        && let Some(sequence) = reader.next()
    {
        positions = run_one(&sequence, positions, literals, destination)?;
    }
    Ok(positions)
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
        None => run_one_by_one(&mut reader, literals, destination),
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
            run_one_by_one(&mut reader, literals, destination)?;
            Err(Error::CorruptionDetected)
        }
        (Err(error), _) => Err(error),
    }
}
