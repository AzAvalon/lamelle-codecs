//! Where a block goes, and what it can refer to.

use crate::error::{Error, Result};
use crate::frame::FrameHeader;
use crate::output::Output;

/// How many bytes behind the end of a copy it may read and write.
pub(crate) const OVERSHOOT: usize = 32;

/// Without the overshoot.
#[cfg(all(feature = "simd", any(target_arch = "x86_64", target_arch = "aarch64")))]
const STAND_IN_LEN: usize = 2048;

pub(crate) struct Destination<'o, 'a> {
    out: &'o mut Output<'a>,
    frame: &'o FrameHeader,
    /// How many of the last bytes that `out` has written are history.
    history_len: usize,
    /// That of the output, which `out` may stand in for.
    room: usize,
    /// How long the block can get.
    limit: usize,
}

impl<'o, 'a> Destination<'o, 'a> {
    pub(crate) fn new(
        out: &'o mut Output<'a>,
        frame: &'o FrameHeader,
        history_len: usize,
        room: usize,
    ) -> Self {
        Self {
            room,
            limit: frame.block_len_max().min(room),
            out,
            frame,
            history_len,
        }
    }

    pub(crate) fn block_len_max(&self) -> usize {
        self.frame.block_len_max()
    }

    pub(crate) fn room(&self) -> usize {
        self.room
    }

    #[inline]
    pub(crate) fn check_block_len(&self, len: usize) -> Result<()> {
        if len <= self.limit {
            Ok(())
        } else if len > self.room() {
            Err(Error::DstSizeTooSmall)
        } else {
            Err(Error::CorruptionDetected)
        }
    }

    /// Ends the block with `bytes`, behind `len` bytes that were written. Returns its length.
    pub(crate) fn finish(self, len: usize, bytes: &[u8]) -> Result<usize> {
        self.check_block_len(len + bytes.len())?;
        self.out.commit(len);
        Ok(len + self.out.append(bytes))
    }

    /// `content` is that of an RLE block.
    pub(crate) fn finish_repeated(self, content: &[u8], count: usize) -> Result<usize> {
        self.check_block_len(count)?;
        (self.out).append_repeated(*content.first().ok_or(Error::Internal)?, count);
        Ok(count)
    }

    /// Writes a sequence that fits behind the first `len` bytes of the block, and nothing
    /// behind it.
    pub(crate) fn write(
        &mut self,
        len: usize,
        literals: &[u8],
        offset: usize,
        match_len: usize,
    ) -> Result<()> {
        let end = len + literals.len() + match_len;
        if end > self.limit {
            return Err(Error::Internal);
        }
        self.out.write_ahead(len, literals);
        let ahead = len + literals.len();
        if offset > self.history_len + ahead {
            return Err(Error::CorruptionDetected);
        }
        if ahead < end {
            self.out.repeat_ahead(ahead, offset, end - ahead)?;
        }
        Ok(())
    }

    #[cfg(all(feature = "simd", any(target_arch = "x86_64", target_arch = "aarch64")))]
    /// `write` writes the start of the block, and returns something and its end. A short, tight
    /// output gets a stand-in, which has room for the overshoot.
    #[inline(always)]
    pub(crate) fn with_overshoot<T>(
        &mut self,
        write: impl FnOnce(&mut Destination<'_, '_>) -> Result<(T, usize)>,
    ) -> Result<(T, usize)> {
        let is_short = self.history_len == 0 && self.limit <= STAND_IN_LEN;
        if !(is_short && self.limit + OVERSHOOT > self.out.room()) {
            return write(self);
        }
        let mut bytes = [0; STAND_IN_LEN + 2 * OVERSHOOT];
        let bytes = bytes.get_mut(..self.limit + 2 * OVERSHOOT);
        let mut out = Output::new(bytes.ok_or(Error::Internal)?);
        let mut stand_in = Destination::new(&mut out, self.frame, 0, self.room);
        let (other, len) = write(&mut stand_in)?;
        out.commit(len);
        self.out.write_ahead(0, out.last_written(len));
        Ok((other, len))
    }

    /// Where the block starts, as an address, until the output moves.
    pub(crate) fn addr(&self) -> usize {
        self.out.room_addr()
    }

    /// Where the block starts on the [`tape`](Self::tape).
    #[inline]
    pub(crate) fn position(&self) -> usize {
        self.history_len
    }

    /// Where it has to end there.
    #[cfg(all(feature = "simd", any(target_arch = "x86_64", target_arch = "aarch64")))]
    #[inline]
    pub(crate) fn end(&self) -> usize {
        self.history_len + self.limit
    }

    /// The history, and the room behind it.
    #[inline]
    pub(crate) fn tape(&mut self) -> &mut [u8] {
        self.out.tape(self.history_len)
    }
}
