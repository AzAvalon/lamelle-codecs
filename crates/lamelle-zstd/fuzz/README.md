# Fuzz targets of lamelle-zstd

Coverage-guided fuzzing ([cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz), libFuzzer). A
target passes when every input ends in content or an error. A panic, a hang, a crash, more
memory than the limit, or the error `Internal` (which the code rules out) is a bug.

| Target | Input | Checks |
|---|---|---|
| `decode` | a mode byte (whole or prefix, checksum verified or not, size of the output), then the frames | no panic, no `Internal`, the same result at every instruction set, with a decoder used before and with `decode_to_vec`, and a prefix of what decodes whole is its start |
| `differential` | a mode byte, then frames, or a byte of `0xF0` or more, a byte of settings and a content that libzstd compresses first | the same, and wherever libzstd decodes the frames, its bytes (or their start for a prefix), or `DstSizeTooSmall` if they do not fit |

The entry points are in `lamelle_zstd::fuzzing` (feature `fuzzing`). Outputs are at most 4 MiB.
Each input is decoded at every instruction set of the processor.

## Running

Nightly Rust and cargo-fuzz; the differential target builds libzstd (a C compiler). From
`crates/lamelle-zstd`, or with `make fuzz FUZZ_CRATE=lamelle-zstd FUZZ_TARGET=<target>
FUZZ_SECONDS=<n>`:

```sh
cargo +nightly fuzz run -a decode fuzz/corpus/decode fuzz/seeds/decode -- \
  -max_total_time=600 -rss_limit_mb=2048 -max_len=65536 -timeout=30
```

For `differential`, write `differential fuzz/corpus/differential fuzz/seeds/decode`: both targets
take the seeds of `fuzz/seeds/decode/`, and there is no `fuzz/seeds/differential/`.

`-a` keeps debug assertions and overflow checks in the optimised build. The seeds are frames of
zstd 1.5 at several levels, windows and block sizes, Bun's fixtures and frames written by hand, each behind a mode byte
(`tools/make-zstd-fuzz-seeds.sh`). Inputs that once failed are in `fuzz/regressions/<target>/`. A
test (`fuzzing::tests`, feature `fuzzing`) replays the seeds and regressions.

## A failure

Make the input small (`cargo +nightly fuzz tmin -a <target> <file>`), fix the decoder where the
value enters (a bound or a checked operation), and keep the input in `fuzz/regressions/<target>/`.
