//! Unit tests of the parts, and the fixtures at every instruction set (Miri runs these too).

use crate::error::{Error, Result};
use crate::fse::{TableDescription, read_normalized_counts};
use crate::huffman::read_huffman_weights;
use crate::xxhash::XxHash64;
use crate::{Decoder, Limits};

fn hex(digits: &str) -> Vec<u8> {
    let digits: Vec<_> = digits.chars().filter_map(|it| it.to_digit(16)).collect();
    let (pairs, _) = digits.as_chunks();
    pairs
        .iter()
        .map(|[high, low]| (high << 4 | low) as u8)
        .collect()
}

/// From Bun's tests (src/zstd/decoder/tests/decode.rs).
#[test]
fn table_and_tree_descriptions_are_read() -> Result<()> {
    let mut counts = [9; 4];
    let description = read_normalized_counts(&hex("10 a3 0f"), &mut counts)?;
    let expected = TableDescription {
        len: 3,
        max_symbol: 3,
        table_log: 5,
    };
    assert_eq!((description, counts), (expected, [16, 0, 0, 16]));
    for (src, symbols) in [("10 a3", 4), ("10 a3 0f", 3), ("0b", 4), ("", 4)] {
        let result = read_normalized_counts(&hex(src), &mut counts[..symbols]);
        assert_eq!(result, Err(Error::CorruptionDetected));
    }

    let mut counts = [0; 100];
    let description = read_normalized_counts(&hex("10e3ffffffffffffff3e"), &mut counts)?;
    assert_eq!(
        (description.max_symbol, counts[0], counts[90]),
        (90, 16, 16)
    );

    let tree = read_huffman_weights(&hex("84 43 20 10 ff"))?;
    assert_eq!((tree.symbol_count, tree.table_log, tree.len), (6, 4, 4));
    assert_eq!(tree.weights[..6], [4, 3, 2, 0, 1, 1]);
    assert_eq!(tree.rank_counts[..6], [1, 2, 1, 1, 1, 0]);
    // The last three: too many states, a weight too high for as many, and no end of weights
    // that take no bits.
    let sources = ["", "84 43 20", "80 00", "80 20", "81 d1", "82 13 30", "01"];
    for src in sources
        .into_iter()
        .chain(["03 f2 0f 01", "05 11 f8 fd 01 01", "04 f0 03 00 04"])
    {
        assert_eq!(
            read_huffman_weights(&hex(src)).err(),
            Some(Error::CorruptionDetected)
        );
    }
    // Huffman codes have at most 12 bits: the last two are compressed, 13 in the place of 12,
    // and 16 in front of 1.
    let table_log = |weights| read_huffman_weights(&hex(weights)).map(|it| it.table_log);
    assert_eq!(table_log("8b cba987654321"), Ok(12));
    for weights in [
        "8d cccba987654321",
        "0e 608e8c88909ce4df974838b34d52",
        "06 10f0fb6f3b05",
    ] {
        assert_eq!(table_log(weights), Err(Error::CorruptionDetected));
    }
    Ok(())
}

/// The test vectors of xxHash, whole and in pieces of every size.
#[test]
fn xxh64_is_that_of_xxhash() {
    assert_eq!(XxHash64::hash(b""), 0xEF46_DB37_51D8_E999);
    assert_eq!(XxHash64::hash(b"a"), 0xD24E_C4F1_A98C_6E5B);
    assert_eq!(XxHash64::hash(b"abc"), 0x44BC_2CF5_AD77_0999);
    let long: Vec<u8> = (0..if cfg!(miri) { 700 } else { 5000 })
        .map(|it: u32| (it * 7 % 251) as u8)
        .collect();
    let whole = XxHash64::hash(&long);
    for piece in [1, 31, 32, 33, 511, 512, 513, 4096] {
        let mut hash = XxHash64::new();
        long.chunks(piece).for_each(|it| hash.update(it));
        assert_eq!(hash.digest(), whole, "{piece}");
    }
}

/// XXH64 of the first `len` bytes of each fixture, decoded at every instruction set, whole and
/// in part (under Miri, in part only).
#[test]
fn fixtures_decode_at_every_instruction_set() {
    let fixtures: [(&[u8], usize, u64); 3] = [
        (
            include_bytes!("../tests/fixtures/small-window.zst"),
            40000,
            0x4328_9FE3_4E28_8052,
        ),
        (
            include_bytes!("../tests/fixtures/literals.zst"),
            24000,
            0x1677_E591_A46B_0D8F,
        ),
        (
            include_bytes!("../tests/fixtures/generated.zst"),
            122_576,
            0x718B_275C_41EA_4A2A,
        ),
    ];
    #[cfg(feature = "fuzzing")]
    let isas = crate::fuzzing::instruction_sets();
    #[cfg(not(feature = "fuzzing"))]
    let isas = vec!["best"];
    for isa in isas {
        let run = || {
            for &(frames, len, hash) in &fixtures {
                let mut decoder = Decoder::new();
                let part = if cfg!(miri) { 3000 } else { len / 2 };
                let mut out = vec![0; len];
                if !cfg!(miri) {
                    assert_eq!(decoder.decode_into(frames, &mut out), Ok(len));
                    assert_eq!(XxHash64::hash(&out), hash);
                }
                let mut start = vec![0; part];
                assert_eq!(decoder.decode_prefix_into(frames, &mut start), Ok(part));
                if !cfg!(miri) {
                    assert!(start == out[..part], "{isa}");
                }
            }
        };
        #[cfg(feature = "fuzzing")]
        crate::fuzzing::with_instruction_set(isa, run);
        #[cfg(not(feature = "fuzzing"))]
        run();
    }
}

#[test]
fn limits_and_options_are_kept() {
    let limits = Limits::default().with_max_window_log(20).with_max_output(5);
    let options = crate::DecodeOptions::new()
        .with_limits(limits)
        .with_verify_checksum(false);
    let mut decoder = Decoder::with_options(options);
    assert_eq!(decoder.options(), &options);
    decoder.set_options(crate::DecodeOptions::default());
    assert_eq!(decoder.options().limits.max_window_log, 27);
    assert!(decoder.options().verify_checksum);
}
