# lamelle-jxr

A pure-Rust JPEG XR (ITU-T T.832) decoder for the tiles of whole-slide images, such as the
subblocks of Zeiss CZI files. It derives from the decode path of the
[jxr](https://github.com/frames-sg/jxr) crates 0.5.3 (MIT OR Apache-2.0, see `NOTICE.md`) and
gives the same pixels, which are jxrlib's at full size.

- Header first: [`read_header`] gives the size, pixel format, sample type, alpha, tiling, overlap
  and bitstream mode without decoding anything.
- Into the caller's buffer, with a stride: [`Decoder::decode_into`] for 8-bit samples,
  [`Decoder::decode_into_u16`] for 9 to 16 bits (BGR48, Gray16, RGBA64).
- A region ([`DecodeOptions::region`]) and reduced scales: 1/4 (DC and low-pass bands) and 1/16
  (DC band), which read and keep only those bands (frequency-mode streams).
- [`Limits`]: the pixels and the memory a decode may take, checked from the headers before the
  decode allocates for the image. Reading the headers (and [`read_header`]) takes memory in
  proportion to the input, not to what the headers declare.
- A [`Decoder`] keeps its working memory between decodes. It never starts a thread: tiles are
  independent, so the caller decodes them in parallel, one `Decoder` per thread.
- Pixel formats: gray, RGB and BGR of 8 and 16 bits, with or without alpha (interleaved or
  planar), any chroma sampling, overlap 0, 1 or 2, spatial or frequency mode, tiled or not.
  Others (1-bit, fixed point, half, float, packed RGB, RGBE, YUV output, CMYK, n-component)
  are refused with [`Error::Unsupported`]: [`read_header`] says `SampleType::Other`.
- Orientation is not applied: the codestream's `ORIENTATION` and the container's spatial
  transformation (rotations, flips) are read but not reported, and the pixels come in coded
  order.
- Untrusted input: checked arithmetic, limits before allocation, an error and never a panic on
  any input (fuzzed).
- Feature `simd` (default): vector kernels (SSE2, AVX2, NEON, WebAssembly `simd128`), chosen at
  run time and capped by the environment variable `LAMELLE_JXR_SIMD` (`scalar`, or `sse2` on x86).
  They give the same pixels as the scalar code. Without the feature the crate has no `unsafe`.

```no_run
use lamelle_jxr::{DecodeOptions, Decoder, Scale};

fn thumbnail(tile: &[u8]) -> lamelle_jxr::Result<Vec<u8>> {
    let mut decoder = Decoder::new();
    let options = DecodeOptions { scale: Scale::Sixteenth, ..DecodeOptions::default() };
    let size = decoder.output_size(tile, &options)?;
    let stride = size.width as usize * size.channels;
    let mut pixels = vec![0; stride * size.height as usize];
    decoder.decode_into(tile, &options, &mut pixels, stride)?;
    Ok(pixels)
}
```

Reduced scales are jxr's: a sample stands for a block (1/4) or a macroblock (1/16), scaled from
the bands it reads. jxrlib's thumbnails use another filter: on Zeiss tiles the two differ by at
most 3 levels of 255.

## Where it differs from jxrlib

- Corrupt streams: lamelle-jxr refuses what breaks the syntax, where jxrlib often decodes on. The
  crafted stream of `tests/data/hostile` (a petunia-jpeg-xr overflow report) codes a coefficient
  whose bits run past the end of its tile packet: lamelle-jxr, like jxr, ends in
  `Error::CorruptData` at that bit; jxrlib reads on into whatever follows the packet and gives
  pixels. T.832 bounds each tile packet by the index table, so a syntax element past its end makes
  the stream non-conforming, and no pixels are right for it.
- A colour image coded as luma alone (`INTERNAL_CLR_FMT` Y-only, jxrlib's `JxrEncApp -d 0`) is
  decoded as jxrlib decodes it; jxr 0.5.3 refuses it.
- Thumbnails (above): another filter than jxrlib's.
