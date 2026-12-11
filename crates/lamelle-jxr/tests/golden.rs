//! Pixels against jxrlib's (tests/data/golden.tsv: every fixture at full size, in its own pixel
//! format) and, at 1/4 and 1/16, against jxr 0.5.3, whose reduced scales lamelle-jxr keeps.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{decode, fnv1a64, goldens};
use lamelle_jxr::{DecodeOptions, Decoder, PixelFormat, Region, Scale};

#[test]
fn full_size_is_jxrlib() {
    let mut decoder = Decoder::new();
    let mut wrong = Vec::new();
    for (name, data, expected) in goldens() {
        for pad in [0, 7] {
            let pixels = decode(&mut decoder, &data, &DecodeOptions::default(), pad)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            if fnv1a64(&pixels) != expected {
                wrong.push(format!("{name} (pad {pad})"));
            }
        }
    }
    assert!(wrong.is_empty(), "pixels differ from jxrlib: {wrong:?}");
}

#[test]
fn a_region_is_the_crop_of_the_whole() {
    let mut decoder = Decoder::new();
    for (name, data, _) in goldens() {
        let whole = DecodeOptions::default();
        let size = decoder.output_size(&data, &whole).unwrap();
        let pixels = decode(&mut decoder, &data, &whole, 0).unwrap();
        let bytes = pixels.len() / (size.width as usize * size.height as usize);
        for region in [
            Region {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            Region {
                x: 5,
                y: 3,
                width: 17,
                height: 21,
            },
            Region {
                x: 16,
                y: 16,
                width: size.width - 16,
                height: size.height - 16,
            },
        ] {
            let options = DecodeOptions {
                region: Some(region),
                ..DecodeOptions::default()
            };
            let part = decode(&mut decoder, &data, &options, 3).unwrap();
            let mut crop = Vec::new();
            for y in region.y..region.y + region.height {
                let start = (y * size.width + region.x) as usize * bytes;
                crop.extend_from_slice(&pixels[start..start + region.width as usize * bytes]);
            }
            assert!(part == crop, "{name} {region:?}");
        }
    }
}

#[test]
fn formats_convert_like_the_native_one() {
    let mut decoder = Decoder::new();
    for (name, data, _) in goldens() {
        let header = decoder.read_header(&data).unwrap();
        if header.format != PixelFormat::Bgr || header.sample != lamelle_jxr::SampleType::U8 {
            continue;
        }
        let bgr = decode(&mut decoder, &data, &DecodeOptions::default(), 0).unwrap();
        let options = DecodeOptions {
            format: PixelFormat::Rgb,
            ..DecodeOptions::default()
        };
        let rgb = decode(&mut decoder, &data, &options, 0).unwrap();
        for (a, b) in bgr.chunks(3).zip(rgb.chunks(3)) {
            assert_eq!([a[2], a[1], a[0]], [b[0], b[1], b[2]], "{name}");
        }
    }
}

/// Reduced scales: the same pixels as jxr 0.5.3 (a frequency-mode stream), or an error for both.
#[cfg(not(target_family = "wasm"))]
#[test]
fn reduced_scales_are_jxr() {
    let mut decoder = Decoder::new();
    for (name, data, _) in goldens() {
        let header = decoder.read_header(&data).unwrap();
        for (scale, theirs) in [
            (Scale::Quarter, jxr::DecodeScale::Quarter),
            (Scale::Sixteenth, jxr::DecodeScale::Sixteenth),
        ] {
            let options = DecodeOptions {
                scale,
                ..DecodeOptions::default()
            };
            let ours = decode(&mut decoder, &data, &options, 0);
            let layout = match (header.format, header.channels) {
                (_, 1) if header.alpha => jxr::ChannelLayout::LumaAlpha,
                (_, 1) => jxr::ChannelLayout::Luma,
                (PixelFormat::Bgr, _) => jxr::ChannelLayout::Bgr,
                (PixelFormat::Bgra, _) => jxr::ChannelLayout::Bgra,
                (PixelFormat::Rgba, _) => jxr::ChannelLayout::Rgba,
                _ => jxr::ChannelLayout::Rgb,
            };
            let format = if header.sample == lamelle_jxr::SampleType::U8 {
                jxr::PixelFormat::U8(layout)
            } else {
                jxr::PixelFormat::U16(layout)
            };
            let request = jxr::DecodeRequest::new(format).with_scale(theirs);
            let reference = jxr::JxrView::parse(&data)
                .and_then(|view| view.decoder().decode(&request))
                .map(|image| match image.samples {
                    jxr::DecodedSamples::U8(samples) => samples,
                    jxr::DecodedSamples::U16(samples) => {
                        samples.iter().flat_map(|it| it.to_le_bytes()).collect()
                    }
                    _ => panic!("{name}: jxr sample type"),
                });
            match (ours, reference) {
                (Ok(ours), Ok(reference)) => assert!(ours == reference, "{name} {scale:?}"),
                (Err(_), Err(_)) => assert!(!header.frequency_mode, "{name} {scale:?} refused"),
                // jxr refuses a colour image coded as luma alone, which jxrlib decodes
                (Ok(_), Err(_)) if name.contains("yonly") => {}
                (ours, reference) => panic!(
                    "{name} {scale:?}: {:?} vs {:?}",
                    ours.err(),
                    reference.err()
                ),
            }
        }
    }
}

/// Small streams of soft tiles one macroblock wide, overlap 2, frequency mode, of jxr 0.5.3's
/// encoder (tests/data/regions): at every scale, a region is the crop of the whole picture at that
/// scale, for regions of up to 8 × 8 pixels and for those running to the right and bottom edges.
#[test]
fn a_region_at_every_scale_is_the_crop_of_the_whole() {
    let mut decoder = Decoder::new();
    // every position in an optimised build, a sample of them otherwise
    let step = if cfg!(miri) || std::env::var_os("LAMELLE_TEST_REDUCED").is_some() {
        7
    } else if cfg!(debug_assertions) {
        3
    } else {
        1
    };
    for entry in std::fs::read_dir(common::data_dir().join("regions")).unwrap() {
        let path = entry.unwrap().path();
        let data = std::fs::read(&path).unwrap();
        let header = decoder.read_header(&data).unwrap();
        for scale in [Scale::Full, Scale::Quarter, Scale::Sixteenth] {
            let whole = DecodeOptions {
                scale,
                ..DecodeOptions::default()
            };
            // a quarter of a stream without its low-pass band is refused
            let Ok(size) = decoder.output_size(&data, &whole) else {
                continue;
            };
            let pixels = decode(&mut decoder, &data, &whole, 0).unwrap();
            let bytes = pixels.len() / (size.width as usize * size.height as usize);
            let d = scale.denominator();
            for y in (0..header.height).step_by(step) {
                for x in (0..header.width).step_by(step) {
                    for (width, height) in [(1, 1), (8, 3), (3, 8), (8, 8), (u32::MAX, u32::MAX)] {
                        let region = Region {
                            x,
                            y,
                            width: width.min(header.width - x),
                            height: height.min(header.height - y),
                        };
                        let options = DecodeOptions {
                            region: Some(region),
                            ..whole
                        };
                        let part = decode(&mut decoder, &data, &options, 3).unwrap();
                        let left = (x / d) as usize * bytes;
                        let right = (x + region.width).div_ceil(d) as usize * bytes;
                        let mut crop = Vec::new();
                        for row in y / d..(y + region.height).div_ceil(d) {
                            let start = (row * size.width) as usize * bytes;
                            crop.extend_from_slice(&pixels[start + left..start + right]);
                        }
                        assert!(part == crop, "{} {scale:?} {region:?}", path.display());
                    }
                }
            }
        }
    }
}
