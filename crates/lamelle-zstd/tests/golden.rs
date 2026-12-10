//! The bytes of libzstd, which compressed the frames: at every level, window and block size,
//! with and without content size and checksum, frame after frame, among skippable frames, and in
//! part. Not on WebAssembly, where libzstd is not built.
#![cfg(not(target_family = "wasm"))]

mod common;

use common::libzstd::{Settings, compress, decompress};
use common::{content, decode, reduced, skippable};
use lamelle_zstd::{DecodeOptions, Decoder, Error, Limits};

/// Decodes `frames` whole, with two decoders (one of them used), and in part, and compares
/// with `expected`.
fn check(decoder: &mut Decoder, frames: &[u8], expected: &[u8], what: &str) {
    assert!(
        decode(decoder, frames, expected.len()).unwrap() == expected,
        "{what}"
    );
    let fresh = decode(&mut Decoder::new(), frames, expected.len() + 40).unwrap();
    assert!(fresh == expected, "{what}: fresh decoder");
    if !expected.is_empty() {
        let short = decode(decoder, frames, expected.len() - 1);
        assert_eq!(short, Err(Error::DstSizeTooSmall), "{what}: short");
    }
    let parts = if reduced() { 2 } else { 5 };
    for part in 0..parts {
        let len = expected.len() * part / parts + part;
        let len = len.min(expected.len());
        let mut out = vec![0; len];
        assert_eq!(
            decoder.decode_prefix_into(frames, &mut out),
            Ok(len),
            "{what}: {len}"
        );
        assert!(out == expected[..len], "{what}: prefix of {len}");
    }
}

#[test]
fn every_level() {
    let mut decoder = Decoder::new();
    let len = if reduced() { 50_000 } else { 400_000 };
    let levels: Vec<i32> = if reduced() {
        vec![-5, 1, 3, 19]
    } else {
        (-7..=22).collect()
    };
    for kind in 0..5 {
        let data = content(kind, len, kind as u64 + 1);
        for &level in &levels {
            let frame = compress(&data, Settings::level(level));
            assert!(decompress(&frame, data.len()).unwrap() == data);
            check(
                &mut decoder,
                &frame,
                &data,
                &format!("kind {kind} level {level}"),
            );
        }
    }
}

#[test]
fn every_window_with_and_without_content_size_and_checksum() {
    let mut decoder = Decoder::new();
    let logs: Vec<u32> = if reduced() {
        vec![10, 17, 22]
    } else {
        (10..=27).collect()
    };
    for log in logs {
        // Longer than the window, up to 4 MiB, so that matches reach far.
        let len = ((3usize << log) / 2).clamp(5000, if reduced() { 300_000 } else { 4 << 20 });
        let data = content(4, len, u64::from(log));
        for (content_size, checksum, level) in
            [(true, false, 3), (false, true, 9), (false, false, 1)]
        {
            let settings = Settings {
                window_log: Some(log),
                content_size,
                checksum,
                long_matches: log >= 24,
                ..Settings::level(level)
            };
            let frame = compress(&data, settings);
            assert!(decompress(&frame, data.len()).unwrap() == data);
            check(
                &mut decoder,
                &frame,
                &data,
                &format!("window 2^{log} {settings:?}"),
            );
        }
    }
}

#[test]
fn blocks_of_all_kinds() {
    let mut decoder = Decoder::new();
    for (kind, len) in [
        (2, 300_000),
        (3, 300_000),
        (0, 1),
        (1, 7),
        (3, 130_000),
        (2, 131_072),
    ] {
        let data = content(kind, len, 5);
        for settings in [
            Settings::level(1),
            Settings {
                raw_literals: true,
                ..Settings::level(3)
            },
            Settings {
                max_block: Some(1024),
                checksum: true,
                ..Settings::level(5)
            },
            Settings {
                max_block: Some(5000),
                content_size: false,
                ..Settings::level(-3)
            },
        ] {
            let frame = compress(&data, settings);
            check(
                &mut decoder,
                &frame,
                &data,
                &format!("kind {kind} {len} {settings:?}"),
            );
        }
    }
}

#[test]
fn empty_frames_and_many_frames() {
    let mut decoder = Decoder::new();
    let empty = compress(&[], Settings::level(3));
    assert_eq!(decode(&mut decoder, &empty, 0), Ok(Vec::new()));
    let empty_unknown = compress(
        &[],
        Settings {
            content_size: false,
            checksum: true,
            ..Settings::level(3)
        },
    );
    assert_eq!(decode(&mut decoder, &empty_unknown, 10), Ok(Vec::new()));
    let (mut frames, mut expected) = (Vec::new(), Vec::new());
    for index in 0..12 {
        let data = content(index % 5, 1000 + 7919 * index, index as u64);
        let settings = Settings {
            content_size: index % 2 == 0,
            checksum: index % 3 == 0,
            ..Settings::level(index as i32 - 2)
        };
        frames.extend(compress(&data, settings));
        frames.extend(skippable(index as u32 * 3, index as u8));
        frames.extend(&empty);
        expected.extend(data);
    }
    assert!(decompress(&frames, expected.len()).unwrap() == expected);
    check(&mut decoder, &frames, &expected, "frames");
    // Only skippable frames.
    let skipped = [skippable(0, 0), skippable(100, 15)].concat();
    assert_eq!(decode(&mut decoder, &skipped, 0), Ok(Vec::new()));
    assert_eq!(decoder.decode_to_vec(&frames, usize::MAX), Ok(expected));
}

/// What libtiff writes: frames of a tile that declare no size and a window of 4 MiB. The tile
/// is the window.
#[test]
fn large_windows_of_short_frames() {
    let data = content(0, 192 << 10, 9);
    let settings = Settings {
        window_log: Some(22),
        content_size: false,
        ..Settings::level(9)
    };
    let frame = compress(&data, settings);
    let mut decoder = Decoder::new();
    check(&mut decoder, &frame, &data, "a tile");
    // Even with a limit of the window that the frame is over: there is no copy of the window.
    let limits = Limits::default().with_max_window_log(17);
    let mut limited = Decoder::with_options(DecodeOptions::new().with_limits(limits));
    assert!(decode(&mut limited, &frame, data.len()).unwrap() == data);
    let mut out = vec![0; 1000];
    assert_eq!(
        limited.decode_prefix_into(&frame, &mut out),
        Err(Error::WindowTooLarge)
    );
}

/// The real frames of the benchmark (CZI subblocks), where they are.
#[test]
fn real_frames() {
    let dir = std::env::var_os("LAMELLE_ZSTD_DATA").map_or_else(
        || std::path::PathBuf::from(env!("HOME")).join("dev/.lamelle-bench/j2k-zstd/data/zstd"),
        std::path::PathBuf::from,
    );
    let Ok(sets) = std::fs::read_dir(&dir) else {
        eprintln!("no {}: skipped", dir.display());
        return;
    };
    let mut decoder = Decoder::new();
    for set in sets {
        for file in std::fs::read_dir(set.unwrap().path()).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_none_or(|it| it != "zst") {
                continue;
            }
            let frame = std::fs::read(&path).unwrap();
            let len = std::fs::read_to_string(path.with_extension("len")).unwrap();
            let expected = decompress(&frame, len.trim().parse().unwrap()).unwrap();
            check(&mut decoder, &frame, &expected, &path.display().to_string());
        }
    }
}
