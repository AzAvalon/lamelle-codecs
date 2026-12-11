# lamelle-codecs

[![CI](https://github.com/AzAvalon/lamelle-codecs/actions/workflows/ci.yml/badge.svg?branch=develop)](https://github.com/AzAvalon/lamelle-codecs/actions/workflows/ci.yml)
[![Sanitizers](https://github.com/AzAvalon/lamelle-codecs/actions/workflows/sanitizers.yml/badge.svg?branch=develop)](https://github.com/AzAvalon/lamelle-codecs/actions/workflows/sanitizers.yml)
[![Fuzz](https://github.com/AzAvalon/lamelle-codecs/actions/workflows/fuzz.yml/badge.svg?branch=develop)](https://github.com/AzAvalon/lamelle-codecs/actions/workflows/fuzz.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![MSRV](https://img.shields.io/badge/rustc-1.99%2B-orange.svg)](#support)

Pure-Rust image decoders for [lamelle](https://github.com/AzAvalon/lamelle), the whole-slide
image reader. Each decoder is a crate of its own in `crates/`, built for the tiles of slides:
many small images, decoded into buffers the caller owns, by a decoder that keeps its tables from
one tile to the next.

- **The reference's bytes.** Each decoder gives the bytes of its reference C library
  (libjpeg-turbo, jxrlib through the jxr crates, libzstd). Tests and differential fuzz targets
  check it on real slide tiles.
- **Faster than the reference.** On AWS x86-64 and Graviton3, lamelle-jpeg decodes slide tiles
  x1.5 to x3.3 as fast as libjpeg-turbo, lamelle-zstd x1.1 to x1.4 as fast as libzstd, and
  lamelle-jxr x1.4 to x2.0 as fast as jxrlib at full size ([BENCH.md](BENCH.md)).
- **Untrusted input.** Every file is treated as hostile: sizes are checked before anything is
  allocated, `Limits` bound memory, no input may panic, and fuzz targets, AddressSanitizer,
  MemorySanitizer and Miri run in CI.
- **Safe Rust, but for the kernels.** The only `unsafe` code is the vector kernels of the
  feature `simd` (on by default, chosen at run time), where each block says why it is sound.
  Without the feature, a crate forbids `unsafe` and gives the same bytes, more slowly.
- **Header first.** Each decoder reads the size and the layout of an image without decoding it,
  so that the caller can size its buffer.

## Crates

| Crate | Format | Reads | Reference |
|---|---|---|---|
| [lamelle-jpeg](crates/lamelle-jpeg) | JPEG | baseline, extended, progressive, arithmetic; 8- and 12-bit DCT, lossless of 2 to 16 bits; shared tables (TIFF `JPEGTABLES`), reduced scales, regions | libjpeg-turbo |
| [lamelle-jxr](crates/lamelle-jxr) | JPEG XR (ITU-T T.832) | gray, RGB and BGR of 8 and 16 bits, with or without alpha; tiles, regions, 1/4 and 1/16 scales (Zeiss CZI subblocks) | jxr 0.5.3, jxrlib |
| [lamelle-zstd](crates/lamelle-zstd) | zstd | frames, skippable frames, checksums; the buffer is the window (TIFF and CZI tiles) | libzstd |

The crates are not released yet. Each crate's README gives its API, its limits and where it
differs from its reference.

## Example

This example is copied from [crates/lamelle-zstd/README.md](crates/lamelle-zstd/README.md),
where the doc tests compile it. The other crates follow the same pattern: a `Decoder` kept from
one tile to the next, a header read first, and `decode_into` a buffer of yours.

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

## Features

Every crate has the same two features:

| Feature | Adds |
|---|---|
| `simd` (default) | the vector kernels: SSE2 and AVX2 (with BMI2 for zstd) on x86-64, NEON on aarch64, `simd128` on WebAssembly (JPEG and JPEG XR) |
| `fuzzing` | the entry points of the fuzz targets, not part of the API |

## Support

- Linux (x86-64, aarch64) and macOS (Apple silicon), tested in CI; 32-bit x86 and WebAssembly
  (`wasm32-wasip1`), tested with the portable code.
- Rust 1.99 or later, edition 2024, stable.
- Report a vulnerability as [SECURITY.md](SECURITY.md) explains.

## Documentation

- Each crate's README: its API, its limits, where it differs from its reference. The API docs:
  `cargo doc --open -p <crate>`.
- [BENCH.md](BENCH.md): the reference results on dedicated AWS machines, against the reference
  libraries and the other Rust decoders. [bench/](bench/README.md): how to run the benchmark.
- [Benchmark site](https://azavalon.github.io/lamelle-codecs/): every merge to develop and every
  release, on GitHub's runners.
- `crates/<crate>/fuzz/README.md`: the fuzz targets and how to run them.
- [CONTRIBUTING.md](CONTRIBUTING.md): how to build, test and send changes. Every CI job runs a
  target of the [Makefile](Makefile), so `make <target>` reproduces it.

## Acknowledgements

lamelle-jpeg and lamelle-zstd derive from [Bun](https://github.com/oven-sh/bun)'s JPEG and zstd
decoders, which derive from libjpeg-turbo and zstd. lamelle-jxr derives from the decode path of
the [jxr](https://github.com/frames-sg/jxr) crates. Their origins and licences are listed in
[NOTICE.md](NOTICE.md) and [licenses/](licenses).

## License

MIT or Apache-2.0, at your option. The decoders also carry the notices of the code they derive
from ([NOTICE.md](NOTICE.md), [licenses/](licenses)). Unless you state otherwise, a contribution
you submit is licensed the same way, without any other terms.
