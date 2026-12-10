//! Damaged frames give an error or content, never a panic: every truncation, and every byte
//! changed, of small frames. Where libzstd decodes a damaged frame too, the bytes are its own.

mod common;

use common::reduced;
use lamelle_zstd::{Decoder, Error};

/// Small frames of several kinds: those of libzstd where it is built, else Bun's fixtures.
fn frames() -> Vec<Vec<u8>> {
    #[cfg(not(target_family = "wasm"))]
    {
        use common::content;
        use common::libzstd::{Settings, compress};
        let mut frames = Vec::new();
        for (kind, level) in [(0, 3), (1, 19), (4, 1), (3, 9), (1, -3)] {
            let data = content(kind, 6000, kind as u64 + 3);
            let settings = Settings {
                checksum: level > 5,
                content_size: level != 1,
                max_block: (kind == 4).then_some(2000),
                ..Settings::level(level)
            };
            frames.push(compress(&data, settings));
        }
        frames
    }
    #[cfg(target_family = "wasm")]
    vec![include_bytes!("fixtures/literals.zst")[..2000].to_vec()]
}

/// What libzstd makes of `frame`, if it is built.
fn reference(frame: &[u8]) -> Option<Vec<u8>> {
    #[cfg(not(target_family = "wasm"))]
    return common::libzstd::decompress(frame, 1 << 16).ok();
    #[cfg(target_family = "wasm")]
    {
        let _ = frame;
        None
    }
}

fn check(decoder: &mut Decoder, frame: &[u8]) {
    let mut out = vec![0; 1 << 16];
    let ours = decoder
        .decode_into(frame, &mut out)
        .map(|len| out[..len].to_vec());
    let mut part = vec![0; 3000];
    let prefix = decoder.decode_prefix_into(frame, &mut part);
    // A frame that decodes whole decodes in part, unless its window is over the limit.
    if let (Ok(all), false) = (&ours, prefix == Err(Error::WindowTooLarge)) {
        assert_eq!(prefix, Ok(all.len().min(3000)));
        assert!(part[..all.len().min(3000)] == all[..all.len().min(3000)]);
    }
    assert!(ours != Err(Error::Internal) && prefix != Err(Error::Internal));
    #[cfg(feature = "fuzzing")]
    {
        // Every instruction set alike.
        let mode = lamelle_zstd::fuzzing::Mode::new(0, frame);
        let _ = lamelle_zstd::fuzzing::decode_on_every_isa(frame, mode);
    }
    // libzstd's fast Huffman decoder leaves some bits of literals unread, which this decoder
    // refuses (see fuzz/fuzz_targets/differential.rs).
    if let (Some(expected), Ok(ours)) = (reference(frame), &ours) {
        assert!(*ours == expected, "differs from libzstd");
    }
}

#[test]
fn truncated_frames_do_not_panic() {
    let mut decoder = Decoder::new();
    for frame in frames() {
        let step = if reduced() {
            frame.len() / 8
        } else if cfg!(debug_assertions) {
            5
        } else {
            1
        };
        let step = step.max(1);
        for len in (0..frame.len()).step_by(step) {
            check(&mut decoder, &frame[..len]);
        }
    }
}

#[test]
fn changed_bytes_do_not_panic() {
    let mut decoder = Decoder::new();
    for frame in frames() {
        // every byte in a release build, a sample in a debug one, fewer under MemorySanitizer
        let step = if reduced() {
            frame.len() / 16
        } else if cfg!(debug_assertions) {
            23
        } else {
            1
        };
        for at in (0..frame.len()).step_by(step.max(1)) {
            for change in [0xFF, 0x01, 0x80] {
                let mut damaged = frame.clone();
                damaged[at] ^= change;
                check(&mut decoder, &damaged);
            }
        }
    }
}
