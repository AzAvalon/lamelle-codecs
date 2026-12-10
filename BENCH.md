# Benchmarks

How fast lamelle-jpeg decodes slide tiles, against libjpeg-turbo, zune-jpeg, petunia-jpeg and
Bun's JPEG decoder. lamelle-jpeg is not released yet: the native runs measured commit 98bdc3f,
the WebAssembly run commit 88fbc60.
[zstd](#zstd) below: lamelle-zstd against libzstd, ruzstd, petunia-zstd and Bun's zstd decoder.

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
  its scalar code. libjpeg-turbo 3.2.1 through the turbojpeg crate (1.5.1), which is how lamelle
  uses it today, and the same libjpeg-turbo built as a C library (CMake Release) and called from
  a small C program. zune-jpeg 0.5.15 and petunia-jpeg 0.1.2. Bun's JPEG decoder at commit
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
