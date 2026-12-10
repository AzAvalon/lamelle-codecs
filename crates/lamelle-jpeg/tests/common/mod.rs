//! What the integration tests share: the synthetic files, and decoding one to a buffer.
// Each test binary uses some of these.
#![allow(dead_code)]

use lamelle_jpeg::{DecodeOptions, Decoder, PixelFormat, Result};
use std::path::PathBuf;

pub fn synthetic_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/synthetic")
}

/// The synthetic files, with their names.
pub fn synthetic_files() -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(synthetic_dir())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|it| it == "jpg"))
        .map(|path| {
            (
                path.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read(&path).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

/// The image of `data`, rows packed.
pub fn decode(
    decoder: &mut Decoder,
    data: &[u8],
    format: PixelFormat,
    eighths: u8,
) -> Result<Vec<u8>> {
    let (width, height) = decoder.read_header(data)?.scaled_size(eighths);
    // A damaged header can claim 65500 by 65500: the tests skip what is not a test file.
    if u64::from(width) * u64::from(height) > 1 << 24 {
        return Err(lamelle_jpeg::Error::InvalidSize);
    }
    let row = width as usize * format.bytes_per_pixel();
    let mut out = vec![0; row * height as usize];
    decoder.decode_into(
        data,
        &DecodeOptions::new(format).with_scale(eighths),
        &mut out,
        row,
    )?;
    Ok(out)
}

pub fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

/// Splits a file into a table-specification stream (SOI, its DQT and DHT segments, EOI) and an
/// abbreviated image stream (the rest), as TIFF stores JPEG tiles with JPEGTABLES.
pub fn split_tables(data: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let (mut tables, mut image) = (vec![0xFF, 0xD8], vec![0xFF, 0xD8]);
    let mut at = 2;
    while at + 4 <= data.len() {
        let marker = data[at + 1];
        let length = usize::from(u16::from_be_bytes([data[at + 2], data[at + 3]]));
        let segment = &data[at..at + 2 + length];
        if marker == 0xDA {
            image.extend_from_slice(&data[at..]);
            break;
        }
        if matches!(marker, 0xC4 | 0xDB) {
            tables.extend_from_slice(segment);
        } else {
            image.extend_from_slice(segment);
        }
        at += 2 + length;
    }
    tables.extend_from_slice(&[0xFF, 0xD9]);
    (tables, image)
}
