# Notice

lamelle-codecs holds pure-Rust image decoders for lamelle. This file records where their code
comes from and the licences that come with it.

## lamelle-jpeg

`crates/lamelle-jpeg` starts from the JPEG codec of Bun:

- Origin: [oven-sh/bun](https://github.com/oven-sh/bun), directory `src/jpeg`, at commit
  `95ba213631dd9d9eacc86daafbfc1c9c89872620` ("image: replace libjpeg-turbo with a JPEG codec
  in Rust (#49024)", 2026-11-15). The first commit of this repository imports those files
  unchanged, so that later fixes in Bun can be compared and ported.
- Licence of Bun: MIT. Bun's repository states it in its `LICENSE.md`, which is kept unchanged
  in [licenses/bun-LICENSE.md](licenses/bun-LICENSE.md); the MIT licence text is in
  [licenses/bun-MIT.txt](licenses/bun-MIT.txt).
- Bun's codec derives from libjpeg-turbo 3.2.0
  ([libjpeg-turbo/libjpeg-turbo](https://github.com/libjpeg-turbo/libjpeg-turbo), commit
  `c85e6b905bf237038faa936dab160ebfc5da0344`, which the source comments refer to). It is
  therefore **based in part on the work of the Independent JPEG Group**. libjpeg-turbo is
  covered by the IJG licence, the Modified (3-clause) BSD licence and the zlib licence:
  [licenses/libjpeg-turbo.txt](licenses/libjpeg-turbo.txt). No libjpeg-turbo code is linked.
- Bun runs the codec's transforms and colour conversions in C++ kernels built on Google
  Highway (Apache-2.0). Those kernels are not part of the imported directory and are not used
  here: lamelle-jpeg has its own Rust versions of them.

### Changes from Bun's codec

- The encoder is removed (`encoder.rs`, `sequential_encoder.rs`, `progressive_encoder.rs`,
  `strips.rs`, `bit_writer.rs`, `segment_writer.rs`, and the encoder parts of `huffman.rs`).
- Bun's internal crates (`bun_alloc`, `bun_core`, `bun_highway`) and `thiserror` are not used.
- It builds on stable Rust: no `hint_prefetch` (the prefetches are dropped) and no
  `vec_fallible_shrink` (only the encoder used it).
- Blocks of coefficients are stored row by row, not in the interleaved order of the Highway
  kernels.
- The Highway kernels (inverse DCT, YCbCr to RGB) are replaced by Rust code with the same
  arithmetic, which is that of libjpeg-turbo: scalar code (the reference), and vector kernels
  written with `core::arch` (module `simd`, feature `simd`).

## Ideas from other projects

- The sparse inverse DCT (blocks whose coefficients are zero outside the top-left 4 by 4 take a
  shorter transform) follows an idea of petunia (https://github.com/ymvk/petunia, by ymvk,
  MPL-2.0) and of an experimental branch of libjpeg-turbo by the same author as this
  repository. No petunia code is copied: the kernel is our own, and its arithmetic is
  libjpeg-turbo's.

## lamelle-zstd

`crates/lamelle-zstd` starts from the zstd decoder of Bun:

- Origin: [oven-sh/bun](https://github.com/oven-sh/bun), directories `src/zstd/decoder` and
  `src/highway/unzstd` (the decoder's kernels), at commit
  `fdefac45188dcaa74f733f3a967f08578d000f5d` (2026-12-10).
- Licence of Bun: MIT. Bun's `LICENSE.md` at that commit is kept unchanged in
  [licenses/bun-LICENSE-fdefac45.md](licenses/bun-LICENSE-fdefac45.md); the MIT licence text is in
  [licenses/bun-MIT.txt](licenses/bun-MIT.txt).
- Bun's decoder derives from zstd 1.5.7 ([facebook/zstd](https://github.com/facebook/zstd)),
  which is dual-licensed under the BSD licence and the GPLv2. lamelle-zstd takes it under the
  BSD licence: [licenses/zstd-BSD.txt](licenses/zstd-BSD.txt). No zstd code is linked; the
  tests and the fuzz targets use libzstd (the `zstd` crate) as the reference.

### Changes from Bun's decoder

- It builds on stable Rust. Bun's unstable features are replaced: `hint_prefetch` by
  `_mm_prefetch` on x86-64 and `prfm` (stable `asm!`) on aarch64; `fn_align` (64-byte
  alignment of the functions that run the kernels) is dropped; `cold_path`, `cfg_select!` and
  `select_unpredictable` are stable; `Box::try_new_uninit` (`allocator_ext`) is
  `Box::new`; `const_trait_impl` and `maybe_uninit_fill` are no longer needed.
- Only whole inputs into a slice: the streaming decoder, the outputs that grow and the
  dictionaries are removed; the encoder is not imported.
- The tables of the kernels are initialized, and the code that builds them is safe. All
  `unsafe` is in the `simd` module, one operation per block.
- Safe code of its own decodes Huffman streams and sequences (instruction set `scalar`, and
  builds without the feature `simd`): the reference that the kernels are tested against.
- A block that does not fit leaves the decoder as it was, and a prefix of the content can be
  decoded (`decode_prefix_into`).
