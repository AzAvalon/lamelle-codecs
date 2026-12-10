# `bench/`: lamelle-jpeg against other JPEG decoders

This is a separate workspace crate (`lamelle-codecs-bench`, not published), so that the decoders
build without the libraries they are compared with. It holds:

- the benchmark (`lamelle-codecs-bench run`);
- the pixel tests against libjpeg-turbo (`tests/parity.rs`, `make parity`);
- the list of tile corpora (`corpus.tsv`);
- the benchmark site and what builds it (`pages/` and `ci/`, copied from lamelle's).
- the reference runs of [BENCH.md](../BENCH.md) (`results/98bdc3f/cells.tsv`, and
  `results/9410993-wide/cells.tsv` for more than 8 bits), from dedicated machines. They are kept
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

Other builds (libjpeg-turbo's C library through a small C program, an earlier build of a
decoder) join a run as external commands: `--external <id>=<command>`. A command takes
`-reps <n> <files>` and prints `median_ms=<ms>` after two warm-up passes; with `-fnv <files>` it
prints the FNV-1a 64 of each file's RGB pixels, which the run compares with libjpeg-turbo's.
An external's id is `<lib>` or `<lib>@<variant>` (the row's `lib` and `variant`).
`lamelle-codecs-bench external <decoder>` makes the bench binary itself such a command.

## WebAssembly

`make bench-wasm` builds the bench binary for wasm32-wasip1 three times (simd128, simd128 with
relaxed-simd, neither) and runs it under Node.js 24 or newer (`tools/wasi-run.mjs`, no other
runtime or older Node) as external decoders of the native harness: `lamelle-jpeg` (variant `simd`,
`relaxed` for the relaxed-simd build, `scalar` for the build without simd128), `zune-jpeg` and
`petunia-jpeg`, on the same corpora, pixels checked against libjpeg-turbo's hashes. Its rows have
the scenario `rgb wasm32` (a section of its own on the site), results in
`BENCH_WASM_OUT` (default `target/bench-wasm`).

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

Results go to `--out`: `summary.json` (the rows the site reads, in lamelle's row format: `lib`,
`slide` (the corpus), `scenario`, `variant`, and the metrics `ms_per_tile`, `mpx_per_s`,
`x_vs_libjpeg_turbo`, `rss_peak_mib`) and `results.jsonl`.

## Corpora

`corpus.tsv` lists every file with its SHA-256, its size and the slide it was taken from. The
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

## `make` targets

| Target | What |
|---|---|
| `make pull-corpus` | downloads the corpora to `CORPUS_DIR` (default `target/corpus`) and checks them |
| `make bench` | the run, on core `BENCH_CPU`, results in `BENCH_OUT` (default `target/bench`) |
| `make bench-wasm` | the WebAssembly run under Node.js 24, results in `BENCH_WASM_OUT` |
| `make bench-site` | the site of `BENCH_OUT` alone, in `target/site` |
| `make bench-preview` | serves `target/site` on `PORT` (default 18767) |
| `make parity` | the pixel tests, also on the directories of `LAMELLE_JPEG_CORPUS` |

`.github/workflows/bench.yml` runs `make pull-corpus bench` on GitHub's Arm and x86-64 runners,
and `make bench-wasm` on the x86-64 runner, and publishes all three on one site.
