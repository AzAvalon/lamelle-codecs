# lamelle-jpeg

A JPEG decoder in safe Rust that gives the same pixels as libjpeg-turbo, byte for byte. It is
built for the tiles of whole-slide images.

It derives from Bun's JPEG codec, which derives from libjpeg-turbo, and is therefore based in
part on the work of the Independent JPEG Group. See [NOTICE.md](NOTICE.md).

All unsafe code is in the `simd` module, the vector kernels (SSE2, AVX2, NEON, WebAssembly
SIMD). Build with `default-features = false` for a crate with no unsafe code at all.
