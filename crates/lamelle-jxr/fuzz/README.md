# Fuzz targets of lamelle-jxr

cargo-fuzz (libFuzzer, nightly), from `crates/lamelle-jxr`:

```sh
cargo +nightly fuzz run decode fuzz/seeds/decode            # or: make fuzz FUZZ_CRATE=lamelle-jxr
cargo +nightly fuzz run differential fuzz/seeds/decode      # FUZZ_TARGET=differential
```

- `decode`: a mode byte (scale, pixel format), then any bytes as a JPEG XR file. It is decoded at
  every instruction set of the processor (they must agree) and twice with one decoder (its reused
  storage must not change the result). A panic, or `Error::Internal`, is a bug.
- `differential`: the same input decoded by lamelle-jxr and by jxr 0.5.3, from which it derives:
  the same pixels, or both refuse it.

`seeds/decode` holds the smallest fixtures of `tests/data` (a zero mode byte in front); the other
fixtures make good seeds too. `regressions/<target>` holds the inputs of past failures. Both replay
in a normal test (`tests/fuzz_replay.rs`, feature `fuzzing`).
