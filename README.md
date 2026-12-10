# lamelle-codecs

Pure-Rust image decoders for [lamelle](https://github.com/AzAvalon/lamelle), the whole-slide
image reader. Each decoder is a crate of its own in `crates/`.

| Crate | Format | Status |
|---|---|---|
| [lamelle-jpeg](crates/lamelle-jpeg) | JPEG (baseline, progressive, arithmetic, lossless 8-bit) | in development |

The decoders give the same pixels as the reference C libraries, byte for byte, and are written
in safe Rust. Their origins and licences are listed in [NOTICE.md](NOTICE.md).

How fast they are, against libjpeg-turbo and other decoders: [BENCH.md](BENCH.md).

## License

Licensed under either of the [Apache License, Version 2.0](LICENSE-APACHE) or the
[MIT license](LICENSE-MIT), at your option. The decoders also carry the notices of the code they
derive from ([NOTICE.md](NOTICE.md), [licenses/](licenses)).
