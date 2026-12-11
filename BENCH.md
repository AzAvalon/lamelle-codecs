# Benchmarks

How fast lamelle-jpeg decodes slide tiles, against libjpeg-turbo, zune-jpeg, petunia-jpeg and
Bun's JPEG decoder. lamelle-jpeg is not released yet: the native runs measured commit 98bdc3f,
the WebAssembly run commit 88fbc60.
[zstd](#zstd) below: lamelle-zstd against libzstd, ruzstd, petunia-zstd and Bun's zstd decoder.
[JPEG XR](#jpeg-xr) below: lamelle-jxr against jxr, petunia-jpeg-xr, openreadout-jpegxr and jxrlib.

The full tables, one line per measured cell, are
[bench/results/98bdc3f/cells.tsv](bench/results/98bdc3f/cells.tsv) (native) and
[bench/results/88fbc60-wasm/cells.tsv](bench/results/88fbc60-wasm/cells.tsv) (WebAssembly). These numbers come from one
run on dedicated AWS machines and are the reference this page keeps: GitHub's shared runners,
where the benchmark runs on every push to develop ([bench/README.md](bench/README.md)), are
noisier and are never compared with them. Their results stay in each run's job summary and
artifacts, and on the benchmark site.

## How we measured

- **Machines:** x86-64 on an AWS m6a.2xlarge (AMD EPYC 7R13), arm64 on an AWS m7g.2xlarge
  (Graviton3). One test pod per machine, with nothing else running in it. WebAssembly ran under
  Node.js 24.23.0 on the x86-64 machine.
- **Build:** release profile, Rust 1.99.0, with the repository's flags (`.cargo/config.toml`):
  `target-cpu=x86-64-v3` on x86-64, the Graviton2 features on arm64. WebAssembly is
  wasm32-wasip1, built with simd128, with simd128 and relaxed-simd, and with neither.
- **Decoders:** lamelle-jpeg, which picks its vector kernels at run time, and the same capped at
  its scalar code. libjpeg-turbo 3.1.0 through the turbojpeg crate (1.5.1, which builds the copy
  that turbojpeg-sys 1.2.0 bundles), which is how lamelle uses it today, and libjpeg-turbo 3.2.1
  built as a C library (CMake Release) and called from a small C program. zune-jpeg 0.5.15 and petunia-jpeg 0.1.2. Bun's JPEG decoder at commit
  95ba2136 (Rust nightly-2026-11-14, fat LTO, `target-cpu=x86-64-v3` on x86-64).
- **Method:** every decoder decodes each corpus to RGB, into a buffer the caller owns, with all
  the files in memory. The run is pinned to one core whose SMT sibling stays idle. Each
  measurement runs in its own process: two warm-up passes, then 5 timed passes, and the median
  pass counts. A run makes 7 rounds, and each round measures every decoder once, in turn. The
  result is the median of the rounds.
- **Corpora:** tiles taken from public test slides, listed in [bench/README.md](bench/README.md)
  with their SHA-256 in [bench/corpus.tsv](bench/corpus.tsv).
- **Pixels:** before a decoder is timed, its pixels are checked against libjpeg-turbo's.
  lamelle-jpeg (with and without its vector kernels, natively and in WebAssembly), the C build
  of libjpeg-turbo and Bun give the same pixels on every tile. zune-jpeg and petunia-jpeg differ
  on some tiles, by up to 4 levels.

## Results

Megapixels per second, higher is better. In brackets: the speed against libjpeg-turbo through
the crate on the same machine.

### x86-64 (AMD EPYC 7R13)

| Corpus | lamelle-jpeg | lamelle-jpeg, scalar | libjpeg-turbo (crate) | libjpeg-turbo (C) | zune-jpeg | petunia-jpeg | Bun |
|---|---:|---:|---:|---:|---:|---:|---:|
| svs | 695 (x2.09) | 172 (x0.52) | 333 (x1.00) | 331 (x0.99) | 307 (x0.92) | 406 (x1.22) | 624 (x1.87) |
| philips | 1330 (x1.67) | 248 (x0.31) | 797 (x1.00) | 803 (x1.01) | 779 (x0.98) | 904 (x1.14) | 1086 (x1.36) |
| ndpi | 750 (x2.22) | 190 (x0.56) | 338 (x1.00) | 339 (x1.00) | 301 (x0.89) | 376 (x1.11) | 625 (x1.85) |
| bif | 631 (x1.94) | 191 (x0.59) | 325 (x1.00) | 320 (x0.98) | 264 (x0.81) | 349 (x1.07) | 572 (x1.76) |
| rgb | 993 (x2.34) | 443 (x1.04) | 424 (x1.00) | 424 (x1.00) | 526 (x1.24) | 659 (x1.55) | 854 (x2.01) |
| gray | 2554 (x3.29) | 812 (x1.04) | 778 (x1.00) | 784 (x1.01) | 1495 (x1.92) | 2096 (x2.70) | 1624 (x2.09) |
| progressive | 966 (x3.33) | 232 (x0.80) | 290 (x1.00) | 277 (x0.95) | 380 (x1.31) | 455 (x1.57) | 842 (x2.90) |

Built without a target CPU (the x86-64 baseline), lamelle-jpeg still chooses its AVX2 kernels at
run time, and runs x1.68 to x3.30 as fast as libjpeg-turbo (run `x86-64-generic` in the raw
data).

### arm64 (Graviton3)

| Corpus | lamelle-jpeg | lamelle-jpeg, scalar | libjpeg-turbo (crate) | libjpeg-turbo (C) | zune-jpeg | petunia-jpeg | Bun |
|---|---:|---:|---:|---:|---:|---:|---:|
| svs | 470 (x1.98) | 151 (x0.64) | 237 (x1.00) | 236 (x0.99) | 238 (x1.00) | 337 (x1.42) | 406 (x1.71) |
| philips | 810 (x1.54) | 240 (x0.46) | 524 (x1.00) | 523 (x1.00) | 510 (x0.97) | 735 (x1.40) | 728 (x1.39) |
| ndpi | 499 (x2.02) | 131 (x0.53) | 247 (x1.00) | 246 (x1.00) | 217 (x0.88) | 314 (x1.27) | 388 (x1.57) |
| bif | 426 (x1.79) | 126 (x0.53) | 238 (x1.00) | 237 (x1.00) | 183 (x0.77) | 294 (x1.23) | 362 (x1.52) |
| rgb | 716 (x1.79) | 312 (x0.78) | 399 (x1.00) | 398 (x1.00) | 426 (x1.07) | 619 (x1.55) | 590 (x1.48) |
| gray | 1932 (x2.01) | 652 (x0.68) | 963 (x1.00) | 975 (x1.01) | 1338 (x1.39) | 1805 (x1.87) | 1387 (x1.44) |
| progressive | 666 (x2.77) | 226 (x0.94) | 240 (x1.00) | 239 (x1.00) | 278 (x1.16) | 359 (x1.50) | 618 (x2.57) |

### WebAssembly (Node.js 24 on the x86-64 machine)

libjpeg-turbo does not run here, so there is no ratio. The relaxed-simd build differs in one
instruction (the colour conversion's Q15 multiply), on inputs where every host gives the same
result, so its pixels are those of the other builds.

| Corpus | lamelle-jpeg, simd128 | lamelle-jpeg, relaxed-simd | lamelle-jpeg, scalar | zune-jpeg | petunia-jpeg |
|---|---:|---:|---:|---:|---:|
| svs | 302 | 306 | 89 | 164 | 219 |
| philips | 504 | 517 | 126 | 323 | 400 |
| ndpi | 317 | 322 | 75 | 164 | 189 |
| bif | 285 | 292 | 71 | 144 | 175 |
| rgb | 434 | 438 | 147 | 256 | 330 |
| gray | 971 | 975 | 401 | 643 | 806 |
| progressive | 412 | 427 | 120 | 145 | 213 |

## More than 8 bits

12-bit DCT and lossless images of 12 and 16 bits, measured at commit 9410993 on the same AWS
machines (`lamelle-codecs-bench wide`, bench/README.md). The only other decoder of these is
libjpeg-turbo: `tj3Decompress12` and `tj3Decompress16` through the turbojpeg crate (libjpeg-turbo
3.1.0), and libjpeg-turbo 3.2.1 built as a C library (CMake Release) and called from a small C
program. Same method as above: one pinned core, 7 rounds of 5 passes, the median. RGB samples
for three-component images, gray for one component. The samples are the same as libjpeg-turbo's
on every corpus. Raw data:
[bench/results/9410993-wide/cells.tsv](bench/results/9410993-wide/cells.tsv).

Corpora: `dct12` (4:2:0), `dct12-444`, `lossless12` and `lossless16` (RGB) are 100 synthetic
images of 256 x 256 each, made with libjpeg-turbo's cjpeg as `tools/make-wide.sh` makes the test
files. `real-dct12`, `real-ll12` and `real-ll16` are gray DICOM images: the pydicom test files
of the `dicom-*` corpora (bench/README.md), and with them images of the NEMA DICOM WG04 test set
(RG2_JPLY, MG1_JPLL, RG2_JPLL, RG1_JPLL), whose terms are not stated, so they are not shared.

Megapixels per second; in brackets, the speed against libjpeg-turbo through the crate.

### x86-64 (AMD EPYC 7R13), more than 8 bits

| Corpus | lamelle-jpeg | lamelle-jpeg, scalar | libjpeg-turbo (crate) | libjpeg-turbo (C) |
|---|---:|---:|---:|---:|
| dct12 | 283 (x2.15) | 209 (x1.58) | 132 (x1.00) | 122 (x0.92) |
| dct12-444 | 259 (x2.34) | 138 (x1.24) | 111 (x1.00) | 102 (x0.92) |
| lossless12 | 93 (x1.41) | 96 (x1.45) | 66 (x1.00) | 68 (x1.03) |
| lossless16 | 78 (x1.23) | 83 (x1.30) | 64 (x1.00) | 65 (x1.02) |
| real-dct12 | 1399 (x3.05) | 609 (x1.33) | 459 (x1.00) | 446 (x0.97) |
| real-ll12 | 263 (x1.60) | 269 (x1.64) | 164 (x1.00) | 166 (x1.01) |
| real-ll16 | 242 (x1.76) | 241 (x1.76) | 137 (x1.00) | 139 (x1.01) |

### arm64 (Graviton3), more than 8 bits

| Corpus | lamelle-jpeg | lamelle-jpeg, scalar | libjpeg-turbo (crate) | libjpeg-turbo (C) |
|---|---:|---:|---:|---:|
| dct12 | 207 (x1.80) | 105 (x0.91) | 115 (x1.00) | 111 (x0.97) |
| dct12-444 | 173 (x1.81) | 72 (x0.76) | 95 (x1.00) | 93 (x0.98) |
| lossless12 | 70 (x1.26) | 71 (x1.29) | 55 (x1.00) | 56 (x1.02) |
| lossless16 | 63 (x1.17) | 64 (x1.19) | 54 (x1.00) | 55 (x1.02) |
| real-dct12 | 899 (x2.21) | 335 (x0.82) | 407 (x1.00) | 409 (x1.00) |
| real-ll12 | 228 (x1.71) | 227 (x1.71) | 133 (x1.00) | 137 (x1.03) |
| real-ll16 | 202 (x1.72) | 201 (x1.72) | 117 (x1.00) | 117 (x1.00) |

Lossless 8-bit (100 synthetic images, RGB), Mpx/s: on x86-64 lamelle-jpeg 102, libjpeg-turbo 69
(crate) and 70 (C), Bun 70; on arm64 lamelle-jpeg 77, libjpeg-turbo 58 (crate and C), Bun 78.

## zstd

How fast lamelle-zstd decodes zstd frames of slides, against libzstd, ruzstd, petunia-zstd and
Bun's zstd decoder. lamelle-zstd is not released yet: the run measured commit ad3e5f8. The full
table is [bench/results/ad3e5f8-zstd/cells.tsv](bench/results/ad3e5f8-zstd/cells.tsv). Like the
JPEG numbers above, they come from one run on dedicated AWS machines and are never compared with
GitHub's runners.

- **Machines:** the same as above: x86-64 on an AWS m6a.2xlarge (AMD EPYC 7R13), arm64 on an AWS
  m7g.2xlarge (Graviton3), one pod per machine. WebAssembly ran under Node.js 24.23.0 on the
  x86-64 machine.
- **Build:** release profile, Rust 1.99.0, the repository's flags (`.cargo/config.toml`).
  WebAssembly is wasm32-wasip1, built with and without simd128.
- **Decoders:** lamelle-zstd, which picks its kernels at run time (assembly and vectors on x86-64
  and aarch64), and the same capped at its portable safe code (`LAMELLE_ZSTD_SIMD=scalar`, the
  code of WebAssembly and of the build without `simd`). libzstd 1.6.0 through the zstd crate
  0.14.5, a reused context. ruzstd 0.9.1 and petunia-zstd 0.1.2, each the latest release, a
  reused decoder. Bun's zstd decoder at commit fdefac45 is a local build, not a crate (Rust
  nightly-2026-11-14, fat LTO, `target-cpu=x86-64-v3` on x86-64), run as an external command;
  the repository's benchmark never builds it.
- **Method:** as for JPEG: each frame of a corpus decoded into a buffer the caller owns, all files
  in memory, one core whose SMT sibling stays idle, one process per measurement, two warm-up
  passes then 7 timed passes (the median counts), 7 rounds (the median of the rounds). The speed
  is in MB of output per second.
- **Corpora:** the two Zeiss CZI SlidePreview subblocks, a 16-bit gray plane of the first at four
  levels, and 199 tiles of 8-bit RGB as libtiff writes them, listed in
  [bench/README.md](bench/README.md#zstd) and [bench/corpus-zstd.tsv](bench/corpus-zstd.tsv).
- **Bytes:** before a decoder is timed, its output is checked against libzstd's. Every decoder,
  Bun's and every WebAssembly build included, gives the same bytes on every frame.

MB of output per second, higher is better. In brackets: the speed against libzstd on the same
machine.

### x86-64 (AMD EPYC 7R13), zstd

| Corpus | lamelle-zstd | lamelle-zstd, portable | libzstd (crate) | ruzstd | petunia-zstd | Bun (local build, not a crate) | lamelle-zstd ÷ Bun |
|---|---:|---:|---:|---:|---:|---:|---:|
| czi-zstd0 | 1434 (x1.39) | 760 (x0.74) | 1031 (x1.00) | 282 (x0.27) | 938 (x0.91) | 1436 (x1.39) | x1.00 |
| czi-zstd1 | 2374 (x1.15) | 1191 (x0.57) | 2073 (x1.00) | 365 (x0.18) | 1863 (x0.90) | 2391 (x1.15) | x0.99 |
| gray16-l01 | 1572 (x1.29) | 737 (x0.60) | 1220 (x1.00) | 232 (x0.19) | 1097 (x0.90) | 1582 (x1.30) | x0.99 |
| gray16-l03 | 1296 (x1.36) | 664 (x0.70) | 952 (x1.00) | 267 (x0.28) | 865 (x0.91) | 1302 (x1.37) | x0.99 |
| gray16-l03-checksum | 1203 (x1.35) | 637 (x0.72) | 890 (x1.00) | 267 (x0.30) | 863 (x0.97) | 1209 (x1.36) | x1.00 |
| gray16-l09 | 1356 (x1.35) | 690 (x0.69) | 1005 (x1.00) | 256 (x0.26) | 911 (x0.91) | 1364 (x1.36) | x0.99 |
| gray16-l19 | 1474 (x1.39) | 713 (x0.67) | 1063 (x1.00) | 264 (x0.25) | 952 (x0.90) | 1477 (x1.39) | x1.00 |
| tiff-l3 | 1406 (x1.35) | 696 (x0.67) | 1042 (x1.00) | 246 (x0.24) | 956 (x0.92) | 1406 (x1.35) | x1.00 |
| tiff-l9 | 1435 (x1.38) | 714 (x0.69) | 1041 (x1.00) | 254 (x0.24) | 952 (x0.92) | 1445 (x1.39) | x0.99 |
| tiff-l3-checksum | 1350 (x1.35) | 677 (x0.68) | 998 (x1.00) | 251 (x0.25) | 983 (x0.98) | 1365 (x1.37) | x0.99 |

### arm64 (Graviton3), zstd

| Corpus | lamelle-zstd | lamelle-zstd, portable | libzstd (crate) | ruzstd | petunia-zstd | Bun (local build, not a crate) | lamelle-zstd ÷ Bun |
|---|---:|---:|---:|---:|---:|---:|---:|
| czi-zstd0 | 1154 (x1.30) | 597 (x0.67) | 890 (x1.00) | 226 (x0.25) | 699 (x0.79) | 1159 (x1.30) | x1.00 |
| czi-zstd1 | 2092 (x1.08) | 1146 (x0.59) | 1945 (x1.00) | 300 (x0.15) | 1490 (x0.77) | 1832 (x0.94) | x1.14 |
| gray16-l01 | 1359 (x1.25) | 696 (x0.64) | 1086 (x1.00) | 209 (x0.19) | 904 (x0.83) | 1358 (x1.25) | x1.00 |
| gray16-l03 | 1176 (x1.36) | 592 (x0.68) | 865 (x1.00) | 247 (x0.28) | 746 (x0.86) | 1176 (x1.36) | x1.00 |
| gray16-l03-checksum | 1077 (x1.30) | 570 (x0.69) | 831 (x1.00) | 247 (x0.30) | 743 (x0.90) | 1076 (x1.29) | x1.00 |
| gray16-l09 | 1222 (x1.35) | 618 (x0.68) | 906 (x1.00) | 238 (x0.26) | 780 (x0.86) | 1226 (x1.35) | x1.00 |
| gray16-l19 | 1248 (x1.32) | 636 (x0.67) | 948 (x1.00) | 229 (x0.24) | 801 (x0.84) | 1232 (x1.30) | x1.01 |
| tiff-l3 | 1199 (x1.27) | 630 (x0.67) | 947 (x1.00) | 212 (x0.22) | 790 (x0.83) | 1187 (x1.25) | x1.01 |
| tiff-l9 | 1232 (x1.29) | 645 (x0.67) | 958 (x1.00) | 223 (x0.23) | 802 (x0.84) | 1234 (x1.29) | x1.00 |
| tiff-l3-checksum | 1125 (x1.22) | 615 (x0.67) | 920 (x1.00) | 215 (x0.23) | 809 (x0.88) | 1113 (x1.21) | x1.01 |

On czi-zstd1, a frame of mostly Huffman-coded literals, lamelle-zstd builds its table of literal
pairs from fewer symbols on aarch64 than on x86-64; Bun's decoder does not, and runs at x0.94 of
libzstd there.

### WebAssembly (Node.js on the x86-64 machine), zstd

libzstd does not run here, so there is no ratio to it. lamelle-zstd runs its portable safe code
on WebAssembly (its kernels are x86-64 and aarch64 only); petunia-zstd, which reads its tables
and copies without bounds checks, is still faster.

| Corpus | lamelle-zstd, simd128 | lamelle-zstd, no simd128 | ruzstd | petunia-zstd | lamelle-zstd ÷ petunia-zstd |
|---|---:|---:|---:|---:|---:|
| czi-zstd0 | 529 | 507 | 184 | 630 | x0.84 |
| czi-zstd1 | 889 | 874 | 267 | 1106 | x0.80 |
| gray16-l01 | 519 | 502 | 164 | 658 | x0.79 |
| gray16-l03 | 454 | 436 | 184 | 565 | x0.80 |
| gray16-l03-checksum | 440 | 423 | 184 | 563 | x0.78 |
| gray16-l09 | 468 | 451 | 175 | 588 | x0.80 |
| gray16-l19 | 478 | 467 | 170 | 603 | x0.79 |
| tiff-l3 | 491 | 476 | 174 | 610 | x0.81 |
| tiff-l9 | 500 | 487 | 178 | 618 | x0.81 |
| tiff-l3-checksum | 487 | 472 | 178 | 623 | x0.78 |

## JPEG XR

How fast lamelle-jxr decodes JPEG XR files, against jxr 0.5.3 (the crates it derives from),
petunia-jpeg-xr, openreadout-jpegxr (lamelle's decoder today) and jxrlib. lamelle-jxr is not
released yet: the run measured commit f5036e3. The full table is
[bench/results/f5036e3-jxr/cells.tsv](bench/results/f5036e3-jxr/cells.tsv). Like the numbers
above, they come from one run on dedicated AWS machines.

- **Machines:** x86-64 on an AWS m6a.2xlarge (AMD EPYC 7R13), arm64 on an AWS m7g.2xlarge
  (Graviton3), one pod per machine, one core whose SMT sibling stays idle.
- **Build:** release profile, Rust 1.99.0, the repository's flags (`.cargo/config.toml`). jxrlib:
  a source tree of 4creators/jxrlib built by `bench/jxrlib/build.sh` with gcc -O2 and
  `-march=x86-64-v3` (x86-64) or `-mcpu=native` (arm64).
- **Decoders:** lamelle-jxr, which picks its kernels at run time, and the same capped at its
  scalar code (`LAMELLE_JXR_SIMD=scalar`). jxr 0.5.3 with its rayon pool held to one thread
  (`RAYON_NUM_THREADS=1`), petunia-jpeg-xr 0.1.2 and openreadout-jpegxr 0.4.0, each the latest
  release. jxrlib through `PKImageDecode::Copy`, an external command.
- **Method:** `bench-jxr` (bench/README.md): every file of a corpus in memory, decoded into a
  buffer in the image's own pixel format, one process per measurement, two warm-up passes then 5
  timed passes (the median counts), 9 rounds, the decoders in turn (the median of the rounds).
- **Corpora:** the JXR subblocks of the OpenSlide Zeiss CZI test files (zeiss-*: 54 tiles of
  2056x2464, 58 of 1024x1024, 38 smaller, the BGR48 slide preview) and `JxrEncApp` encodes of a
  tile of one of them (syn-*: sizes 256 to 2048, qualities, overlap 0 and 2, tiles, spatial mode,
  4:2:0 and 4:2:2), listed in [bench/corpus-jxr.tsv](bench/corpus-jxr.tsv).
- **Pixels:** before timing, each decoder's pixels are compared with jxr's. lamelle-jxr gives
  jxr's pixels on every file at every scale, and jxrlib's at full size; petunia-jpeg-xr refuses
  the 4:2:x and some spatial-mode files (their sets are timed on what it decodes).

Milliseconds per image, lower is better. In brackets: the speed against jxrlib on the same
machine.

### x86-64 (AMD EPYC 7R13), JPEG XR, full size

| Corpus | lamelle-jxr | lamelle-jxr@scalar | jxr | petunia-jpeg-xr | openreadout-jpegxr | jxrlib | lamelle ÷ jxr | lamelle ÷ petunia |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| zeiss-2056 (54) | 53.21 (×1.94) | 111.19 (×0.93) | 64.27 (×1.60) | 68.25 (×1.51) | 144.11 (×0.72) | 103.12 (×1.00) | ×1.21 | ×1.28 |
| zeiss-1024 (58) | 11.92 (×1.83) | 23.86 (×0.91) | 14.26 (×1.53) | 13.29 (×1.64) | 29.99 (×0.73) | 21.75 (×1.00) | ×1.20 | ×1.12 |
| zeiss-small (38) | 4.24 (×2.02) | 10.23 (×0.84) | 5.80 (×1.48) | 4.30 (×2.00) | 12.93 (×0.66) | 8.58 (×1.00) | ×1.37 | ×1.01 |
| zeiss-bgr48 (1) | 26.91 (×1.43) | 30.86 (×1.24) | 27.62 (×1.39) | 34.13 (×1.12) | 42.70 (×0.90) | 38.36 (×1.00) | ×1.03 | ×1.27 |
| syn-gray8 (11) | 17.08 (×1.64) | 23.18 (×1.21) | 18.07 (×1.55) | 18.12 (×1.54) | 34.21 (×0.82) | 27.96 (×1.00) | ×1.06 | ×1.06 |
| syn-gray16 (11) | 20.72 (×1.55) | 26.80 (×1.20) | 21.33 (×1.51) | 24.67 (×1.30) | 38.24 (×0.84) | 32.19 (×1.00) | ×1.03 | ×1.19 |
| syn-rgb24 (11) | 35.20 (×1.60) | 54.10 (×1.04) | 39.19 (×1.44) | 40.12 (×1.41) | 70.32 (×0.80) | 56.43 (×1.00) | ×1.11 | ×1.14 |
| syn-rgb48 (11) | 59.88 (×1.48) | 78.25 (×1.13) | 62.13 (×1.43) | 73.16 (×1.21) | 101.88 (×0.87) | 88.78 (×1.00) | ×1.04 | ×1.22 |
| syn-chroma (4) | 19.94 (×1.59) | 27.98 (×1.13) | 22.71 (×1.40) | — | 41.31 (×0.77) | 31.69 (×1.00) | ×1.14 | — |

### x86-64, reduced scales (lamelle-jxr, jxr and jxrlib only)

| Corpus | scale | lamelle-jxr | jxr | jxrlib | lamelle ÷ jxrlib | lamelle ÷ jxr |
|---|---|---:|---:|---:|---:|---:|
| zeiss-2056 | 1/4 | 20.36 | 64.06 | 18.30 | ×0.90 | ×3.15 |
| zeiss-2056 | 1/16 | 3.32 | 41.99 | 4.39 | ×1.32 | ×12.66 |
| zeiss-1024 | 1/4 | 3.75 | 5.83 | 3.62 | ×0.97 | ×1.55 |
| zeiss-1024 | 1/16 | 0.62 | 2.07 | 0.83 | ×1.33 | ×3.33 |
| zeiss-small | 1/4 | 1.70 | 2.77 | 1.09 | ×0.64 | ×1.63 |
| zeiss-small | 1/16 | 0.52 | 3.64 | 0.40 | ×0.77 | ×6.98 |
| zeiss-bgr48 | 1/4 | 2.96 | 9.24 | 3.65 | ×1.23 | ×3.12 |
| zeiss-bgr48 | 1/16 | 0.44 | 1.31 | 0.67 | ×1.53 | ×2.98 |
| syn-gray8 | 1/4 | 2.49 | 3.43 | 2.64 | ×1.06 | ×1.38 |
| syn-gray8 | 1/16 | 0.50 | 1.18 | 0.53 | ×1.07 | ×2.39 |
| syn-gray16 | 1/4 | 2.59 | 3.46 | 2.77 | ×1.07 | ×1.33 |
| syn-gray16 | 1/16 | 0.50 | 1.25 | 0.53 | ×1.07 | ×2.51 |
| syn-rgb24 | 1/4 | 6.92 | 15.39 | 6.77 | ×0.98 | ×2.22 |
| syn-rgb24 | 1/16 | 1.25 | 5.33 | 1.21 | ×0.97 | ×4.26 |
| syn-rgb48 | 1/4 | 7.56 | 15.81 | 7.39 | ×0.98 | ×2.09 |
| syn-rgb48 | 1/16 | 1.29 | 5.37 | 1.24 | ×0.96 | ×4.15 |
| syn-chroma | 1/4 | 3.93 | 12.24 | 3.79 | ×0.96 | ×3.11 |
| syn-chroma | 1/16 | 1.22 | 8.73 | 0.66 | ×0.54 | ×7.13 |

### arm64 (Graviton3), JPEG XR, full size

| Corpus | lamelle-jxr | lamelle-jxr@scalar | jxr | petunia-jpeg-xr | openreadout-jpegxr | jxrlib | lamelle ÷ jxr | lamelle ÷ petunia |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| zeiss-2056 (54) | 79.18 (×1.37) | 104.09 (×1.04) | 81.29 (×1.34) | 90.38 (×1.20) | 156.20 (×0.69) | 108.55 (×1.00) | ×1.03 | ×1.14 |
| zeiss-1024 (58) | 17.55 (×1.33) | 22.74 (×1.03) | 17.97 (×1.30) | 17.96 (×1.30) | 33.27 (×0.70) | 23.38 (×1.00) | ×1.02 | ×1.02 |
| zeiss-small (38) | 6.71 (×1.37) | 9.32 (×0.99) | 7.36 (×1.25) | 5.88 (×1.56) | 14.12 (×0.65) | 9.18 (×1.00) | ×1.10 | ×0.88 |
| zeiss-bgr48 (1) | 44.99 (×0.97) | 46.81 (×0.93) | 46.29 (×0.94) | 38.12 (×1.14) | 48.25 (×0.90) | 43.60 (×1.00) | ×1.03 | ×0.85 |
| syn-gray8 (11) | 26.20 (×1.24) | 29.06 (×1.12) | 26.90 (×1.21) | 23.09 (×1.41) | 39.85 (×0.82) | 32.61 (×1.00) | ×1.03 | ×0.88 |
| syn-gray16 (11) | 34.06 (×1.10) | 36.87 (×1.02) | 34.85 (×1.08) | 28.39 (×1.32) | 40.67 (×0.92) | 37.50 (×1.00) | ×1.02 | ×0.83 |
| syn-rgb24 (11) | 52.06 (×1.20) | 60.33 (×1.04) | 53.46 (×1.17) | 51.22 (×1.22) | 79.52 (×0.79) | 62.61 (×1.00) | ×1.03 | ×0.98 |
| syn-rgb48 (11) | 98.91 (×1.03) | 107.30 (×0.95) | 100.87 (×1.01) | 84.04 (×1.22) | 108.53 (×0.94) | 102.28 (×1.00) | ×1.02 | ×0.85 |
| syn-chroma (4) | 31.02 (×1.15) | 34.53 (×1.03) | 32.43 (×1.10) | — | 46.01 (×0.77) | 35.57 (×1.00) | ×1.05 | — |

### arm64, reduced scales

| Corpus | scale | lamelle-jxr | jxr | jxrlib | lamelle ÷ jxrlib | lamelle ÷ jxr |
|---|---|---:|---:|---:|---:|---:|
| zeiss-2056 | 1/4 | 23.73 | 52.29 | 20.47 | ×0.86 | ×2.20 |
| zeiss-2056 | 1/16 | 3.49 | 31.69 | 3.88 | ×1.11 | ×9.08 |
| zeiss-1024 | 1/4 | 4.37 | 6.23 | 3.82 | ×0.88 | ×1.43 |
| zeiss-1024 | 1/16 | 0.67 | 2.16 | 0.77 | ×1.16 | ×3.24 |
| zeiss-small | 1/4 | 2.04 | 2.98 | 1.17 | ×0.57 | ×1.46 |
| zeiss-small | 1/16 | 0.66 | 2.79 | 0.38 | ×0.57 | ×4.23 |
| zeiss-bgr48 | 1/4 | 3.31 | 7.24 | 3.89 | ×1.18 | ×2.19 |
| zeiss-bgr48 | 1/16 | 0.48 | 1.29 | 0.61 | ×1.27 | ×2.68 |
| syn-gray8 | 1/4 | 2.87 | 3.46 | 2.87 | ×1.00 | ×1.21 |
| syn-gray8 | 1/16 | 0.56 | 1.13 | 0.58 | ×1.04 | ×2.02 |
| syn-gray16 | 1/4 | 3.07 | 3.68 | 2.95 | ×0.96 | ×1.20 |
| syn-gray16 | 1/16 | 0.58 | 1.22 | 0.59 | ×1.01 | ×2.11 |
| syn-rgb24 | 1/4 | 8.09 | 13.07 | 7.41 | ×0.92 | ×1.62 |
| syn-rgb24 | 1/16 | 1.41 | 6.65 | 1.12 | ×0.80 | ×4.72 |
| syn-rgb48 | 1/4 | 8.83 | 11.40 | 7.88 | ×0.89 | ×1.29 |
| syn-rgb48 | 1/16 | 1.45 | 4.29 | 1.13 | ×0.78 | ×2.96 |
| syn-chroma | 1/4 | 4.67 | 9.94 | 4.32 | ×0.93 | ×2.13 |
| syn-chroma | 1/16 | 1.36 | 6.24 | 0.68 | ×0.50 | ×4.60 |

Reduced scales are jxr's filter, not jxrlib's: on the Zeiss tiles the two pictures differ by at
most 3 levels of 255. lamelle-jxr's 1/16 is DC-only and keeps no full-size buffer; it is slower
than jxrlib on the small Zeiss tiles and on images with overlap 2 (whose DC is filtered).
