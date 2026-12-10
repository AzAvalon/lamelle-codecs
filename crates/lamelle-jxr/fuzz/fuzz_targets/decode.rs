//! A mode byte, then any bytes as a JPEG XR file (`lamelle_jxr::fuzzing::decode`).
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    lamelle_jxr::fuzzing::decode(data);
});
