//! Frames made to cost memory or time give a clean error, and nothing is allocated for what a
//! header declares: windows, content sizes, skippable frames, blocks.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use lamelle_zstd::{DecodeOptions, Decoder, Error, Limits};

thread_local! {
    /// The largest allocation of this thread since the last [`largest_allocation`].
    static LARGEST: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

// SAFETY: allocations are left to `System`.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = LARGEST.try_with(|it| it.set(it.get().max(layout.size())));
        // SAFETY: the caller's promises are passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The largest allocation of `run` on this thread.
fn largest_allocation<T>(run: impl FnOnce() -> T) -> (usize, T) {
    LARGEST.set(0);
    let result = run();
    (LARGEST.get(), result)
}

/// A frame with a window of `2^window_log` bytes and no content size, of `blocks` RLE blocks of
/// `len` bytes `b'x'`.
fn rle_frame(window_log: u8, blocks: usize, len: u32) -> Vec<u8> {
    let mut frame = vec![0x28, 0xB5, 0x2F, 0xFD, 0x00, (window_log - 10) << 3];
    for index in 0..blocks {
        let header = len << 3 | 1 << 1 | u32::from(index + 1 == blocks);
        frame.extend(&header.to_le_bytes()[..3]);
        frame.push(b'x');
    }
    frame
}

#[test]
fn a_large_window_takes_no_memory() {
    // 2 GiB of window for 4 KiB of content: the output is the window.
    let frame = rle_frame(31, 2, 2048);
    let mut out = vec![0; 4096];
    let (largest, result) = largest_allocation(|| Decoder::new().decode_into(&frame, &mut out));
    assert_eq!(result, Ok(4096));
    assert!(out.iter().all(|&it| it == b'x'));
    assert!(largest < 1 << 20, "{largest}");
    // A prefix keeps a copy of the window: refused over the limit.
    let result = Decoder::new().decode_prefix_into(&frame, &mut out[..100]);
    assert_eq!(result, Err(Error::WindowTooLarge));
    let limits = Limits::default().with_max_window_log(31);
    let mut decoder = Decoder::with_options(DecodeOptions::new().with_limits(limits));
    let (largest, result) =
        largest_allocation(|| decoder.decode_prefix_into(&frame, &mut out[..100]));
    assert_eq!(result, Ok(100));
    assert!(largest < 1 << 20, "{largest}");
}

#[test]
fn declared_sizes_take_no_memory() {
    // A content size of 2^60, and a single segment: the window is as large.
    let mut frame = vec![0x28, 0xB5, 0x2F, 0xFD, 0xE0];
    frame.extend((1u64 << 60).to_le_bytes());
    frame.extend([0x01, 0x00, 0x00]);
    let mut out = vec![0; 1000];
    let (largest, result) = largest_allocation(|| Decoder::new().decode_into(&frame, &mut out));
    assert_eq!(result, Err(Error::DstSizeTooSmall));
    assert!(largest < 1 << 20);
    let (largest, result) = largest_allocation(|| Decoder::new().decode_to_vec(&frame, 1 << 20));
    assert_eq!(result, Err(Error::DstSizeTooSmall));
    assert!(largest <= 1 << 20, "{largest}");
    let result = Decoder::new().decode_prefix_into(&frame, &mut out);
    assert_eq!(result, Err(Error::WindowTooLarge));
}

#[test]
fn a_declared_size_over_the_capacity_allocates_nothing() {
    // 16 bytes that declare 1 TiB: refused before the capacity of 1 GiB is allocated.
    let mut frame = vec![0x28, 0xB5, 0x2F, 0xFD, 0xE0];
    frame.extend((1u64 << 40).to_le_bytes());
    frame.extend([0x01, 0x00, 0x00]);
    let (largest, result) = largest_allocation(|| Decoder::new().decode_to_vec(&frame, 1 << 30));
    assert_eq!(result, Err(Error::DstSizeTooSmall));
    assert!(largest < 1 << 20, "{largest}");
    // the same through the limit
    let limits = Limits::default().with_max_output(1 << 30);
    let mut decoder = Decoder::with_options(DecodeOptions::new().with_limits(limits));
    let (largest, result) = largest_allocation(|| decoder.decode_to_vec(&frame, usize::MAX));
    assert_eq!(result, Err(Error::DstSizeTooSmall));
    assert!(largest < 1 << 20, "{largest}");
}

#[test]
fn content_over_the_buffer_and_the_limit_is_refused() {
    // 128 KiB times 1000 of one byte.
    let frame = rle_frame(17, 1000, 128 << 10);
    let mut out = vec![0; 1 << 20];
    assert_eq!(
        Decoder::new().decode_into(&frame, &mut out),
        Err(Error::DstSizeTooSmall)
    );
    assert_eq!(
        Decoder::new().decode_prefix_into(&frame, &mut out),
        Ok(1 << 20)
    );
    let (largest, result) = largest_allocation(|| Decoder::new().decode_to_vec(&frame, 3 << 20));
    assert_eq!(result, Err(Error::DstSizeTooSmall));
    assert!(largest <= 3 << 20, "{largest}");
    let limits = Limits::default().with_max_output(1000);
    let mut decoder = Decoder::with_options(DecodeOptions::new().with_limits(limits));
    let small = rle_frame(17, 1, 1001);
    assert_eq!(
        decoder.decode_into(&small, &mut out),
        Err(Error::DstSizeTooSmall)
    );
    assert_eq!(decoder.decode_prefix_into(&small, &mut out), Ok(1000));
}

#[test]
fn a_prefix_stops_at_the_limit() {
    // 4 KiB of one byte, the limit at 1000: a prefix of 1000 bytes, nothing written behind it
    let frame = rle_frame(17, 2, 2048);
    let limits = Limits::default().with_max_output(1000);
    let mut decoder = Decoder::with_options(DecodeOptions::new().with_limits(limits));
    let mut out = vec![0; 4096];
    assert_eq!(decoder.decode_prefix_into(&frame, &mut out), Ok(1000));
    assert!(out[..1000].iter().all(|&it| it == b'x'));
    assert!(out[1000..].iter().all(|&it| it == 0));
    // the whole content is refused
    assert_eq!(
        decoder.decode_into(&frame, &mut out),
        Err(Error::DstSizeTooSmall)
    );
    assert_eq!(
        decoder.decode_to_vec(&frame, 4096),
        Err(Error::DstSizeTooSmall)
    );
}

#[test]
fn headers_that_cannot_hold_are_refused() {
    let mut out = vec![0; 1000];
    let mut decode = |frame: &[u8]| Decoder::new().decode_into(frame, &mut out);
    // a skippable frame longer than the input, and as long as can be
    let skippable = [0x50, 0x2A, 0x4D, 0x18, 0xF0, 0xFF, 0xFF, 0xFF, 0x00];
    assert_eq!(decode(&skippable), Err(Error::SrcSizeWrong));
    let longest = [0x50, 0x2A, 0x4D, 0x18, 0xFF, 0xFF, 0xFF, 0xFF];
    assert_eq!(decode(&longest), Err(Error::FrameParameterUnsupported));
    // a dictionary, which this decoder does not take
    let dictionary = [0x28, 0xB5, 0x2F, 0xFD, 0x21, 0x07, 0x00, 0x01, 0x00, 0x00];
    assert_eq!(decode(&dictionary), Err(Error::DictionaryWrong));
    // a block that claims more than the input has, and more than a block may hold
    let long_block = [0x28, 0xB5, 0x2F, 0xFD, 0x00, 0x00, 0xF5, 0xFF, 0x0F, 0x00];
    assert_eq!(decode(&long_block), Err(Error::SrcSizeWrong));
    // a reserved block type
    let reserved = [0x28, 0xB5, 0x2F, 0xFD, 0x00, 0x00, 0x07, 0x00, 0x00];
    assert_eq!(decode(&reserved), Err(Error::CorruptionDetected));
}

#[test]
fn many_empty_blocks_end() {
    // 200 000 empty raw blocks, then the last.
    let mut frame = vec![0x28, 0xB5, 0x2F, 0xFD, 0x00, 0x00];
    for _ in 0..200_000 {
        frame.extend([0x00, 0x00, 0x00]);
    }
    frame.extend([0x01, 0x00, 0x00]);
    let mut out = vec![0; 10];
    assert_eq!(Decoder::new().decode_into(&frame, &mut out), Ok(0));
    assert_eq!(Decoder::new().decode_prefix_into(&frame, &mut out), Ok(0));
}

#[test]
fn matches_before_the_start_are_refused() {
    // a compressed block: 1 raw literal "a", one sequence (literal length 0... offset 4 back)
    let frame = [
        0x28, 0xB5, 0x2F, 0xFD, 0x00, 0x00, 0x3D, 0x00, 0x00, 0x08, 0x61, 0x01, 0x54, 0x00, 0x02,
        0x00, 0x04,
    ];
    let mut out = vec![0; 100];
    let result = Decoder::new().decode_into(&frame, &mut out);
    assert!(
        matches!(result, Err(Error::CorruptionDetected)),
        "{result:?}"
    );
}

/// `decode_to_vec` starts from the size of the first frame. When that is 0 (a skippable frame, or
/// an empty frame) and more frames follow, it grows the vector and ends: it used to double 0
/// forever.
#[test]
fn a_first_frame_of_size_0_does_not_stop_decode_to_vec() {
    let hello = [
        0x28, 0xB5, 0x2F, 0xFD, 0x24, 0x05, 0x29, 0x00, 0x00, 0x68, 0x65, 0x6C, 0x6C, 0x6F, 0xA3,
        0x6D, 0x9F, 0x88,
    ];
    let skippable = [0x50, 0x2A, 0x4D, 0x18, 0x00, 0x00, 0x00, 0x00];
    // a single segment of size 0, then the last block: raw, empty
    let empty = [0x28, 0xB5, 0x2F, 0xFD, 0x20, 0x00, 0x01, 0x00, 0x00];
    for first in [&skippable[..], &empty] {
        let frames = [first, &hello].concat();
        assert_eq!(lamelle_zstd::frame_content_size(&frames), Ok(Some(0)));
        assert_eq!(
            Decoder::new().decode_to_vec(&frames, 1 << 20).as_deref(),
            Ok(&b"hello"[..])
        );
        assert_eq!(
            Decoder::new().decode_to_vec(&frames, 4),
            Err(Error::DstSizeTooSmall)
        );
    }
}

/// The headers bound what frames without a size decode to: one vector of that size, not
/// guesses that grow.
#[test]
fn decode_to_vec_allocates_what_the_headers_bound() {
    // 3 frames of 2 RLE blocks of 3000 bytes, a skippable frame in front
    let skippable = [0x50, 0x2A, 0x4D, 0x18, 0x02, 0x00, 0x00, 0x00, 0xAA, 0xBB];
    let frame = rle_frame(17, 2, 3000);
    let frames = [&skippable[..], &frame, &frame, &frame].concat();
    let (largest, result) = largest_allocation(|| Decoder::new().decode_to_vec(&frames, 1 << 30));
    assert_eq!(result, Ok(vec![b'x'; 18000]));
    assert!(largest < 32 << 10, "{largest}");
    let (largest, result) = largest_allocation(|| Decoder::new().decode_to_vec(&frames, 18000));
    assert_eq!(
        result.map(|it| (it.len(), it.capacity())),
        Ok((18000, 18000))
    );
    assert!(largest < 32 << 10, "{largest}");
    assert_eq!(
        Decoder::new().decode_to_vec(&frames, 17999),
        Err(Error::DstSizeTooSmall)
    );
}
