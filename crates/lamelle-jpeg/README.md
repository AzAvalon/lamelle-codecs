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

It reads baseline, extended, progressive, arithmetic-coded and lossless JPEG, with any
sampling factors libjpeg-turbo accepts. Arithmetic-coded lossless (SOF11), and lossless YCbCr
into pixels (its planes decode), are `Error::Unsupported`. It writes RGB, RGBA or gray pixels,
at full size or scaled by 1/8 to 7/8. The colour transform comes from the file's markers, as in libjpeg, or
from you: `ColorTransform::None` takes three components as R, G and B, as Aperio's RGB tiles
need. Coefficients too large for any 8-bit sample (which no encoder writes, and where
libjpeg-turbo's own results differ between processors) give the same pixels on every processor,
as in Bun. A decoder that has decoded a tile allocates nothing for the next tile of the same layout.

Images of more than 8 bits a sample, as DICOM stores them (12-bit DCT, lossless of 9 to 16
bits), decode with `decode_into_u16` into 16-bit samples, the values of libjpeg-turbo's
`tj3Decompress12` and `tj3Decompress16`, at full size. Lossless images of 2 to 8 bits decode
with `decode_into`. `decode_planes_into` gives the components as coded, without upsampling or
colour conversion, as TurboJPEG's `tj3DecompressToYUVPlanes8`.

`read_header` reads the headers only: size, components, sampling, precision, coding, restart
interval and colour markers. Decoding is strict by default: scan data that ends early or is
corrupt is an error, where libjpeg-turbo warns and fills the rest with grey;
`DecodeOptions::with_strict(false)` gives libjpeg-turbo's image. Arithmetic-coded data that ends
early is not an error: encoders leave out its last zero bytes, and the rest decodes from zeros, as
in libjpeg-turbo, which does not warn. So a few hundred bytes of it can make a frame of hundreds
of megapixels, which takes as long to decode as in libjpeg-turbo. `with_max_frame` refuses a
frame larger than the tile you expect, and `Limits` bound the pixels and the memory a decode may
take before anything is allocated. A block of restart segments rebuilt as a stream of its own,
as NDPI and VMS readers do, decodes like any other stream.

All unsafe code is in the `simd` module, the vector kernels (SSE2 and AVX2 chosen at run time,
NEON, WebAssembly SIMD). Build with `default-features = false` for a crate with no unsafe code
at all; the pixels are the same, only slower. On WebAssembly, `-C target-feature=+relaxed-simd`
(with `+simd128`) is a few percent faster where the runtime has it (Chrome, Node.js); the pixels
stay the same on every host.

The sparse inverse DCT follows an idea of [petunia](https://github.com/ymvk/petunia) (MPL-2.0);
no code is copied.

The decoder derives from Bun's JPEG codec, which derives from libjpeg-turbo, so it is based in
part on the work of the Independent JPEG Group. See [NOTICE.md](NOTICE.md).
