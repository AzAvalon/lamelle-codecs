//! Blocks, and what one leaves for the next.

use crate::destination::Destination;
use crate::error::{Error, Result};
use crate::format::{BlockType, CodeKind, Encoding, INITIAL_REPEAT_OFFSETS, LONG_SEQUENCE_COUNT};
use crate::frame::BlockHeader;
use crate::huffman;
use crate::huffman_table::HuffmanTable;
use crate::literals::{LITERALS_PADDING, LiteralsHeader};
use crate::sequences::{KeptEntries, predefined_tables, read_rle_table, read_table, run_sequences};
use crate::tables::Tables;

/// Where the table is that a block can repeat.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Source {
    #[default]
    None,
    Predefined,
    Own,
}

/// With the padding. They are not worth an allocation.
const FEW_LITERALS: usize = 256;
/// More of them are as long as the padding that they may lack.
const _: () = assert!(FEW_LITERALS >= 2 * LITERALS_PADDING);

/// Asks for memory when a block takes it, and keeps it for the next frames.
#[derive(Default)]
pub(crate) struct BlockDecoder {
    /// At least as long as the literals of a block, and the padding. What is behind those is
    /// left from earlier blocks.
    literals: Vec<u8>,
    huffman: Option<Box<HuffmanTable>>,
    sequences: Option<Box<Tables>>,
    huffman_source: Source,
    /// By [`CodeKind`].
    sequence_sources: [Source; 3],
    repeat_offsets: [u32; 3],
    entries: KeptEntries,
}

fn get_or_allocate<T>(slot: &mut Option<Box<T>>, allocate: fn() -> Box<T>) -> &mut T {
    slot.get_or_insert_with(allocate)
}

/// The number of sequences, and how many bytes it takes.
fn read_sequence_count(section: &[u8]) -> Result<(usize, usize)> {
    match *section {
        [count @ ..0x80, ..] => Ok((count.into(), 1)),
        [high @ 0x80..=0xFE, low, ..] => Ok((usize::from(high - 0x80) << 8 | usize::from(low), 2)),
        [0xFF, low, high, ..] => Ok((
            usize::from(u16::from_le_bytes([low, high])) + LONG_SEQUENCE_COUNT,
            3,
        )),
        _ => Err(Error::SrcSizeWrong),
    }
}

impl BlockDecoder {
    /// All blocks of a frame go with the same state, which starts here.
    pub(crate) fn start_frame(&mut self) {
        self.huffman_source = Source::None;
        self.sequence_sources = [Source::None; 3];
        self.repeat_offsets = INITIAL_REPEAT_OFFSETS;
    }

    /// The last `len` bytes of `src` are what follows `header`. Returns how many it wrote.
    #[inline]
    pub(crate) fn decode(
        &mut self,
        header: BlockHeader,
        src: &[u8],
        len: usize,
        destination: Destination<'_, '_>,
    ) -> Result<usize> {
        let before = src.len().checked_sub(len).ok_or(Error::Internal)?;
        let content = src.get(before..).ok_or(Error::Internal)?;
        match header.block_type() {
            BlockType::Compressed => {
                // A block that fails leaves them as they were, so that it can be decoded again
                // with more room.
                let repeat_offsets = self.repeat_offsets;
                let result = self.decompress(src, len, destination);
                if result.is_err() {
                    self.repeat_offsets = repeat_offsets;
                }
                result
            }
            BlockType::Raw => destination.finish(0, content),
            BlockType::Rle => destination.finish_repeated(content, header.size()),
        }
    }

    /// The block is the last `block_len` bytes of `padded`.
    fn decompress(
        &mut self,
        padded: &[u8],
        block_len: usize,
        mut destination: Destination<'_, '_>,
    ) -> Result<usize> {
        let block = (padded.get(padded.len() - block_len..)).ok_or(Error::Internal)?;
        let has_table = self.huffman_source != Source::None;
        let (len_max, room) = (destination.block_len_max(), destination.room());
        let header = LiteralsHeader::read(block, has_table, len_max, room)?;
        let section = block.get(header.section_len..).ok_or(Error::Internal)?;
        let has_only_literals = section == [0];

        let mut few_literals;
        let literals = match header.in_place(block, FEW_LITERALS) {
            Some(literals) => literals,
            None => {
                let (content, count) = (header.content(block)?, header.count);
                let mut start = padded.len() - block_len + header.section_len - content.len();
                if header.encoding == Encoding::Compressed {
                    let own = get_or_allocate(&mut self.huffman, HuffmanTable::allocate);
                    start += huffman::read_table(own, content)?;
                    own.add_pairs(count, content.len());
                    self.huffman_source = Source::Own;
                }
                let table = self.huffman.as_deref();
                let streams = padded.get(..padded.len() - section.len());
                let decode = |out: &mut [u8], position: usize, lead| {
                    let (streams, table) = streams.zip(table).ok_or(Error::Internal)?;
                    header.decode((streams, start), table, (out, position), lead)
                };
                let (len, next) = (count + LITERALS_PADDING, destination.addr());
                if has_only_literals {
                    return match header.encoding {
                        Encoding::Basic => destination.finish(0, content),
                        Encoding::Rle => destination.finish_repeated(content, count),
                        Encoding::Compressed | Encoding::Repeat => {
                            destination.check_block_len(count)?;
                            let position = destination.position();
                            decode(destination.tape(), position, 0)?;
                            destination.finish(count, &[])
                        }
                    };
                } else if len <= FEW_LITERALS {
                    few_literals = [0; FEW_LITERALS];
                    let out = few_literals.get_mut(..count).ok_or(Error::Internal)?;
                    match header.encoding {
                        Encoding::Basic => out.copy_from_slice(content),
                        Encoding::Rle => out.fill(*content.first().ok_or(Error::Internal)?),
                        _ => decode(out, 0, 0)?,
                    }
                    few_literals.get(..len).ok_or(Error::Internal)?
                } else {
                    let out = &mut self.literals;
                    if out.len() < len {
                        out.try_reserve_exact(len - out.len())?;
                        out.resize(len, 0);
                    }
                    let lead = next.wrapping_sub(out.as_ptr().addr());
                    let out = out.get_mut(..len).ok_or(Error::Internal)?;
                    match header.encoding {
                        Encoding::Rle => {
                            let byte = *content.first().ok_or(Error::Internal)?;
                            (out.get_mut(..count).ok_or(Error::Internal)?).fill(byte);
                        }
                        _ => decode(out, 0, lead)?,
                    }
                    out
                }
            }
        };

        let (count, count_len) = read_sequence_count(section)?;
        let descriptions = section.get(count_len..).ok_or(Error::Internal)?;
        let (mut len, mut used_literals) = (0, 0);
        if count != 0 {
            let (own, sources) = (&mut self.sequences, &mut self.sequence_sources);
            let kept = &mut self.entries;
            let (tables, stream) = select_tables(descriptions, own, sources, kept)?;
            if room == 0 {
                return Err(Error::DstSizeTooSmall);
            }
            let start = padded.len() - stream.len();
            let state = &mut self.repeat_offsets;
            let literals = (literals, header.count);
            (len, used_literals) = run_sequences(
                tables,
                (padded, start),
                count,
                literals,
                state,
                &mut destination,
                kept,
            )?;
        } else if !descriptions.is_empty() {
            return Err(Error::CorruptionDetected);
        }
        let last_literals = literals.get(used_literals..header.count);
        destination.finish(len, last_literals.ok_or(Error::Internal)?)
    }
}

/// Returns where the table of each [`CodeKind`] is, and what follows their descriptions in `src`.
#[inline(always)]
fn select_tables<'t, 's>(
    src: &'s [u8],
    own: &'t mut Option<Box<Tables>>,
    sources: &mut [Source; 3],
    kept: &mut KeptEntries,
) -> Result<([&'t Tables; 3], &'s [u8])> {
    let (&modes, mut src) = src.split_first().ok_or(Error::SrcSizeWrong)?;
    if modes & 3 != 0 {
        return Err(Error::CorruptionDetected);
    }
    let encoding = |shift| Encoding::from_low_bits(modes >> shift);
    let encodings = [encoding(6), encoding(4), encoding(2)];
    for (source, encoding) in sources.iter_mut().zip(&encodings) {
        *source = match encoding {
            Encoding::Basic => Source::Predefined,
            Encoding::Repeat if *source == Source::None => return Err(Error::CorruptionDetected),
            Encoding::Repeat => *source,
            Encoding::Rle | Encoding::Compressed => Source::Own,
        };
    }
    for (&kind, encoding) in CodeKind::ALL.iter().zip(&encodings) {
        let read = match encoding {
            Encoding::Compressed => read_table,
            Encoding::Rle => read_rle_table,
            _ => continue,
        };
        kept.forget(kind as usize);
        let len = read(get_or_allocate(own, Tables::allocate), kind, src)?;
        src = src.get(len..).ok_or(Error::Internal)?;
    }
    let predefined = predefined_tables();
    let tables = |source| match source {
        Source::Own => own.as_deref().ok_or(Error::Internal),
        _ => Ok(predefined),
    };
    let [first, second, third] = *sources;
    Ok(([tables(first)?, tables(second)?, tables(third)?], src))
}
