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
Bun's zstd decoder. lamelle-zstd is not released yet: the run measured commit 50080de. The full
table is [bench/results/50080de-zstd/cells.tsv](bench/results/50080de-zstd/cells.tsv). Like the
JPEG numbers above, they come from one run on dedicated AWS machines and are never compared with
GitHub's runners.

- **Machines:** the same as above: x86-64 on an AWS m6a.2xlarge (AMD EPYC 7R13), arm64 on an AWS
  m7g.2xlarge (Graviton3), one pod per machine. WebAssembly ran under Node.js 24.23.0 on the
  x86-64 machine.
- **Build:** release profile, Rust 1.99.0, the repository's flags (`.cargo/config.toml`).
  WebAssembly is wasm32-wasip1, built with and without simd128.
- **Decoders:** lamelle-zstd, which picks its kernels at run time (assembly and vectors on x86-64
  and aarch64), and the same capped at its safe code. libzstd 1.5.7 through the zstd crate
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

| Corpus | lamelle-zstd | lamelle-zstd, scalar | libzstd (crate) | ruzstd | petunia-zstd | Bun (local build, not a crate) | lamelle-zstd ÷ Bun |
|---|---:|---:|---:|---:|---:|---:|---:|
| czi-zstd0 | 1414 (x1.40) | 283 (x0.28) | 1013 (x1.00) | 277 (x0.27) | 920 (x0.91) | 1417 (x1.40) | x1.00 |
| czi-zstd1 | 2380 (x1.16) | 401 (x0.20) | 2050 (x1.00) | 361 (x0.18) | 1826 (x0.89) | 2372 (x1.16) | x1.00 |
| gray16-l01 | 1580 (x1.30) | 249 (x0.20) | 1219 (x1.00) | 231 (x0.19) | 1087 (x0.89) | 1579 (x1.30) | x1.00 |
| gray16-l03 | 1282 (x1.37) | 249 (x0.27) | 935 (x1.00) | 263 (x0.28) | 848 (x0.91) | 1280 (x1.37) | x1.00 |
| gray16-l03-checksum | 1191 (x1.36) | 246 (x0.28) | 878 (x1.00) | 262 (x0.30) | 849 (x0.97) | 1202 (x1.37) | x0.99 |
| gray16-l09 | 1352 (x1.36) | 254 (x0.26) | 991 (x1.00) | 253 (x0.26) | 904 (x0.91) | 1354 (x1.37) | x1.00 |
| gray16-l19 | 1448 (x1.37) | 269 (x0.26) | 1055 (x1.00) | 263 (x0.25) | 940 (x0.89) | 1468 (x1.39) | x0.99 |
| tiff-l3 | 1367 (x1.32) | 256 (x0.25) | 1034 (x1.00) | 243 (x0.23) | 946 (x0.92) | 1372 (x1.33) | x1.00 |
| tiff-l9 | 1405 (x1.37) | 267 (x0.26) | 1025 (x1.00) | 252 (x0.25) | 941 (x0.92) | 1421 (x1.39) | x0.99 |
| tiff-l3-checksum | 1326 (x1.34) | 256 (x0.26) | 987 (x1.00) | 248 (x0.25) | 971 (x0.98) | 1335 (x1.35) | x0.99 |

### arm64 (Graviton3), zstd

| Corpus | lamelle-zstd | lamelle-zstd, scalar | libzstd (crate) | ruzstd | petunia-zstd | Bun (local build, not a crate) | lamelle-zstd ÷ Bun |
|---|---:|---:|---:|---:|---:|---:|---:|
| czi-zstd0 | 1202 (x1.29) | 253 (x0.27) | 933 (x1.00) | 237 (x0.25) | 732 (x0.78) | 1203 (x1.29) | x1.00 |
| czi-zstd1 | 2128 (x1.09) | 328 (x0.17) | 1952 (x1.00) | 296 (x0.15) | 1512 (x0.78) | 1838 (x0.94) | x1.16 |
| gray16-l01 | 1361 (x1.25) | 232 (x0.21) | 1088 (x1.00) | 211 (x0.19) | 911 (x0.84) | 1362 (x1.25) | x1.00 |
| gray16-l03 | 1192 (x1.36) | 266 (x0.30) | 875 (x1.00) | 250 (x0.29) | 752 (x0.86) | 1185 (x1.35) | x1.01 |
| gray16-l03-checksum | 1095 (x1.31) | 261 (x0.31) | 837 (x1.00) | 250 (x0.30) | 752 (x0.90) | 1084 (x1.29) | x1.01 |
| gray16-l09 | 1241 (x1.36) | 265 (x0.29) | 915 (x1.00) | 242 (x0.26) | 784 (x0.86) | 1237 (x1.35) | x1.00 |
| gray16-l19 | 1263 (x1.32) | 264 (x0.28) | 956 (x1.00) | 233 (x0.24) | 810 (x0.85) | 1243 (x1.30) | x1.02 |
| tiff-l3 | 1208 (x1.27) | 233 (x0.24) | 949 (x1.00) | 214 (x0.23) | 793 (x0.83) | 1193 (x1.26) | x1.01 |
| tiff-l9 | 1238 (x1.29) | 250 (x0.26) | 958 (x1.00) | 224 (x0.23) | 803 (x0.84) | 1237 (x1.29) | x1.00 |
| tiff-l3-checksum | 1135 (x1.23) | 231 (x0.25) | 923 (x1.00) | 217 (x0.23) | 811 (x0.88) | 1115 (x1.21) | x1.02 |

On czi-zstd1, a frame of mostly Huffman-coded literals, lamelle-zstd builds its table of literal
pairs from fewer symbols on aarch64 than on x86-64 (commit 50080de); Bun's decoder does not, and
runs at x0.94 of libzstd there.

### WebAssembly (Node.js on the x86-64 machine), zstd

libzstd does not run here, so there is no ratio. lamelle-zstd runs its safe code on WebAssembly
(its kernels are x86-64 and aarch64 only), and petunia-zstd is about three times as fast.

| Corpus | lamelle-zstd, simd128 | lamelle-zstd, no simd128 | ruzstd | petunia-zstd |
|---|---:|---:|---:|---:|
| czi-zstd0 | 207 | 208 | 178 | 619 |
| czi-zstd1 | 337 | 337 | 265 | 1098 |
| gray16-l01 | 188 | 190 | 163 | 662 |
| gray16-l03 | 191 | 193 | 183 | 559 |
| gray16-l03-checksum | 190 | 190 | 183 | 561 |
| gray16-l09 | 193 | 193 | 174 | 587 |
| gray16-l19 | 170 | 195 | 170 | 600 |
| tiff-l3 | 206 | 206 | 173 | 606 |
| tiff-l9 | 214 | 214 | 177 | 612 |
| tiff-l3-checksum | 207 | 206 | 177 | 619 |
