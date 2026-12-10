//! A mode byte, then any bytes as zstd frames (`lamelle_zstd::fuzzing::decode`).
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    lamelle_zstd::fuzzing::decode(data);
});
