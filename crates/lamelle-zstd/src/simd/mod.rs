//! Kernels: the only code of the crate with `unsafe` (feature `simd`). They are Bun's
//! (src/highway/unzstd): assembly for x86-64 (with BMI2 and AVX2) and aarch64, and Rust on raw
//! pointers. They give the bytes and the errors of the safe code of the crate, which stays the
//! reference and the fallback (instruction set `scalar`).
// On a target without kernels (32-bit x86, WebAssembly, others) the dispatch always picks the
// safe code, and what is here goes unused.
#![cfg_attr(
    not(any(target_arch = "x86_64", target_arch = "aarch64")),
    allow(dead_code, unused_variables, unused_imports, unused_macros)
)]

#[cfg(not(miri))]
macro_rules! lines {
    ($($line:expr),* $(,)?) => { concat!($($line, "\n"),*) };
}

#[cfg(target_arch = "x86_64")]
mod checksum;
mod isa;
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
mod literals;
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
mod sequences;
mod tape;

use crate::destination::Destination;
use crate::error::{Error, Result};
use crate::huffman_table::HuffmanTable;
use crate::literals::LITERALS_PADDING;
pub(crate) use crate::reader::load;
use crate::reader::{Reader, Sequence};
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
use crate::sequences::{FEW_SEQUENCES, run_one};
pub(crate) use isa::Isa;
#[cfg(feature = "fuzzing")]
pub(crate) use isa::{available as available_isas, with as with_isa};
use tape::Tape;

/// Whether the kernels run, rather than the safe code.
#[inline(always)]
fn has_kernels() -> bool {
    cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) && Isa::current() != Isa::Scalar
}

/// Whether the processor has BMI1 and BMI2 and they may be used.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn has_bmi2() -> bool {
    Isa::current() == Isa::Avx2
}

/// Whether lookups of Huffman codes are so cheap that more lanes pay.
pub(crate) fn can_split() -> bool {
    match Isa::current() {
        Isa::Scalar => false,
        Isa::Sse2 => cfg!(miri),
        Isa::Avx2 | Isa::Neon => true,
    }
}

/// What a table of Huffman pairs saves and costs (`HuffmanTable::add_pairs`): symbols per byte of
/// codes, in sixteenths, and the cost of a row. On Graviton3 the pairs pay from fewer symbols than
/// with AVX2: a CZI frame of mostly literals (Zstd1, HiLo) decodes 11 % faster with them.
pub(crate) fn pair_costs() -> (usize, usize) {
    match Isa::current() {
        Isa::Avx2 => (25, 11),
        Isa::Neon => (22, 4),
        Isa::Sse2 if cfg!(miri) => (25, 11),
        Isa::Scalar | Isa::Sse2 => (22, 2),
    }
}

/// Asks for the cache line at `at`, which is about to be written. It may be anywhere.
#[inline(always)]
fn prefetch_write(at: *const u8) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: a prefetch does not fault, wherever it points (SSE is part of x86-64).
    unsafe {
        core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>(at.cast());
    }
    #[cfg(all(target_arch = "aarch64", not(miri)))]
    // SAFETY: a prefetch does not fault, wherever it points, and touches no register but its
    // address.
    unsafe {
        core::arch::asm!("prfm pstl1keep, [{0}]", in(reg) at, options(nostack, preserves_flags, readonly));
    }
    let _ = at;
}

/// The same for a cache line that is about to be read.
#[inline(always)]
#[cfg(any(target_arch = "x86_64", miri))]
fn prefetch_read(at: *const u8) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: as above.
    unsafe {
        core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>(at.cast());
    }
    let _ = at;
}

/// Runs `run`, which has to be `#[inline(always)]` as all it calls, compiled a second time for
/// BMI1, BMI2 and LZCNT if they may be used.
#[inline(always)]
fn with_bmi2<R>(run: impl FnOnce() -> R) -> R {
    #[cfg(all(target_arch = "x86_64", not(miri)))]
    if has_bmi2()
        && is_x86_feature_detected!("bmi1")
        && is_x86_feature_detected!("bmi2")
        && is_x86_feature_detected!("lzcnt")
    {
        #[target_feature(enable = "bmi1,bmi2,lzcnt")]
        fn bmi2<R>(run: impl FnOnce() -> R) -> R {
            run()
        }
        // SAFETY: the processor has the three features.
        return unsafe { bmi2(run) };
    }
    out_of_line(run)
}

/// The same with AVX2 too, for wider stores to tables. The result is the same.
#[inline(always)]
pub(crate) fn with_avx2<R>(run: impl FnOnce() -> R) -> R {
    #[cfg(all(target_arch = "x86_64", not(miri)))]
    if Isa::current() == Isa::Avx2
        && is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("bmi1")
        && is_x86_feature_detected!("bmi2")
        && is_x86_feature_detected!("lzcnt")
    {
        #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt")]
        fn avx2<R>(run: impl FnOnce() -> R) -> R {
            run()
        }
        // SAFETY: the processor has the four features.
        return unsafe { avx2(run) };
    }
    out_of_line(run)
}

/// In a function of its own.
#[inline(never)]
fn out_of_line<R>(run: impl FnOnce() -> R) -> R {
    run()
}

/// The literals of a block, as [`HuffmanTable::decode_streams`] decodes them, which has checked
/// the bounds. `None` where the safe code decodes them.
#[inline]
pub(crate) fn decode_literals<const N: usize>(
    table: &HuffmanTable,
    src: &[u8],
    bits: [[usize; N]; 2],
    (out, position): (&mut [u8], usize),
    len: usize,
    lead: usize,
) -> Option<bool> {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    if has_kernels() {
        let tape = (Tape::slice(out), position);
        return Some(table.decode_streams_quickly(src, bits, tape, len, lead));
    }
    let _ = (table, src, bits, out, position, len, lead);
    None
}

/// Writes `sequence` at `position` of `tape` (the history and the room behind it), from
/// `literals`, which a chunk follows, if there is a quick way. Returns whether it did.
#[inline(always)]
pub(crate) fn write_sequence(
    tape: &mut [u8],
    position: usize,
    sequence: &Sequence,
    literals: &[u8],
) -> bool {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    if has_kernels() {
        return Tape::slice(tape).write(position, sequence, literals, &[]);
    }
    let _ = (tape, position, sequence, literals);
    false
}

/// Runs the sequences of `reader` with the kernels, if they run: returns how many literals
/// they took and where they end on the tape, and gives the reader back.
pub(crate) fn run_sequences<'a>(
    reader: Reader<'a>,
    literals: [&[u8]; 2],
    destination: &mut Destination<'_, '_>,
) -> (Option<Result<(usize, usize)>>, Reader<'a>) {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    if has_kernels() {
        let mut sequences = sequences::Sequences::new(reader, destination.position());
        let result = destination.with_overshoot(|it| run_all(&mut sequences, literals, it));
        return (Some(result), sequences.into_reader());
    }
    let _ = (literals, destination);
    (None, reader)
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[inline(always)]
fn run_all(
    sequences: &mut sequences::Sequences<'_>,
    [padded, literals]: [&[u8]; 2],
    destination: &mut Destination<'_, '_>,
) -> Result<(usize, usize)> {
    let (mut last_literals, mut before_last) = ([[0; LITERALS_PADDING]; 2], usize::MAX);
    if padded.len() < literals.len() + LITERALS_PADDING {
        last_literals[0] = *literals.last_chunk().ok_or(Error::Internal)?;
        before_last = literals.len() - LITERALS_PADDING;
    }
    loop {
        let (literal_position, _) = sequences.positions();
        let rest = if literal_position < before_last {
            (padded, 0)
        } else {
            (last_literals.as_flattened(), before_last)
        };
        let end = destination.end();
        let unread = sequences.unread();
        sequences.run(rest, &[], Tape::slice(destination.tape()), end);
        let was_in_vain = sequences.is_idle() && unread - sequences.unread() < FEW_SEQUENCES;
        for _ in 0..if was_in_vain { 8 } else { 1 } {
            let positions = sequences.positions();
            let Some(sequence) = sequences.take() else {
                return Ok(positions);
            };
            run_one(&sequence, positions, [padded, literals], destination)?;
        }
    }
}

/// Does `lane = (lane + word * factors[0]).rotate_left(31) * factors[1]` for some of `stripes`
/// (XXH64). Returns the others.
#[inline]
pub(crate) fn consume_stripes<'a>(
    lanes: &mut [u64; 4],
    factors: [u64; 2],
    stripes: &'a [[u8; 32]],
) -> &'a [[u8; 32]] {
    #[cfg(target_arch = "x86_64")]
    return checksum::consume_stripes(lanes, factors, stripes);
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = (lanes, factors);
        stripes
    }
}

#[cfg(test)]
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
mod tests;
