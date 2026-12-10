//! What the tests share: the fixtures, a decode into a buffer of its size, FNV-1a.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use lamelle_jxr::{DecodeOptions, Decoder, Error, SampleType};
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data")
}

/// The fixtures and the FNV-1a 64 of jxrlib's pixels (tests/data/golden.tsv).
pub fn goldens() -> Vec<(String, Vec<u8>, u64)> {
    let tsv = std::fs::read_to_string(data_dir().join("golden.tsv")).unwrap();
    tsv.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let data = std::fs::read(data_dir().join(fields[0])).unwrap();
            (
                fields[0].to_string(),
                data,
                u64::from_str_radix(fields[2], 16).unwrap(),
            )
        })
        .collect()
}

pub fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(1_469_598_103_934_665_603, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// `data` decoded with `options` into a buffer of rows `pad` bytes (or samples) longer than the
/// picture's, as bytes (16-bit samples little-endian), padding removed; checks the padding is
/// left as it was.
pub fn decode(
    decoder: &mut Decoder,
    data: &[u8],
    options: &DecodeOptions,
    pad: usize,
) -> Result<Vec<u8>, Error> {
    let size = decoder.output_size(data, options)?;
    let row = size.width as usize * size.channels;
    let stride = row + pad;
    let rows = size.height as usize;
    let len = if rows == 0 {
        0
    } else {
        (rows - 1) * stride + row
    };
    if decoder.read_header(data)?.sample == SampleType::U16 {
        let mut out = vec![0xabcd_u16; len];
        decoder.decode_into_u16(data, options, &mut out, stride)?;
        let mut bytes = Vec::with_capacity(row * rows * 2);
        for line in out.chunks(stride) {
            assert!(
                line[row.min(line.len())..].iter().all(|&it| it == 0xabcd),
                "padding written"
            );
            bytes.extend(line[..row].iter().flat_map(|it| it.to_le_bytes()));
        }
        Ok(bytes)
    } else {
        let mut out = vec![0xab_u8; len];
        decoder.decode_into(data, options, &mut out, stride)?;
        let mut bytes = Vec::with_capacity(row * rows);
        for line in out.chunks(stride) {
            assert!(
                line[row.min(line.len())..].iter().all(|&it| it == 0xab),
                "padding written"
            );
            bytes.extend_from_slice(&line[..row]);
        }
        Ok(bytes)
    }
}
