# lamelle-zstd

A zstd decoder in Rust that gives the same bytes as libzstd. It is built for the tiles of
whole-slide images: it decodes into a buffer that you own, keeps its tables from one tile to the
next, and allocates nothing for the window that a frame declares.

```rust
use lamelle_zstd::{Decoder, frame_content_size};

// a frame of the 5 bytes "hello", as `zstd` writes it
let tile = [
    0x28, 0xb5, 0x2f, 0xfd, 0x24, 0x05, 0x29, 0x00, 0x00, 0x68, 0x65, 0x6c, 0x6c, 0x6f, 0xa3, 0x6d, 0x9f, 0x88,
];
assert_eq!(frame_content_size(&tile)?, Some(5));
let mut decoder = Decoder::new();
let mut pixels = vec![0; 5];
assert_eq!(decoder.decode_into(&tile, &mut pixels)?, 5);
assert_eq!(pixels, b"hello");
# Ok::<(), lamelle_zstd::Error>(())
```

`decode_into` decodes one or more frames, and skips skippable frames. Content that does not fit
in the buffer is an error. The buffer is the window: a frame that declares a window of 4 MiB and
no size, as libtiff writes them for tiles of 192 KiB, takes no more memory than one of the tile's
size. `decode_prefix_into` decodes the start of the content, up to the end of the buffer, for
streams cut at a known size; there the block that the buffer ends in is decoded behind a copy of
what its frame wrote before it (at most the buffer's size), and `Limits::max_window_log` refuses
larger windows first. `decode_to_vec` returns a vector of at most a given size: with untrusted
input, that size is the bound against a decompression bomb. Checksums are verified where frames
have them (`DecodeOptions` turns that off). Frames that need a dictionary are refused.

All unsafe code is in the `simd` module: the kernels of Bun's decoder, assembly for x86-64 with
BMI2 and AVX2 (chosen at run time) and for aarch64, and Rust on raw pointers. Build with
`default-features = false` for a crate with no unsafe code at all; the bytes are the same, only
slower. Other targets (32-bit, WebAssembly) take the safe code.

The decoder derives from Bun's zstd decoder, which derives from zstd 1.5.7. See
[NOTICE.md](NOTICE.md).
