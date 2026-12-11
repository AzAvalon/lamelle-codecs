# lamelle-codecs

Pure-Rust image decoders for [lamelle](https://github.com/AzAvalon/lamelle), the whole-slide
image reader. Each decoder is a crate of its own in `crates/`.

| Crate | Format | Status |
|---|---|---|
| [lamelle-jpeg](crates/lamelle-jpeg) | JPEG (baseline, progressive, arithmetic, 8- and 12-bit DCT, lossless of 2 to 16 bits) | in development |
| [lamelle-jxr](crates/lamelle-jxr) | JPEG XR (ITU-T T.832) | in development |
| [lamelle-zstd](crates/lamelle-zstd) | zstd frames | in development |

The decoders give the same bytes as the reference C libraries (libjpeg-turbo, jxrlib through the
jxr crates, libzstd). Their code is safe Rust, except the vector kernels of the feature `simd`
(on by default), where each `unsafe` block says why it is sound; without the feature, a crate
forbids `unsafe`. Their origins and licences are listed in [NOTICE.md](NOTICE.md).

How fast they are, against the reference libraries and other decoders: [BENCH.md](BENCH.md).

## License

Licensed under either of the [Apache License, Version 2.0](LICENSE-APACHE) or the
[MIT license](LICENSE-MIT), at your option. The decoders also carry the notices of the code they
derive from ([NOTICE.md](NOTICE.md), [licenses/](licenses)).
