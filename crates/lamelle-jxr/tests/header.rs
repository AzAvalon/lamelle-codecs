//! What `read_header` says of the fixtures.
#![allow(clippy::unwrap_used)]

mod common;

use common::goldens;
use lamelle_jxr::{
    Chroma, ColorSpace, DecodeOptions, Decoder, Error, PixelFormat, SampleType, Scale, read_header,
};

#[test]
fn headers_of_the_fixtures() {
    for (name, data, _) in goldens() {
        let header = read_header(&data).unwrap();
        assert_eq!((header.width, header.height), (56, 40), "{name}");
        let (format, sample, channels, alpha) = match name.split('-').next().unwrap() {
            "bgr24" => (PixelFormat::Bgr, SampleType::U8, 3, false),
            "gray8" => (PixelFormat::Gray, SampleType::U8, 1, false),
            "gray16" => (PixelFormat::Gray, SampleType::U16, 1, false),
            "rgb48" => (PixelFormat::Rgb, SampleType::U16, 3, false),
            "bgra32p" | "bgra32i" => (PixelFormat::Bgra, SampleType::U8, 3, true),
            _ => (PixelFormat::Rgba, SampleType::U16, 3, true),
        };
        assert_eq!(
            (header.format, header.sample, header.channels, header.alpha),
            (format, sample, channels, alpha),
            "{name}"
        );
        assert_eq!(header.frequency_mode, !name.contains("spatial"), "{name}");
        let tiles = if name.contains("tiled") { 2 } else { 1 };
        assert_eq!(
            (header.tile_widths.len(), header.tile_heights.len()),
            (tiles, tiles),
            "{name}"
        );
        if name.contains("-o0") {
            assert_eq!(header.overlap, 0, "{name}");
        }
        let gray = name.starts_with("gray");
        let color = if gray {
            ColorSpace::Gray
        } else {
            ColorSpace::Rgb
        };
        let coded = if gray || name.contains("yonly") {
            ColorSpace::Gray
        } else if name.contains("420") {
            ColorSpace::Yuv(Chroma::Cs420)
        } else if name.contains("422") {
            ColorSpace::Yuv(Chroma::Cs422)
        } else {
            ColorSpace::Yuv(Chroma::Cs444)
        };
        assert_eq!((header.color, header.coded), (color, coded), "{name}");
        assert_eq!(header.scaled_size(Scale::Sixteenth), (4, 3), "{name}");
        assert_eq!(header.scaled_size(Scale::Quarter), (14, 10), "{name}");
    }
}

/// The codestream of the fixture `name`, its `OUTPUT_BITDEPTH` (the low four bits of its byte 11)
/// set to `code`.
fn with_bit_depth(name: &str, code: u8) -> Vec<u8> {
    let data = std::fs::read(common::data_dir().join(name)).unwrap();
    let start = data.windows(8).position(|it| it == b"WMPHOTO\0").unwrap();
    let mut codestream = data[start..].to_vec();
    codestream[11] = codestream[11] & 0xf0 | code;
    codestream
}

/// Packed RGB (555, 565, 101010) is no sample type this decoder writes: `output_size` refuses it
/// as the decode does.
#[test]
fn packed_rgb_is_another_sample_type() {
    let mut decoder = Decoder::new();
    let options = DecodeOptions::default();
    for code in [8, 9, 10] {
        let data = with_bit_depth("bgr24-o2.jxr", code);
        assert_eq!(
            read_header(&data).unwrap().sample,
            SampleType::Other,
            "{code}"
        );
        assert_eq!(
            decoder.output_size(&data, &options),
            Err(Error::Unsupported)
        );
        assert_eq!(
            decoder.decode_into(&data, &options, &mut [0; 1 << 16], 168),
            Err(Error::Unsupported)
        );
    }
    // 10-bit gray is not packed
    let data = with_bit_depth("gray8-o2.jxr", 9);
    assert_eq!(read_header(&data).unwrap().sample, SampleType::U16);
    let size = decoder.output_size(&data, &options).unwrap();
    let mut out = vec![0; size.width as usize * size.height as usize];
    assert_eq!(
        decoder.decode_into_u16(&data, &options, &mut out, size.width as usize),
        Ok(size)
    );
}

/// The colour of an image is its output's (`OUTPUT_CLR_FMT`, the high four bits of byte 11 of
/// the codestream), whatever the coding; what the decode refuses is `SampleType::Other`.
#[test]
fn color_is_that_of_the_output() {
    let decoder = Decoder::new();
    let options = DecodeOptions::default();
    for (code, color, channels) in [
        (0, ColorSpace::Gray, 1),
        (1, ColorSpace::Yuv(Chroma::Cs420), 3),
        (2, ColorSpace::Yuv(Chroma::Cs422), 3),
        (3, ColorSpace::Yuv(Chroma::Cs444), 3),
        (4, ColorSpace::Other, 4),
    ] {
        let mut data = with_bit_depth("bgr24-o2.jxr", 0);
        data[11] = data[11] & 0x0f | code << 4;
        let header = read_header(&data).unwrap();
        assert_eq!(
            (header.color, header.coded, header.channels),
            (color, ColorSpace::Yuv(Chroma::Cs444), channels),
            "{code}"
        );
        assert_eq!(header.sample, SampleType::Other, "{code}");
        assert_eq!(
            decoder.output_size(&data, &options),
            Err(Error::Unsupported),
            "{code}"
        );
    }
}
