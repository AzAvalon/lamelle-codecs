//! Frame and block headers.

use crate::bits::load_from;
use crate::bounded::Bounded;
use crate::error::{Error, Result};
use crate::format::{
    BLOCK_HEADER_LEN, BLOCK_LEN_MAX, BlockType, FRAME_MAGIC, SKIPPABLE_MAGIC, WINDOW_LOG_MAX,
    WINDOW_LOG_MIN,
};

const MAGIC_LEN: usize = 4;
/// The magic number and the descriptor, which tells the length of the rest.
const HEADER_PREFIX_LEN: usize = MAGIC_LEN + 1;
const SKIPPABLE_HEADER_LEN: usize = MAGIC_LEN + 4;
/// `ZSTD_CONTENTSIZE_UNKNOWN`
const UNKNOWN_SIZE: u64 = u64::MAX;

#[derive(Clone, Copy)]
pub(crate) struct FrameHeader {
    pub(crate) len: usize,
    pub(crate) content_size: Option<u64>,
    pub(crate) window_size: u64,
    /// As a power of two, rounded up.
    pub(crate) window_log: u32,
    /// 0 if there is none.
    dictionary_id: u32,
    pub(crate) has_checksum: bool,
}

pub(crate) enum Header {
    Frame(FrameHeader),
    Skippable {
        content_len: u32,
    },
    /// It takes more bytes.
    Incomplete,
}

fn is_skippable(magic: u32) -> bool {
    magic & !15 == SKIPPABLE_MAGIC
}

/// The lengths of the window descriptor, the dictionary ID and the content size.
fn field_lens(descriptor: u8) -> [usize; 3] {
    let is_single_segment = descriptor & 0x20 != 0;
    let content_size = match descriptor >> 6 {
        0 => is_single_segment.into(),
        flag => 1 << flag,
    };
    [
        (!is_single_segment).into(),
        1 << (descriptor & 3) >> 1,
        content_size,
    ]
}

#[inline(always)]
fn low_bytes(word: u64, count: u32) -> u64 {
    word & !u64::MAX.unbounded_shl(count.times(8))
}

fn header_len(descriptor: u8) -> usize {
    HEADER_PREFIX_LEN + field_lens(descriptor).into_iter().sum::<usize>()
}

/// Whether `src` is long enough for the header that it would start with if it were a frame, and that of a block.
pub(crate) fn can_hold_headers(src: &[u8]) -> bool {
    (src.get(MAGIC_LEN)).is_some_and(|&it| header_len(it) + BLOCK_HEADER_LEN <= src.len())
}

/// Whether `bytes` start with a magic number, or with as much of one as they hold. There has to be at least one.
pub(crate) fn may_start_frame(bytes: &[u8]) -> bool {
    let missing = u32::MAX.unbounded_shl(8 * bytes.len().min(MAGIC_LEN) as u32);
    let or = |magic: u32| load_from(bytes, 0) as u32 | magic & missing;
    !bytes.is_empty() && (or(FRAME_MAGIC) == FRAME_MAGIC || is_skippable(or(SKIPPABLE_MAGIC)))
}

impl Header {
    #[inline]
    pub(crate) fn read(src: &[u8]) -> Result<Self> {
        let Some((&[m0, m1, m2, m3, descriptor], fields)) = src.split_first_chunk() else {
            if !src.is_empty() && !may_start_frame(src) {
                return Err(Error::PrefixUnknown);
            }
            return Ok(Self::Incomplete);
        };
        let magic = u32::from_le_bytes([m0, m1, m2, m3]);
        if is_skippable(magic) {
            return Ok(match fields {
                &[s1, s2, s3, ..] => Self::Skippable {
                    content_len: u32::from_le_bytes([descriptor, s1, s2, s3]),
                },
                _ => Self::Incomplete,
            });
        }
        if magic != FRAME_MAGIC {
            return Err(Error::PrefixUnknown);
        }
        let len = header_len(descriptor);
        if src.len() < len {
            return Ok(Self::Incomplete);
        }
        if descriptor & 0x08 != 0 {
            return Err(Error::FrameParameterUnsupported);
        }

        let [window_len, id_len, size_len] = field_lens(descriptor);
        let field = |start, len: usize| low_bytes(load_from(fields, start), len as u32);
        let content_size = match size_len {
            0 => None,
            2 => Some(field(window_len + id_len, size_len) + 256),
            _ => Some(field(window_len + id_len, size_len)),
        };
        let window_size = match content_size {
            Some(size) if window_len == 0 => size,
            _ => {
                let descriptor = field(0, window_len);
                let log = (descriptor >> 3) as u32 + WINDOW_LOG_MIN;
                if log > WINDOW_LOG_MAX {
                    return Err(Error::WindowTooLarge);
                }
                (8 + (descriptor & 7)) << (log - 3)
            }
        };
        let window_log = (window_size.checked_next_power_of_two()).map_or(64, u64::trailing_zeros);
        Ok(Self::Frame(FrameHeader {
            len,
            content_size: content_size.filter(|&size| size != UNKNOWN_SIZE),
            window_size,
            window_log,
            dictionary_id: field(window_len, id_len) as u32,
            has_checksum: descriptor & 0x04 != 0,
        }))
    }
}

impl FrameHeader {
    /// Frames that need a dictionary are refused.
    pub(crate) fn check_dictionary(&self) -> Result<()> {
        if self.dictionary_id != 0 {
            return Err(Error::DictionaryWrong);
        }
        Ok(())
    }

    /// `size` is that of the blocks so far.
    pub(crate) fn check_content_size(&self, size: u64, is_complete: bool) -> Result<()> {
        match self.content_size {
            Some(expected) if size > expected || (is_complete && size != expected) => {
                Err(Error::CorruptionDetected)
            }
            _ => Ok(()),
        }
    }

    /// For what a block holds, and for what it decodes to.
    pub(crate) fn block_len_max(&self) -> usize {
        self.window_size.min(BLOCK_LEN_MAX as u64) as usize
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BlockHeader(u32);

impl BlockHeader {
    pub(crate) fn new([b0, b1, b2]: [u8; BLOCK_HEADER_LEN]) -> Result<Self> {
        let is_reserved = b0 >> 1 & 3 == 3;
        if is_reserved {
            return Err(Error::CorruptionDetected);
        }
        Ok(Self(u32::from_le_bytes([b0, b1, b2, 0])))
    }

    pub(crate) fn is_last(self) -> bool {
        self.0 & 1 != 0
    }

    pub(crate) fn block_type(self) -> BlockType {
        match self.0 >> 1 & 3 {
            0 => BlockType::Raw,
            1 => BlockType::Rle,
            _ => BlockType::Compressed,
        }
    }

    /// How many bytes follow the header.
    pub(crate) fn content_len(self) -> usize {
        match self.block_type() {
            BlockType::Rle => 1,
            _ => self.size(),
        }
    }

    /// For an RLE block, how often its byte is repeated.
    pub(crate) fn size(self) -> usize {
        self.0 as usize >> 3
    }
}

/// With the header.
pub(crate) fn skippable_len(content_len: u32) -> Result<usize> {
    let len = content_len.checked_add(SKIPPABLE_HEADER_LEN as u32);
    len.map(|len| len as usize)
        .ok_or(Error::FrameParameterUnsupported)
}

/// The most that the frames of `src` decode to, from the headers of the frames and of their
/// blocks: for each frame, its declared size or, if more, that of its raw and RLE blocks and
/// [`FrameHeader::block_len_max`] for each compressed block. Up to where a header cannot be read,
/// where decoding fails too. Saturates.
pub(crate) fn content_bound(mut src: &[u8]) -> usize {
    let mut bound = 0usize;
    while !src.is_empty() {
        let rest = match Header::read(src) {
            Ok(Header::Skippable { content_len }) => {
                (skippable_len(content_len).ok()).and_then(|len| src.get(len..))
            }
            Ok(Header::Frame(header)) if can_hold_headers(src) => {
                let (len, rest) = frame_bound(&header, src);
                bound = bound.saturating_add(len);
                rest
            }
            _ => None,
        };
        let Some(rest) = rest else { break };
        src = rest;
    }
    bound
}

/// The same for the frame that `frame` starts with, and what follows it if it ends.
fn frame_bound<'s>(header: &FrameHeader, frame: &'s [u8]) -> (usize, Option<&'s [u8]>) {
    let declared = header
        .content_size
        .map_or(0, |it| it.try_into().unwrap_or(usize::MAX));
    let mut blocks = 0usize;
    let mut src = frame.get(header.len..).unwrap_or_default();
    let rest = loop {
        let Some((&block, rest)) = src.split_first_chunk() else {
            break None;
        };
        let Ok(block) = BlockHeader::new(block) else {
            break None;
        };
        let Some(rest) = rest.get(block.content_len()..) else {
            break None;
        };
        src = rest;
        blocks = blocks.saturating_add(match block.block_type() {
            BlockType::Compressed => header.block_len_max(),
            BlockType::Raw | BlockType::Rle => block.size(),
        });
        if block.is_last() {
            // and the checksum
            break src.get(if header.has_checksum { 4 } else { 0 }..);
        }
    };
    (declared.max(blocks), rest)
}

/// The content size that the header of the first frame of `src` declares: `None` if it does not
/// say. A skippable frame has none (`Some(0)`). Only the header has to be there.
///
/// ```
/// // an empty frame that declares its size
/// let frame = [0x28, 0xb5, 0x2f, 0xfd, 0x20, 0x00, 0x01, 0x00, 0x00];
/// assert_eq!(lamelle_zstd::frame_content_size(&frame), Ok(Some(0)));
/// ```
pub fn frame_content_size(src: &[u8]) -> Result<Option<u64>> {
    match Header::read(src)? {
        Header::Frame(header) => Ok(header.content_size),
        Header::Skippable { .. } => Ok(Some(0)),
        Header::Incomplete => Err(Error::SrcSizeWrong),
    }
}
