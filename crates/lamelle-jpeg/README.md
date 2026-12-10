# lamelle-jpeg

A JPEG decoder in Rust that gives the same pixels as libjpeg-turbo, byte for byte. It is built
for the tiles of whole-slide images: it decodes into a buffer that you own, takes the tables of
TIFF's JPEGTABLES separately, and reuses its memory from one tile to the next.

```rust,no_run
use lamelle_jpeg::{DecodeOptions, Decoder, PixelFormat};

let tables = std::fs::read("jpegtables.bin")?; // TIFF tag 347, if the file has one
let tile = std::fs::read("tile.jpg")?;

let mut decoder = Decoder::new();
decoder.set_tables(&tables)?;
let header = decoder.read_header(&tile)?;
let (width, height) = header.scaled_size(8);
let stride = width as usize * 3;
let mut pixels = vec![0; stride * height as usize];
decoder.decode_into(&tile, &DecodeOptions::new(PixelFormat::Rgb), &mut pixels, stride)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

It reads baseline, extended, progressive, arithmetic-coded and 8-bit lossless JPEG, with any
sampling factors libjpeg-turbo accepts. It writes RGB, RGBA or gray pixels, at full size or
scaled by 1/8 to 7/8. The colour transform comes from the file's markers, as in libjpeg, or
from you: `ColorTransform::None` takes three components as R, G and B, as Aperio's RGB tiles
need. Coefficients too large for any 8-bit sample (which no encoder writes, and where
libjpeg-turbo's own results differ between processors) give the same pixels on every processor,
as in Bun. A decoder that has decoded a tile allocates nothing for the next tile of the same layout.

All unsafe code is in the `simd` module, the vector kernels (SSE2 and AVX2 chosen at run time,
NEON, WebAssembly SIMD). Build with `default-features = false` for a crate with no unsafe code
at all; the pixels are the same, only slower.

The sparse inverse DCT follows an idea of [petunia](https://github.com/ymvk/petunia) (MPL-2.0);
no code is copied.

The decoder derives from Bun's JPEG codec, which derives from libjpeg-turbo, so it is based in
part on the work of the Independent JPEG Group. See [NOTICE.md](NOTICE.md).
