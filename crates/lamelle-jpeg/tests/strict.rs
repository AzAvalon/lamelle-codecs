//! Strict decoding (the default) refuses scan data that ends early or is corrupt, where
//! libjpeg-turbo warns and fills the rest; lenient decoding gives that image.

mod common;

use common::{decode_with, restart_segments, synthetic_dir, synthetic_files};
use lamelle_jpeg::{DecodeOptions, Decoder, Error, Limits, PixelFormat};

fn read(name: &str) -> Vec<u8> {
    std::fs::read(synthetic_dir().join(name)).unwrap()
}

fn strict() -> DecodeOptions {
    DecodeOptions::new(PixelFormat::Rgb)
}

fn lenient() -> DecodeOptions {
    strict().with_strict(false)
}

/// Where the entropy-coded data of the first scan starts.
fn first_scan_data(data: &[u8]) -> usize {
    restart_segments(data).0.len()
}

#[test]
fn intact_files_decode_the_same_strict_or_not() {
    let mut decoder = Decoder::new();
    for (name, data) in synthetic_files() {
        let a = decode_with(&mut decoder, &data, &strict());
        let b = decode_with(&mut decoder, &data, &lenient());
        assert_eq!(a, b, "{name}");
        // the last scan of the truncated progressive file is complete: it decodes strict
        assert!(a.is_ok(), "{name}");
    }
}

#[test]
fn a_file_without_eoi_decodes() {
    let mut decoder = Decoder::new();
    for (name, data) in synthetic_files() {
        let cut = &data[..data.len() - 2];
        assert_eq!(
            decode_with(&mut decoder, cut, &strict()),
            decode_with(&mut decoder, &data, &strict()),
            "{name}"
        );
    }
}

#[test]
fn scan_data_cut_short_is_an_error() {
    let mut decoder = Decoder::new();
    for (name, data) in synthetic_files() {
        let start = first_scan_data(&data);
        let cut = [&data[..start + (data.len() - start) / 3], &[0xFF, 0xD9]].concat();
        let got = decode_with(&mut decoder, &cut, &strict());
        if name.contains("arithmetic") {
            // the arithmetic decoder reads zeros past the data, as in libjpeg, which does not
            // warn: only a code it cannot decode shows
            continue;
        }
        // a progressive file may be cut in the headers of a later scan
        let progressive = name.contains("progressive");
        assert!(
            matches!(got, Err(Error::TruncatedData | Error::CorruptData))
                || progressive && got.is_err(),
            "{name}: {got:?}"
        );
        let lenient = decode_with(&mut decoder, &cut, &lenient());
        assert!(lenient.is_ok() || progressive, "{name}: {lenient:?}");
    }
}

#[test]
fn codes_that_no_table_has_are_an_error() {
    let mut decoder = Decoder::new();
    for name in [
        "odd-444.jpg",
        "odd-420-progressive.jpg",
        "odd-lossless-1.jpg",
        "odd-gray.jpg",
    ] {
        let mut data = read(name);
        let start = first_scan_data(&data);
        // all ones: no Huffman table has a code of 16 ones
        let ones = [0xFF, 0x00].repeat(16);
        data.splice(start + 4..start + 4 + ones.len(), ones);
        assert_eq!(
            decode_with(&mut decoder, &data, &strict()),
            Err(Error::CorruptData),
            "{name}"
        );
        assert!(
            decode_with(&mut decoder, &data, &lenient()).is_ok(),
            "{name}"
        );
    }
}

#[test]
fn a_wrong_restart_marker_is_an_error() {
    let mut decoder = Decoder::new();
    for name in [
        "odd-420-restart-every-mcu.jpg",
        "odd-444-restart-every-row.jpg",
    ] {
        let mut data = read(name);
        let (head, segments) = restart_segments(&data);
        // the end of the second segment: RST1 becomes RST3
        let at = head.len() + segments[0].len() + segments[1].len() - 1;
        assert_eq!(data[at], 0xD1);
        data[at] = 0xD3;
        assert_eq!(
            decode_with(&mut decoder, &data, &strict()),
            Err(Error::CorruptData),
            "{name}"
        );
        assert!(
            decode_with(&mut decoder, &data, &lenient()).is_ok(),
            "{name}"
        );
    }
}

/// A progressive frame declares its size: a scan far too short for it is refused before its
/// coefficients are allocated; a frame over the memory limit is refused in any mode.
#[test]
fn a_large_frame_with_little_data_is_refused_before_allocating() {
    let mut decoder = Decoder::new();
    let mut data = read("odd-420-progressive.jpg");
    common::patch_frame_size(&mut data, 8000, 8000);
    let start = first_scan_data(&data);
    let data = [&data[..start + 100], &[0xFF, 0xD9]].concat();
    let options = DecodeOptions::new(PixelFormat::Gray);
    let mut out = vec![0; 8000 * 8000];
    assert_eq!(
        decoder.decode_into(&data, &options, &mut out, 8000),
        Err(Error::TruncatedData)
    );
    let small = Limits::default().with_max_memory(64 << 20);
    let lenient = options.with_strict(false).with_limits(small);
    assert_eq!(
        decoder.decode_into(&data, &lenient, &mut out, 8000),
        Err(Error::LimitExceeded)
    );
    let few = Limits::default().with_max_pixels(4000 * 4000);
    assert_eq!(
        decoder.decode_into(&data, &options.with_limits(few), &mut out, 8000),
        Err(Error::LimitExceeded)
    );
    assert_eq!(
        decoder.decode_into(&data, &options.with_max_frame(512, 512), &mut out, 8000),
        Err(Error::FrameTooLarge)
    );
}
