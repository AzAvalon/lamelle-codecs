//! What `read_header` says of the fixtures.
#![allow(clippy::unwrap_used)]

mod common;

use common::goldens;
use lamelle_jxr::{ColorSpace, PixelFormat, SampleType, Scale, read_header};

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
        if name.contains("yonly") {
            assert_eq!(header.color, ColorSpace::Gray, "{name}");
        }
        assert_eq!(header.scaled_size(Scale::Sixteenth), (4, 3), "{name}");
        assert_eq!(header.scaled_size(Scale::Quarter), (14, 10), "{name}");
    }
}
