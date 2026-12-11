//! Frames written by hand, and the fixtures. From Bun's tests (src/zstd/decoder/tests/decode.rs);
//! the fixtures are from zstd 1.5.7 (its CLI, and `decodecorpus` for generated.zst). All their
//! frames have a checksum.

use lamelle_zstd::{DecodeOptions, Decoder, Error, Limits, Result, frame_content_size};

struct Fixture {
    frames: &'static [u8],
    len: usize,
    /// XXH64
    hash: u64,
}

const FIXTURES: [Fixture; 3] = [
    Fixture {
        frames: include_bytes!("fixtures/generated.zst"),
        len: 122576,
        hash: 0x718B_275C_41EA_4A2A,
    },
    Fixture {
        frames: include_bytes!("fixtures/small-window.zst"),
        len: 40000,
        hash: 0x4328_9FE3_4E28_8052,
    },
    Fixture {
        frames: include_bytes!("fixtures/literals.zst"),
        len: 24000,
        hash: 0x1677_E591_A46B_0D8F,
    },
];

/// Frames that need Bun's dictionary (`fixtures/dictionary`), which this decoder refuses.
const WITH_DICTIONARY: [&[u8]; 2] = [
    include_bytes!("fixtures/some-predefined-tables.zst"),
    include_bytes!("fixtures/with-dictionary.zst"),
];

fn hex(digits: &str) -> Vec<u8> {
    let digits: Vec<_> = digits.chars().filter_map(|it| it.to_digit(16)).collect();
    let (pairs, _) = digits.as_chunks();
    pairs
        .iter()
        .map(|[high, low]| (high << 4 | low) as u8)
        .collect()
}

/// Into a buffer of `room` bytes.
fn at_once(src: &[u8], room: usize) -> Result<Vec<u8>> {
    let mut out = vec![0; room];
    let written = Decoder::new().decode_into(src, &mut out)?;
    out.truncate(written);
    Ok(out)
}

/// XXH64 with seed 0 (the reference: libzstd's frames say what it gives).
fn xxh64(bytes: &[u8]) -> u64 {
    const P1: u64 = 0x9E37_79B1_85EB_CA87;
    const P2: u64 = 0xC2B2_AE3D_27D4_EB4F;
    const P3: u64 = 0x1656_67B1_9E37_79F9;
    const P4: u64 = 0x85EB_CA77_C2B2_AE63;
    const P5: u64 = 0x27D4_EB2F_1656_67C5;
    let round = |acc: u64, word: u64| {
        acc.wrapping_add(word.wrapping_mul(P2))
            .rotate_left(31)
            .wrapping_mul(P1)
    };
    let merge = |hash: u64, acc: u64| (hash ^ round(0, acc)).wrapping_mul(P1).wrapping_add(P4);
    let word = |at: &[u8]| u64::from_le_bytes(at[..8].try_into().unwrap());
    let mut rest = bytes;
    let mut hash;
    if bytes.len() >= 32 {
        let mut lanes = [P1.wrapping_add(P2), P2, 0, P1.wrapping_neg()];
        while rest.len() >= 32 {
            for (lane, at) in lanes.iter_mut().zip(rest.chunks(8)) {
                *lane = round(*lane, word(at));
            }
            rest = &rest[32..];
        }
        let [a, b, c, d] = lanes;
        hash = a
            .rotate_left(1)
            .wrapping_add(b.rotate_left(7))
            .wrapping_add(c.rotate_left(12))
            .wrapping_add(d.rotate_left(18));
        hash = lanes.into_iter().fold(hash, merge);
    } else {
        hash = P5;
    }
    hash = hash.wrapping_add(bytes.len() as u64);
    while rest.len() >= 8 {
        hash = (hash ^ round(0, word(rest)))
            .rotate_left(27)
            .wrapping_mul(P1)
            .wrapping_add(P4);
        rest = &rest[8..];
    }
    if rest.len() >= 4 {
        let four = u64::from(u32::from_le_bytes(rest[..4].try_into().unwrap()));
        hash = (hash ^ four.wrapping_mul(P1))
            .rotate_left(23)
            .wrapping_mul(P2)
            .wrapping_add(P3);
        rest = &rest[4..];
    }
    for &byte in rest {
        hash = (hash ^ u64::from(byte).wrapping_mul(P5))
            .rotate_left(11)
            .wrapping_mul(P1);
    }
    hash = (hash ^ (hash >> 33)).wrapping_mul(P2);
    hash = (hash ^ (hash >> 29)).wrapping_mul(P3);
    hash ^ (hash >> 32)
}

#[test]
fn fixtures_decode_at_once() -> Result<()> {
    let mut decoder = Decoder::new();
    for fixture in FIXTURES {
        for slack in [0, 1, 31, 32, 33] {
            let mut slice = vec![0xAA; fixture.len + slack];
            let written = decoder.decode_into(fixture.frames, &mut slice)?;
            assert_eq!(written, fixture.len);
            assert_eq!(xxh64(&slice[..fixture.len]), fixture.hash);
        }
        let mut short = vec![0; fixture.len - 1];
        let result = decoder.decode_into(fixture.frames, &mut short);
        assert_eq!(result, Err(Error::DstSizeTooSmall));
        let limits = Limits::default().with_max_output(fixture.len - 1);
        let mut limited = Decoder::with_options(DecodeOptions::new().with_limits(limits));
        let result = limited.decode_into(fixture.frames, &mut vec![0; fixture.len]);
        assert_eq!(result, Err(Error::DstSizeTooSmall));
        assert_eq!(
            decoder.decode_to_vec(fixture.frames, 1 << 20)?.len(),
            fixture.len
        );
    }
    for frames in WITH_DICTIONARY {
        assert_eq!(at_once(frames, 4096), Err(Error::DictionaryWrong));
    }
    Ok(())
}

#[test]
fn fixtures_decode_in_part() -> Result<()> {
    let mut decoder = Decoder::new();
    for fixture in FIXTURES {
        let all = at_once(fixture.frames, fixture.len)?;
        let lens = [
            0,
            1,
            1000,
            4095,
            65_536,
            131_072,
            131_073,
            fixture.len - 1,
            fixture.len,
        ];
        for len in lens.into_iter().filter(|&it| it <= fixture.len) {
            let mut part = vec![0; len];
            assert_eq!(decoder.decode_prefix_into(fixture.frames, &mut part)?, len);
            assert!(part == all[..len], "{len}");
        }
        // Room for more than all of it.
        let mut more = vec![0; fixture.len + 100];
        assert_eq!(
            decoder.decode_prefix_into(fixture.frames, &mut more)?,
            fixture.len
        );
    }
    Ok(())
}

#[test]
fn checksums_are_verified_unless_told_not_to() -> Result<()> {
    let frame = hex("28b52ffd 2401 090000 61 00000000");
    assert_eq!(at_once(&frame, 1), Err(Error::ChecksumWrong));
    let options = DecodeOptions::new().with_verify_checksum(false);
    let mut out = [0; 1];
    assert_eq!(
        Decoder::with_options(options).decode_into(&frame, &mut out)?,
        1
    );
    // A frame that ends before its checksum ends early, verified or not.
    let mut out = [0; 1];
    let result = Decoder::with_options(options).decode_into(&frame[..frame.len() - 1], &mut out);
    assert_eq!(result, Err(Error::ChecksumWrong));
    Ok(())
}

#[test]
fn unusual_frames_decode() {
    let frames = [
        ("28b52ffd 2000 010000", 0),
        // No literals and no sequences, and two bytes to say that there are no sequences.
        ("28b52ffd 0000 150000 0000", 0),
        ("28b52ffd 0000 250000 0861 8000", 1),
        ("28b52ffd a001000200 020010 00 0b0000 00", 131073),
        (
            "28b52ffd 2027 c50000 80f3f1f0ecebc6c5c7f09d43000000e0e0 06580100603e52",
            39,
        ),
        // A stream of literals with none in it.
        ("28b52ffd 0000 3d0000 02c000 8010 01 00", 0),
        ("28b52ffd c000 ffffffffffffffff 190000 616263", 3),
        ("502a4d18 00000000", 0),
        ("5f2a4d18 02000000 ffff 28b52ffd 2001 090000 61", 1),
    ];
    for (frame, len) in frames {
        let frame = hex(frame);
        assert_eq!(at_once(&frame, len).map(|out| out.len()), Ok(len));
        let mut out = vec![0; len];
        assert_eq!(Decoder::new().decode_prefix_into(&frame, &mut out), Ok(len));
    }
}

#[test]
fn invalid_frames_are_refused() {
    let frames = [
        ("28b52ffe 2000 010000", Error::PrefixUnknown),
        ("28b52ffd 2800 010000", Error::FrameParameterUnsupported),
        ("28b52ffd 00b0 010000", Error::WindowTooLarge),
        ("28b52ffd 210700 010000", Error::DictionaryWrong),
        (
            "28b52ffd 2328b52ffd 2002 110000 6869",
            Error::DictionaryWrong,
        ),
        ("28b52ffd 2401 090000 61 00000000", Error::ChecksumWrong),
        ("28b52ffd 0000 070000", Error::CorruptionDetected),
        ("28b52ffd 0000 050000", Error::CorruptionDetected),
        (
            "28b52ffd 2005 100000 6869 010000",
            Error::CorruptionDetected,
        ),
        ("28b52ffd 0000 0b2000 78", Error::CorruptionDetected),
        ("28b52ffd 0000 250000 0861 00 00", Error::CorruptionDetected),
        (
            "28b52ffd 0000 2d0000 130000 01 00",
            Error::DictionaryCorrupted,
        ),
        (
            "28b52ffd 0000 2d0000 560000 01 00",
            Error::LiteralsHeaderWrong,
        ),
        (
            "28b52ffd 0000 450000 12c000 8010 07 00 00",
            Error::CorruptionDetected,
        ),
        (
            "28b52ffd 0000 3d0000 12c000 8010 07 00",
            Error::CorruptionDetected,
        ),
        (
            "28b52ffd 0000 550000 728001 04207e1f02aa 00",
            Error::CorruptionDetected,
        ),
        (
            "28b52ffd 0000 450000 0800 02 00 2f430bae",
            Error::CorruptionDetected,
        ),
        (
            "28b52ffd 0000 250000 00 01 fc 01",
            Error::CorruptionDetected,
        ),
        (
            "28b52ffd 0000 250000 00 01 01 01",
            Error::CorruptionDetected,
        ),
        (
            "28b52ffd 200d 350000 106162 04 00 b0",
            Error::CorruptionDetected,
        ),
        ("28b52ffd 0000 150000 00 01", Error::SrcSizeWrong),
        ("28b52ffd 0000 150000 08 61", Error::SrcSizeWrong),
        ("28b52ffd 0000 150000 10 61", Error::CorruptionDetected),
    ];
    for (frame, error) in frames {
        assert_eq!(at_once(&hex(frame), 4096), Err(error), "{frame}");
    }
}

#[test]
fn input_is_a_whole_number_of_frames() {
    let frame = hex("28b52ffd 2001 090000 61");
    assert_eq!(at_once(&[], 0), Ok(Vec::new()));
    assert_eq!(at_once(&frame.repeat(2), 2), Ok(b"aa".to_vec()));
    for len in 1..frame.len() {
        assert_eq!(at_once(&frame[..len], 9), Err(Error::SrcSizeWrong));
    }
    for extra in 1..12 {
        let input = [&frame[..], &[0; 12][..extra]].concat();
        assert_eq!(at_once(&input, 9), Err(Error::SrcSizeWrong));
    }
    assert_eq!(
        at_once(&hex("502a4d18 01000000"), 0),
        Err(Error::SrcSizeWrong)
    );
    let too_long = hex("502a4d18 f8ffffff");
    assert_eq!(at_once(&too_long, 0), Err(Error::FrameParameterUnsupported));
}

#[test]
fn blocks_fit_in_the_window_and_in_the_output() {
    let larger_than_window = hex("28b52ffd 2001 150000 0000");
    assert_eq!(at_once(&larger_than_window, 9), Err(Error::SrcSizeWrong));
    let one_match = hex("28b52ffd 0000 080000 61 3d0000 00 01 54 000200 04");
    assert_eq!(at_once(&one_match, 4), Ok(b"aaaa".to_vec()));
    assert_eq!(at_once(&one_match, 1), Err(Error::DstSizeTooSmall));
}

#[test]
fn what_is_missing_first_decides_on_the_error() {
    // A sequence, and a stream for it without the mark at its end
    let frame = hex("28b52ffd 0000 250000 00 01 00 00");
    assert_eq!(at_once(&frame, 0), Err(Error::DstSizeTooSmall));
    assert_eq!(at_once(&frame, 1), Err(Error::CorruptionDetected));

    // A sequence that is too long, and not all in its stream
    let frame = hex("28b52ffd 802c 0b000000 450000 310f 01 54 140202 07");
    assert_eq!(at_once(&frame, 11), Err(Error::DstSizeTooSmall));
    assert_eq!(at_once(&frame, 4096), Err(Error::CorruptionDetected));

    // Blocks that end with their literals
    for blocks in ["0d0000 00", "3c0000 12c000 8010 03 00 250000 134000 03"] {
        let frame = hex(&format!("28b52ffd 0000 {blocks}"));
        assert_eq!(at_once(&frame, 9), Err(Error::CorruptionDetected));
    }
}

#[test]
fn sizes_are_read_from_headers() {
    let known = hex("28b52ffd 6400 00 030800 61 00000000");
    let unknown = hex("28b52ffd 0000 010000");
    let skippable = hex("502a4d18 01000000 00");
    assert_eq!(frame_content_size(&known[..7]), Ok(Some(256)));
    assert_eq!(frame_content_size(&known[..6]), Err(Error::SrcSizeWrong));
    assert_eq!(frame_content_size(&unknown), Ok(None));
    assert_eq!(frame_content_size(&skippable), Ok(Some(0)));
    assert_eq!(
        frame_content_size(b"\x28\xb5\x00"),
        Err(Error::PrefixUnknown)
    );
    assert_eq!(frame_content_size(b""), Err(Error::SrcSizeWrong));
}

#[test]
fn errors_are_named_as_in_zstd() {
    let error = Error::ChecksumWrong;
    assert_eq!(error.name(), "ZSTD_error_checksum_wrong");
    assert_eq!(error.to_string(), "restored data doesn't match checksum");
}

#[test]
fn the_window_of_a_prefix_is_limited() {
    // A frame of no content, with a window of 2^log bytes and no content size.
    let frame = |log: u8| [&hex("28b52ffd 00")[..], &[(log - 10) << 3], &hex("010000")].concat();
    let mut out = [0; 16];
    for (log, limit) in [(10, 27), (27, 27), (20, 20), (31, 31)] {
        let limits = Limits::default().with_max_window_log(limit);
        let mut decoder = Decoder::with_options(DecodeOptions::new().with_limits(limits));
        assert_eq!(
            decoder.decode_prefix_into(&frame(log), &mut out),
            Ok(0),
            "{log}"
        );
    }
    for (log, limit) in [(28, 27), (21, 20), (11, 10)] {
        let limits = Limits::default().with_max_window_log(limit);
        let mut decoder = Decoder::with_options(DecodeOptions::new().with_limits(limits));
        let result = decoder.decode_prefix_into(&frame(log), &mut out);
        assert_eq!(result, Err(Error::WindowTooLarge), "{log}");
        // The whole frame needs no window of its own.
        assert_eq!(decoder.decode_into(&frame(log), &mut out), Ok(0), "{log}");
    }
}

/// A frame with a window of 1 KiB and no content size: 4 raw blocks of 1 KiB, then one sequence
/// of 34 bytes 4 KiB back, beyond the window.
fn far_match() -> (Vec<u8>, Vec<u8>) {
    let mut state = 7u32;
    let start: Vec<u8> = (0..4096)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (state >> 24) as u8
        })
        .collect();
    let mut frame = hex("28b52ffd 0000");
    for block in start.chunks(1024) {
        frame.extend(hex("002000"));
        frame.extend(block);
    }
    // no literals, one sequence: offset code 12 with 3 in its bits, match length code 31
    frame.extend(hex("450000 00 01 54 000c1f 0310"));
    let content = [&start[..], &start[..34]].concat();
    (frame, content)
}

#[test]
fn a_prefix_takes_the_matches_that_the_whole_frame_takes() {
    let (frame, content) = far_match();
    assert_eq!(at_once(&frame, 8192), Ok(content.clone()));
    #[cfg(not(target_family = "wasm"))]
    assert_eq!(
        zstd::bulk::decompress(&frame, 8192).ok(),
        Some(content.clone())
    );
    for len in [4097, 4100, 4129] {
        let mut out = vec![0; len];
        let result = Decoder::new().decode_prefix_into(&frame, &mut out);
        assert_eq!(result, Ok(len), "{len}");
        assert_eq!(out, content[..len], "{len}");
    }
}

#[test]
fn raw_and_rle_blocks_over_the_maximum_are_refused() {
    // a window of 1 KiB and no content size, then a last block of 4 KiB: raw, or RLE
    let raw = [&hex("28b52ffd 0000 018000")[..], &[7; 4096]].concat();
    let rle = hex("28b52ffd 0000 038000 09");
    for frame in [raw, rle] {
        assert_eq!(at_once(&frame, 8192), Err(Error::CorruptionDetected));
        #[cfg(not(target_family = "wasm"))]
        assert!(zstd::bulk::decompress(&frame, 8192).is_err());
        let mut out = vec![0; 2048];
        let result = Decoder::new().decode_prefix_into(&frame, &mut out);
        assert_eq!(result, Err(Error::CorruptionDetected));
    }
}

#[test]
fn decode_to_vec_gives_the_error_of_decode_into() {
    // a window of 1 KiB, then a compressed block of 4 literals and a match of 1027 bytes: over
    // the maximum, and over the 1 KiB that the headers bound the content to
    let frame = hex("28b52ffd 0000 4d0000 2161 01 54 04022e 0010");
    assert_eq!(at_once(&frame, 1 << 20), Err(Error::CorruptionDetected));
    #[cfg(not(target_family = "wasm"))]
    assert!(zstd::bulk::decompress(&frame, 1 << 20).is_err());
    assert_eq!(
        Decoder::new().decode_to_vec(&frame, 1 << 20),
        Err(Error::CorruptionDetected)
    );
    assert_eq!(
        Decoder::new().decode_to_vec(&frame, 1030),
        Err(Error::DstSizeTooSmall)
    );
}
