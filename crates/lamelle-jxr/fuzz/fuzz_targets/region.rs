//! A mode byte, four bytes placing a region, a byte of row padding, then any bytes as a JPEG XR
//! file (`lamelle_jxr::fuzzing::region`).
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    lamelle_jxr::fuzzing::region(data);
});
