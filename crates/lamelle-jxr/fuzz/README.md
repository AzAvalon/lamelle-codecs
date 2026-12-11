# Fuzz targets of lamelle-jxr

cargo-fuzz (libFuzzer, nightly), from `crates/lamelle-jxr`:

```sh
cargo +nightly fuzz run decode fuzz/seeds/decode            # or: make fuzz FUZZ_CRATE=lamelle-jxr
cargo +nightly fuzz run differential fuzz/seeds/decode      # FUZZ_TARGET=differential
cargo +nightly fuzz run region fuzz/seeds/region            # FUZZ_TARGET=region
```

- `decode`: a mode byte (scale, pixel format), then any bytes as a JPEG XR file. It is decoded at
  every instruction set of the processor (they must agree) and twice with one decoder (its reused
  storage must not change the result). A panic, or `Error::Internal`, is a bug.
- `differential`: the same input decoded by lamelle-jxr and by jxr 0.5.3, from which it derives:
  the same pixels, or both refuse it.
- `region`: a mode byte, four bytes placing a region in proportion to the image, a byte of row
  padding (its low three bits; bits 3 to 5 for the fresh decoders), then a JPEG XR file. Where the
  whole picture decodes, the region decodes to its crop at the same scale, into rows that padding
  longer, and the padding is left as it was. A fresh decoder gives the same region at every
  instruction set.

`seeds/decode` holds the smallest fixtures of `tests/data` (a zero mode byte in front); the other
fixtures make good seeds too. `seeds/region` holds the streams of `tests/data/regions` and two
fixtures, each after the six bytes of a region. `regressions/<target>` holds the inputs of past
failures. Both replay in a normal test (`tests/fuzz_replay.rs`, feature `fuzzing`).
