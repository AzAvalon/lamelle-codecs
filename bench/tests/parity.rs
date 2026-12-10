//! lamelle-jpeg gives libjpeg-turbo's bytes: every file of the synthetic set and of the
//! directories in `LAMELLE_JPEG_CORPUS` (separated by `:`; real tiles stay outside the
//! repository), in RGB, RGBA and gray, at every scale, and as tiles with JPEGTABLES.
//! `LAMELLE_JPEG_SIMD` picks the instruction set, as for every test.
#![cfg(not(target_family = "wasm"))]

use lamelle_codecs_bench::corpus::{Tile, read_dir, split_tables, synthetic_dir};
use lamelle_codecs_bench::decoders::{Decode, Format, Lamelle, Turbo};
use std::path::PathBuf;

fn corpora() -> Vec<(PathBuf, Vec<Tile>)> {
    let mut dirs = vec![synthetic_dir()];
    if let Ok(extra) = std::env::var("LAMELLE_JPEG_CORPUS") {
        dirs.extend(
            extra
                .split(':')
                .filter(|it| !it.is_empty())
                .map(PathBuf::from),
        );
    }
    dirs.into_iter()
        .map(|dir| {
            let tiles = read_dir(&dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display()));
            (dir, tiles)
        })
        .collect()
}

fn decode(
    decoder: &mut impl Decode,
    data: &[u8],
    format: Format,
    eighths: u8,
) -> Result<Vec<u8>, String> {
    let (width, height) = decoder.size(data, eighths).map_err(|it| it.to_string())?;
    let stride = width * format.bytes_per_pixel();
    let mut out = vec![0; stride * height];
    decoder
        .decode(data, format, eighths, &mut out, stride)
        .map_err(|it| it.to_string())?;
    Ok(out)
}

#[test]
fn lamelle_jpeg_gives_the_bytes_of_libjpeg_turbo() {
    let (mut lamelle, mut turbo) = (Lamelle::default(), Turbo::new().unwrap());
    let mut failures = Vec::new();
    let mut checks = 0;
    for (dir, tiles) in corpora() {
        for tile in &tiles {
            let lossless = lamelle
                .0
                .read_header(&tile.data)
                .is_ok_and(|it| it.coding == lamelle_jpeg::Coding::Lossless);
            for format in [Format::Rgb, Format::Rgba, Format::Gray] {
                for eighths in if lossless { 8..=8 } else { 1..=8 } {
                    // What libjpeg-turbo refuses (gray from lossless RGB) is not compared.
                    let Ok(expected) = decode(&mut turbo, &tile.data, format, eighths) else {
                        continue;
                    };
                    checks += 1;
                    match decode(&mut lamelle, &tile.data, format, eighths) {
                        Ok(got) if got == expected => {}
                        Ok(got) => {
                            let differ = got.iter().zip(&expected).filter(|(a, b)| a != b).count();
                            failures.push(format!(
                                "{}/{} {format:?} {eighths}/8: {differ} bytes differ",
                                dir.display(),
                                tile.name
                            ));
                        }
                        Err(error) => failures.push(format!(
                            "{}/{} {format:?} {eighths}/8: {error}",
                            dir.display(),
                            tile.name
                        )),
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {checks} decodes differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(checks > 0);
}

#[test]
fn tiles_with_jpegtables_give_the_bytes_of_the_whole_file() {
    let (mut whole, mut turbo) = (Lamelle::default(), Turbo::new().unwrap());
    let mut tiled = lamelle_jpeg::Decoder::new();
    for (dir, tiles) in corpora() {
        for tile in &tiles {
            let Some((tables, image)) = split_tables(&tile.data) else {
                continue;
            };
            let Ok(expected) = decode(&mut turbo, &tile.data, Format::Rgb, 8) else {
                continue;
            };
            tiled.set_tables(&tables).unwrap();
            let (width, height) = tiled.read_header(&image).unwrap().scaled_size(8);
            let mut got = vec![0; 3 * width as usize * height as usize];
            let options = lamelle_jpeg::DecodeOptions::new(lamelle_jpeg::PixelFormat::Rgb);
            tiled
                .decode_into(&image, &options, &mut got, 3 * width as usize)
                .unwrap();
            assert!(got == expected, "{}/{}", dir.display(), tile.name);
            assert_eq!(
                decode(&mut whole, &tile.data, Format::Rgb, 8).unwrap(),
                expected
            );
        }
    }
}
