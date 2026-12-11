# `bench/`: lamelle-jpeg and lamelle-zstd against other decoders

This is a separate workspace crate (`lamelle-codecs-bench`, not published), so that the decoders
build without the libraries they are compared with. It holds:

- the benchmark (`lamelle-codecs-bench run`), of JPEG tiles and of zstd frames;
- the pixel tests against libjpeg-turbo (`tests/parity.rs`, `make parity`);
- the lists of corpora (`corpus.tsv` for JPEG, `corpus-zstd.tsv` for zstd);
- the benchmark site and what builds it (`pages/` and `ci/`, copied from lamelle's).
- the reference runs of [BENCH.md](../BENCH.md) (`results/98bdc3f/cells.tsv`, and
  `results/9410993-wide/cells.tsv` for more than 8 bits, `results/ad3e5f8-zstd/cells.tsv` for
  zstd), from dedicated machines. They are kept
  apart from the GitHub runners' results: the site never shows them, and the two are never
  compared.

## The decoders

| Id | What |
|---|---|
| `lamelle-jpeg` | this repository, vector kernels chosen at run time |
| `lamelle-jpeg-scalar` | the same, capped at the scalar code (`LAMELLE_JPEG_SIMD=scalar`) |
| `libjpeg-turbo` | libjpeg-turbo through the `turbojpeg` crate, as lamelle builds it (the reference of the pixels) |
| `zune-jpeg` | zune-jpeg, lamelle's pure-Rust decoder today, with lamelle's options |
| `petunia-jpeg` | petunia-jpeg (MPL-2.0; a dependency of this crate only) |

zstd:

| Id | What |
|---|---|
| `lamelle-zstd` | this repository, vector and assembly kernels chosen at run time |
| `lamelle-zstd-scalar` | the same, capped at the scalar code (`LAMELLE_ZSTD_SIMD=scalar`) |
| `libzstd` | libzstd (C) through the `zstd` crate, a reused context (the reference of the bytes) |
| `ruzstd` | ruzstd, a reused `FrameDecoder` |
| `petunia-zstd` | petunia-zstd (MPL-2.0; a dependency of this crate only), a reused decoder |

The competitors are at their latest release on crates.io. Bun's zstd decoder is not a crate: it
joins sandbox and laptop runs only, as an external command built outside the repository.

Other builds (libjpeg-turbo's C library through a small C program, an earlier build of a
decoder) join a run as external commands: `--external <id>=<command>`. A command takes
`-reps <n> <files>` and prints `median_ms=<ms>` after two warm-up passes; with `-fnv <files>` it
prints the FNV-1a 64 of each file's RGB pixels, which the run compares with libjpeg-turbo's.
An external's id is `<lib>` or `<lib>@<variant>` (the row's `lib` and `variant`).
`lamelle-codecs-bench external <decoder>` makes the bench binary itself such a command. zstd
externals (`--zstd-external`) take the same arguments, `.zst` files, and hash each frame's
content; `lamelle-codecs-bench external-zstd <decoder>` is one.

## WebAssembly

`make bench-wasm` builds the bench binary for wasm32-wasip1 three times (simd128, simd128 with
relaxed-simd, neither) and runs it under Node.js 24 or newer (`tools/wasi-run.mjs`, no other
runtime or older Node) as external decoders of the native harness: `lamelle-jpeg` (variant `simd`,
`relaxed` for the relaxed-simd build, `scalar` for the build without simd128), `zune-jpeg` and
`petunia-jpeg`, on the same corpora, pixels checked against libjpeg-turbo's hashes; then
`lamelle-zstd` (`simd`, `scalar`), `ruzstd` and `petunia-zstd` on the zstd corpora, bytes checked
against libzstd's hashes. Its rows have the scenarios `rgb wasm32` and `zstd wasm32`, results in
`BENCH_WASM_OUT` (default `target/bench-wasm`). On WebAssembly lamelle-zstd runs its portable safe
code: the assembly kernels are x86-64 and aarch64 only.

## More than 8 bits

`lamelle-codecs-bench wide --corpus <name>=<dir> ...` times 12-bit DCT and lossless images of 9
to 16 bits: lamelle-jpeg's `decode_into_u16` against libjpeg-turbo's `tj3Decompress12` and
`tj3Decompress16`, the only other decoder of these. RGB samples, both decoders in one process,
each round timing each in turn; the samples are compared first. It prints one JSON row per
decoder and corpus.

## How it measures

- Every decoder decodes each corpus to RGB, into a buffer the caller owns, at full size.
- All the files of a corpus are in memory. A measurement is a child process: two warm-up passes
  over the corpus, then `--reps` timed passes; the child reports the median pass and its peak
  resident memory.
- A run makes `--rounds` rounds; in each round every decoder is measured once, in turn. The
  result is the median of the rounds, with every round kept in `rounds_ms`.
- Before timing, every decoder's pixels are compared with libjpeg-turbo's, tile by tile. A
  difference of lamelle-jpeg fails the run; the others' differences are recorded (`pixels`).
- `make bench` pins the run to one core (`taskset`).
- zstd: the same, every frame of a corpus decoded into a buffer of its content's size (the
  largest one, reused), the decoder reused. Before timing, every decoder's bytes are compared
  with libzstd's, frame by frame, in a poisoned buffer; a difference of lamelle-zstd fails the
  run. The speed is in MB/s of output (`mb_per_s`), the ratio `x_vs_libzstd`, the check `bytes`.
- A row's scenario names its codec and the processor family: `rgb x86_64` (JPEG), `zstd
  aarch64`, `zstd wasm32`; the site has a codec filter.

Results go to `--out`: `summary.json` (the rows the site reads, in lamelle's row format: `lib`,
`slide` (the corpus), `scenario`, `variant`, and the metrics `ms_per_tile`, `mpx_per_s`,
`x_vs_libjpeg_turbo`, `rss_peak_mib`) and `results.jsonl`.

## Corpora

`corpus.tsv` lists every JPEG file with its SHA-256, its size and the slide it was taken from. The
files are in lamelle's slide bucket under `codecs/jpeg/` (`make pull-corpus` downloads and checks
them). The 8-bit corpora come from slides of that bucket only; the `dicom-*` corpora, for
`lamelle-codecs-bench wide`, are the JPEG streams (frame 1) of four DICOM test files of
[pydicom/pylibjpeg-data](https://github.com/pydicom/pylibjpeg-data) (MIT):

| Corpus | Tiles | From |
|---|---|---|
| `svs` | 300 | Aperio CMU-2.svs, level 0, 256 x 256, 4:4:4 |
| `philips` | 100 | Philips-2.tiff, level 0, 512 x 512, 4:2:0 |
| `ndpi` | 30 | Hamamatsu OS-1.ndpi, 32 restart intervals stacked, 4096 x 256 |
| `bif` | 40 | Ventana bif0.bif, level 2, 1024 x 1360 |
| `rgb` | 400 | the svs and philips tiles with an Adobe marker of transform 0 (RGB-coded) |
| `gray` | 100 | the philips tiles, `jpegtran -grayscale` (lossless) |
| `progressive` | 100 | the philips tiles, `jpegtran -progressive` (lossless) |
| `dicom-dct12` | 1 | JPEGExtended_1s_1f_u_16_12: 12-bit DCT, gray, 256 x 1024 |
| `dicom-ll12` | 1 | JPEGLossless_1s_1f_u_16_12: lossless 12-bit, gray, 1024 x 1024 |
| `dicom-ll16` | 2 | JPEGLosslessP14SV1_1s_1f_u_16_16 (800 x 535) and 532_JPEGLossless_VOI (2021 x 2021): lossless 16-bit, gray |

### zstd

`corpus-zstd.tsv` lists the zstd frames the same way, under `codecs/zstd/` of the bucket
(`ZSTD_CORPUS_DIR`, default `target/corpus-zstd`). A corpus is a directory of `.zst` files, one
frame each:

| Corpus | Frames | From |
|---|---|---|
| `czi-zstd0` | 1 | the SlidePreview subblock of Zeiss-5-SlidePreview-Zstd0.czi (a slide of the bucket, from OpenSlide's test data): 4.6 MB of 16-bit BGR, as the slide stores it |
| `czi-zstd1` | 1 | the same of Zeiss-5-SlidePreview-Zstd1-HiLo.czi (bytes split into high and low planes before zstd) |
| `gray16-l01`, `-l03`, `-l09`, `-l19` | 1 | channel 0 of `czi-zstd0` (1.5 MB of 16-bit gray), compressed by libzstd 1.6.0 at levels 1, 3, 9, 19 (one shot: content size in the header) |
| `gray16-l03-checksum` | 1 | the same at level 3, with a checksum |
| `tiff-l3`, `tiff-l9` | 199 | 8-bit RGB tiles with tissue, decoded from JPEG tiles of `corpus.tsv` (svs 256 x 256, ndpi strips and bif images cut into 256 x 256 and 512 x 512, philips 512 x 512), compressed per tile as libtiff's ZSTD codec writes them: streamed (`ZSTD_initCStream` at the level, `ZSTD_compressStream`, `ZSTD_endStream`), so no content size, no checksum, the level's default window; levels 3 and 9 |
| `tiff-l3-checksum` | 50 | every fourth of those, level 3, with a checksum |

## `make` targets

| Target | What |
|---|---|
| `make pull-corpus` | downloads the corpora to `CORPUS_DIR` (default `target/corpus`), `ZSTD_CORPUS_DIR` (default `target/corpus-zstd`) and `JXR_CORPUS_DIR` (default `target/corpus-jxr`) and checks them; `CODECS=zstd` (or `jpeg`, `jxr`) takes one codec only |
| `make bench` | the run (`BENCH_CORPORA`, `BENCH_ZSTD_CORPORA`), on core `BENCH_CPU`, results in `BENCH_OUT` (default `target/bench`) |
| `make bench-jpeg`, `make bench-zstd` | the run of one codec (`make bench` without the corpora of the other) |
| `make bench-wasm` | the WebAssembly run under Node.js 24, results in `BENCH_WASM_OUT`; `bench-wasm-jpeg` and `bench-wasm-zstd`, one codec |
| `make bench-site` | the site of `BENCH_OUT` alone, in `target/site` |
| `make bench-preview` | serves `target/site` on `PORT` (default 18767) |
| `make parity` | the pixel tests, also on the directories of `LAMELLE_JPEG_CORPUS` |

`.github/workflows/bench.yml` runs one job per crate and runner: `make pull-corpus
CODECS=<codec> bench-<codec>` on GitHub's Arm and x86-64 runners, `bench-wasm-<codec>` on the
x86-64 runner for JPEG and zstd, and `bench-jxr` on both runners. It publishes the JPEG and zstd
jobs on one site.

## JPEG XR (`bench-jxr`)

`make pull-corpus bench-jxr` times lamelle-jxr (and capped at `scalar`), jxr 0.5.3,
petunia-jpeg-xr and openreadout-jpegxr on the corpora of `corpus-jxr.tsv` (R2 `codecs/jxr/`:
subblocks of the OpenSlide Zeiss CZI test files, and `JxrEncApp` encodes of a tile of one of them in
Gray8, Gray16, RGB24, RGB48 and 4:2:x), at full size, 1/4 and 1/16, one core, a child per
measurement, the median of `JXR_BENCH_ROUNDS` rounds. With `JXRLIB_DIR` (a jxrlib source tree),
`jxrlib/build.sh` builds jxrlib's decoder as an external one. Pixels are checked against jxr's
first: lamelle-jxr must match at every scale; the others' differences are recorded. Results:
`cells.tsv` and `results.md` in `JXR_BENCH_OUT` (not yet on the site).
