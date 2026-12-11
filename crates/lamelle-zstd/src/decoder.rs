//! The decoder: tables and buffers kept from one call to the next.

use crate::block::BlockDecoder;
use crate::destination::{Destination, OVERSHOOT};
use crate::error::{Error, Result};
use crate::format::BlockType;
use crate::frame::{
    BlockHeader, FrameHeader, Header, can_hold_headers, content_bound, skippable_len,
};
use crate::options::DecodeOptions;
use crate::output::Output;
use crate::xxhash::XxHash64;

/// How many bytes before the content of a block the block decoder gets (fewer for the first blocks
/// of a frame: the magic number, a header of 2 bytes and the block header make 9). The sequence
/// kernels load up to 56 bytes below where they read: with this, a block with few literals keeps
/// them. A slice of a block and this still counts its bits in an `isize` on 32-bit targets.
const BLOCK_LEAD: usize = 64;

/// Decodes zstd frames into buffers of the caller. One decoder serves many inputs in turn (the
/// tiles of a slide): it keeps its tables, so that decoding allocates nothing once a frame of
/// the same kind has been decoded.
///
/// A `Decoder` is `Send` and `Sync`; give each thread its own.
#[derive(Default)]
pub struct Decoder {
    blocks: BlockDecoder,
    options: DecodeOptions,
    /// The end of the window and a block, for the block that a prefix ends in.
    scratch: Vec<u8>,
}

/// How a frame ended.
enum End {
    /// Its last block, and its checksum.
    Complete,
    /// The output is full ([`Decoder::decode_prefix_into`]).
    Full,
}

impl Decoder {
    /// Checksums verified, the default limits.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_options(options: DecodeOptions) -> Self {
        Self {
            options,
            ..Self::default()
        }
    }

    pub fn options(&self) -> &DecodeOptions {
        &self.options
    }

    pub fn set_options(&mut self, options: DecodeOptions) {
        self.options = options;
    }

    /// Decodes all of `src` into `dst`, and returns how many bytes it wrote. `src` is one or
    /// more frames, among which skippable frames are skipped. Content that does not fit in `dst`
    /// is an error ([`Error::DstSizeTooSmall`]).
    ///
    /// Nothing is allocated for the window, whatever size a frame declares: `dst` is the window.
    /// Bytes of `dst` behind those written may be overwritten too.
    pub fn decode_into(&mut self, src: &[u8], dst: &mut [u8]) -> Result<usize> {
        self.decode(src, dst, false)
    }

    /// Decodes the start of the content of `src` into `dst`, until `dst` is full (or holds
    /// [`crate::Limits::max_output`] bytes) or `src` ends, and returns how many bytes it wrote. What follows is not looked at, and the checksum of a
    /// frame that does not end in `dst` is not verified. For streams cut at a known size, such as
    /// TIFF tiles.
    ///
    /// The block where `dst` fills up is decoded behind a copy of what the frame wrote before it
    /// (at most `dst.len()` bytes): a frame whose window is over
    /// [`crate::Limits::max_window_log`] is refused before that.
    pub fn decode_prefix_into(&mut self, src: &[u8], dst: &mut [u8]) -> Result<usize> {
        self.decode(src, dst, true)
    }

    /// Decodes all of `src` into a new vector of at most `capacity` bytes (and
    /// [`crate::Limits::max_output`]). `src` is decoded once, into a vector as long as the headers
    /// of its frames and blocks allow its content to be (declared sizes, raw and RLE blocks, and
    /// the maximum for a compressed block) up to `capacity`, then truncated. A corrupt block that
    /// would write past that bound is decoded again with all of `capacity`, for the error that
    /// [`Self::decode_into`] gives with it.
    ///
    /// `capacity` is what bounds the memory against a decompression bomb (a few bytes of RLE
    /// blocks declare gigabytes): with untrusted input, pass the most you accept, not
    /// `usize::MAX`.
    pub fn decode_to_vec(&mut self, src: &[u8], capacity: usize) -> Result<Vec<u8>> {
        let most = capacity.min(self.options.limits.max_output);
        // refused before anything is allocated, as `decode_into` refuses it
        if let Ok(Header::Frame(header)) = Header::read(src)
            && can_hold_headers(src)
            && header.check_dictionary().is_ok()
            && header
                .content_size
                .is_some_and(|it| usize::try_from(it).map_or(true, |it| it > most))
        {
            return Err(Error::DstSizeTooSmall);
        }
        // Content fits in the bound; with less room than `most`, only the error can differ.
        let len = content_bound(src).min(most);
        let (mut out, written) = match self.decode_to_new(src, len) {
            Err(Error::DstSizeTooSmall) if len < most => self.decode_to_new(src, most)?,
            result => result?,
        };
        out.truncate(written);
        // compressed blocks that are not full
        if out.capacity() - written > written {
            out.shrink_to_fit();
        }
        Ok(out)
    }

    /// Into a new vector of `len` bytes.
    fn decode_to_new(&mut self, src: &[u8], len: usize) -> Result<(Vec<u8>, usize)> {
        // Allocated zeroed (`calloc`: fresh pages are not written twice), once the allocator
        // has said that it has room, so that a failure is an error.
        Vec::<u8>::new().try_reserve_exact(len)?;
        let mut out = vec![0; len];
        let written = self.decode_into(src, &mut out)?;
        Ok((out, written))
    }

    fn decode(&mut self, mut src: &[u8], dst: &mut [u8], is_prefix: bool) -> Result<usize> {
        let len = dst.len().min(self.options.limits.max_output);
        let mut out = Output::new(dst.get_mut(..len).unwrap_or_default());
        let mut is_first = true;
        while !src.is_empty() && !(is_prefix && out.room() == 0) {
            src = match &Header::read(src) {
                &Ok(Header::Skippable { content_len }) => {
                    (src.get(skippable_len(content_len)?..)).ok_or(Error::SrcSizeWrong)?
                }
                Ok(Header::Incomplete) => return Err(Error::SrcSizeWrong),
                _ if !can_hold_headers(src) => return Err(Error::SrcSizeWrong),
                Ok(Header::Frame(header)) => {
                    is_first = false;
                    match self.decode_frame(header, src, &mut out, is_prefix)? {
                        (rest, End::Complete) => rest,
                        (_, End::Full) => break,
                    }
                }
                Err(Error::PrefixUnknown) if !is_first => return Err(Error::SrcSizeWrong),
                &Err(error) => return Err(error),
            };
        }
        Ok(out.written())
    }

    /// `frame` starts with `header`. Returns what follows it.
    fn decode_frame<'s>(
        &mut self,
        header: &FrameHeader,
        frame: &'s [u8],
        out: &mut Output<'_>,
        is_prefix: bool,
    ) -> Result<(&'s [u8], End)> {
        header.check_dictionary()?;
        if is_prefix && header.window_log > self.options.limits.max_window_log {
            return Err(Error::WindowTooLarge);
        }
        let too_large = |size: u64| usize::try_from(size).map_or(true, |it| it > out.room());
        if !is_prefix && header.content_size.is_some_and(too_large) {
            return Err(Error::DstSizeTooSmall);
        }
        self.blocks.start_frame();
        let mut src = frame.get(header.len..).ok_or(Error::Internal)?;
        let verifies = header.has_checksum && self.options.verify_checksum;
        let mut hash = verifies.then(XxHash64::new);
        let history_start = out.written();
        loop {
            let (block, rest) = src.split_first_chunk().ok_or(Error::SrcSizeWrong)?;
            let block = BlockHeader::new(*block)?;
            let (content, rest) =
                (rest.split_at_checked(block.content_len())).ok_or(Error::SrcSizeWrong)?;
            src = rest;
            if block.block_type() == BlockType::Compressed && content.len() > header.block_len_max()
            {
                return Err(Error::SrcSizeWrong);
            }
            // a raw or RLE block over the maximum, which `decode_into` refuses where it has room
            if is_prefix
                && block.block_type() != BlockType::Compressed
                && block.size() > header.block_len_max()
            {
                return Err(Error::CorruptionDetected);
            }
            let written = out.written() - history_start;
            // the block and the bytes before it, which the bit readers may load. Not the whole
            // frame: they count bits from the start of this slice, and 8 times the length of a
            // frame over 256 MiB overflows `isize` on 32-bit targets.
            let end = frame.len() - rest.len();
            let start = end.saturating_sub(content.len() + BLOCK_LEAD);
            let so_far = frame.get(start..end).ok_or(Error::Internal)?;
            let room = out.room();
            let destination = Destination::new(out, header, written, room);
            let len = match self
                .blocks
                .decode(block, so_far, content.len(), destination)
            {
                Err(Error::DstSizeTooSmall) if is_prefix => {
                    let cut = (block, so_far, content.len());
                    let len = self.decode_cut(header, cut, out, written)?;
                    if out.room() == 0 {
                        return Ok((src, End::Full));
                    }
                    len
                }
                result => result?,
            };
            if let Some(hash) = &mut hash {
                hash.update(out.last_written(len));
            }
            header.check_content_size((out.written() - history_start) as u64, block.is_last())?;
            if block.is_last() {
                break;
            }
            if is_prefix && out.room() == 0 {
                return Ok((src, End::Full));
            }
        }
        if header.has_checksum {
            let (&checksum, rest) = src.split_first_chunk().ok_or(Error::ChecksumWrong)?;
            let is_wrong = |hash: XxHash64| u32::from_le_bytes(checksum) != hash.digest() as u32;
            if hash.is_some_and(is_wrong) {
                return Err(Error::ChecksumWrong);
            }
            src = rest;
        }
        Ok((src, End::Complete))
    }

    /// Decodes a block that does not fit in the room of `out` behind a copy of what the frame
    /// wrote before it, and appends as much as fits. Returns how many bytes that is.
    fn decode_cut(
        &mut self,
        header: &FrameHeader,
        (block, so_far, len): (BlockHeader, &[u8], usize),
        out: &mut Output<'_>,
        written: usize,
    ) -> Result<usize> {
        let content = so_far.get(so_far.len() - len..).ok_or(Error::Internal)?;
        match block.block_type() {
            BlockType::Raw => return Ok(out.append(content)),
            BlockType::Rle => {
                let room = out.room();
                out.append_repeated(*content.first().ok_or(Error::Internal)?, block.size());
                return Ok(room - out.room());
            }
            BlockType::Compressed => {}
        }
        // all that the frame wrote, as `decode_into` and libzstd accept offsets up to there
        let history = written;
        let block_len_max = header.block_len_max();
        let scratch_len = history + block_len_max + OVERSHOOT;
        // Grows only: what an earlier cut left behind the window is written before it is read.
        if self.scratch.len() < scratch_len {
            let more = scratch_len - self.scratch.len();
            self.scratch.try_reserve_exact(more)?;
            self.scratch.resize(scratch_len, 0);
        }
        let scratch = self.scratch.get_mut(..scratch_len).ok_or(Error::Internal)?;
        let (window, _) = scratch.split_at_mut(history);
        window.copy_from_slice(out.last_written(history));
        let mut scratch = Output::resume(scratch, history);
        let destination = Destination::new(&mut scratch, header, history, block_len_max);
        let len = self.blocks.decode(block, so_far, len, destination)?;
        Ok(out.append(scratch.last_written(len)))
    }
}
