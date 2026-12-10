//! The caller's buffer, which the decoder writes to from the start on.

use crate::error::{Error, Result};

/// Longer copies can crawl on Zen 3 and 4: https://sourceware.org/bugzilla/show_bug.cgi?id=30994
const PIECE_LEN: usize = 2048;
/// They do if the target is a few bytes ahead of the source modulo this.
const ALIAS_PERIOD: usize = 4096;

/// A slice that fills from its start. Bytes behind what was written may be overwritten too (the
/// overshoot of the kernels), but count only once written.
pub(crate) struct Output<'a> {
    bytes: &'a mut [u8],
    position: usize,
}

/// The source, target and length of copies that do not overlap, and fill `to..end` with what
/// starts at `from`.
#[inline(always)]
fn pieces(
    mut from: usize,
    mut to: usize,
    end: usize,
) -> impl Iterator<Item = (usize, usize, usize)> {
    core::iter::from_fn(move || {
        let distance = to - from;
        let len = distance.min(end - to).min(PIECE_LEN);
        let piece = (from, to, len);
        // Until it is as long as a piece, the distance doubles.
        if len < distance || len == PIECE_LEN {
            from += len;
        }
        to += len;
        (len != 0).then_some(piece)
    })
}

impl<'a> Output<'a> {
    pub(crate) fn new(bytes: &'a mut [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    /// Goes on at `position`.
    pub(crate) fn resume(bytes: &'a mut [u8], position: usize) -> Self {
        Self {
            position: position.min(bytes.len()),
            bytes,
        }
    }

    #[inline]
    pub(crate) fn written(&self) -> usize {
        self.position
    }

    #[inline]
    pub(crate) fn room(&self) -> usize {
        self.bytes.len() - self.position
    }

    /// Where the room starts, as an address: what is ahead of it gets prefetched.
    pub(crate) fn room_addr(&self) -> usize {
        self.bytes.as_ptr().addr().wrapping_add(self.position)
    }

    #[inline]
    fn write(&mut self, start: usize, bytes: &[u8]) {
        if let Some(to) = self.bytes.get_mut(start..start + bytes.len()) {
            to.copy_from_slice(bytes);
        }
    }

    #[inline(never)]
    fn write_many(&mut self, start: usize, bytes: &[u8]) {
        let address = self.bytes.as_ptr().addr().wrapping_add(start);
        let lead = address.wrapping_sub(bytes.as_ptr().addr()) % ALIAS_PERIOD;
        if !(1..32).contains(&lead) {
            return self.write(start, bytes);
        }
        for (index, piece) in bytes.chunks(PIECE_LEN).enumerate() {
            self.write(start + index * PIECE_LEN, piece);
        }
    }

    /// Writes as many as there is room for, and returns how many.
    #[inline]
    pub(crate) fn append(&mut self, bytes: &[u8]) -> usize {
        let bytes = bytes.get(..self.room()).unwrap_or(bytes);
        self.write_ahead(0, bytes);
        self.position += bytes.len();
        bytes.len()
    }

    /// Behind `ahead` bytes of what was written like this. There has to be room.
    #[inline(always)]
    pub(crate) fn write_ahead(&mut self, ahead: usize, bytes: &[u8]) {
        let start = self.position + ahead;
        if bytes.len() > PIECE_LEN {
            self.write_many(start, bytes);
        } else if !bytes.is_empty() {
            self.write(start, bytes);
        }
    }

    /// The same for `len` bytes, each of which is the one `distance` before it.
    #[inline]
    pub(crate) fn repeat_ahead(&mut self, ahead: usize, distance: usize, len: usize) -> Result<()> {
        let start = self.position + ahead;
        let from = start.checked_sub(distance).filter(|&from| from < start);
        let (from, end) = (from.ok_or(Error::Internal)?, start + len);
        if distance == 1 {
            let byte = *self.bytes.get(from).ok_or(Error::Internal)?;
            (self.bytes.get_mut(start..end).ok_or(Error::Internal)?).fill(byte);
            return Ok(());
        }
        for (from, to, len) in pieces(from, start, end) {
            let (written, room) = self.bytes.split_at_mut_checked(to).ok_or(Error::Internal)?;
            let piece = written.get(from..from + len).ok_or(Error::Internal)?;
            (room.get_mut(..len).ok_or(Error::Internal)?).copy_from_slice(piece);
        }
        Ok(())
    }

    /// Writes `byte` up to `count` times.
    pub(crate) fn append_repeated(&mut self, byte: u8, count: usize) {
        let len = count.min(self.room());
        if let Some(to) = self.bytes.get_mut(self.position..self.position + len) {
            to.fill(byte);
        }
        self.position += len;
    }

    /// The last `len` bytes that were written.
    #[inline]
    pub(crate) fn last_written(&self, len: usize) -> &[u8] {
        let start = self.position - len.min(self.position);
        (self.bytes.get(start..self.position)).unwrap_or_default()
    }

    /// The last `kept` bytes, and the room behind them.
    #[inline]
    pub(crate) fn tape(&mut self, kept: usize) -> &mut [u8] {
        let start = self.position - kept.min(self.position);
        self.bytes.get_mut(start..).unwrap_or_default()
    }

    /// Counts `len` bytes behind what was written, which were written through [`Self::tape`].
    #[inline]
    pub(crate) fn commit(&mut self, len: usize) {
        debug_assert!(len <= self.room());
        self.position += len.min(self.room());
    }
}
