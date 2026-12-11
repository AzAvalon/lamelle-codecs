//! Entry points of the fuzz targets (`fuzz/`), behind the feature `fuzzing`: not part of the API.
//! Each takes any bytes and ends in an image or an error. A panic, or the error `Internal`
//! (which the code rules out), is a bug: it panics here so that the fuzzer reports it.
#![allow(clippy::panic, reason = "a fuzz target reports a bug by panicking")]

use crate::coefficients::block::Block;
use crate::{ColorTransform, DecodeOptions, Decoder, Error, Header, Limits, PixelFormat, Result};
use core::cell::Cell;

/// The largest dequantized coefficient (in magnitude) that a JPEG encoder of 8-bit samples can
/// write: the transform of 8-bit samples is at most 1024 in magnitude (scaled by 8), and rounding
/// to a quantization step adds at most half a step; 2047 leaves room for both. Beyond it, the
/// pixels follow Bun's rule (the same on every processor), not libjpeg-turbo's, whose own
/// results differ between its C and vector code there.
pub const IN_RANGE: i32 = 2047;

std::thread_local! {
    static LARGEST: Cell<i32> = const { Cell::new(0) };
}

/// Notes the largest dequantized coefficient of `blocks`.
pub(crate) fn record_coefficients(blocks: &[Block], quant: &Block) {
    let mut largest = LARGEST.get();
    for block in blocks {
        for (&coef, &step) in block.0.iter().zip(&quant.0) {
            largest = largest.max((i32::from(coef) * i32::from(step)).abs());
        }
    }
    LARGEST.set(largest);
}

/// The largest dequantized coefficient (in magnitude) of the decodes since the last call.
pub fn take_largest_coefficient() -> i32 {
    LARGEST.replace(0)
}

/// Every instruction set of this processor, by name (`scalar` first).
pub fn instruction_sets() -> Vec<&'static str> {
    #[cfg(feature = "simd")]
    return crate::simd::available_isas();
    #[cfg(not(feature = "simd"))]
    vec!["scalar"]
}

/// Runs `run` with the instruction set `name` on this thread.
pub fn with_instruction_set<T>(name: &str, run: impl FnOnce() -> T) -> T {
    #[cfg(feature = "simd")]
    return crate::simd::with_isa(name, run);
    #[cfg(not(feature = "simd"))]
    {
        let _ = name;
        run()
    }
}

/// Decodes `data` at every instruction set and panics unless they all give the same result.
pub fn decode_on_every_isa(data: &[u8], options: &DecodeOptions) -> Option<Result<Vec<u8>, Error>> {
    let mut first: Option<Option<Result<Vec<u8>, Error>>> = None;
    for isa in instruction_sets() {
        let result = with_instruction_set(isa, || decode_with(&mut Decoder::new(), data, options));
        match &first {
            None => first = Some(result),
            Some(expected) if *expected != result => panic!("{isa} gives other pixels than scalar"),
            Some(_) => {}
        }
    }
    first.flatten()
}

/// The largest image the targets decode. A larger one is only refused: by `max_frame`, as a
/// caller that knows the size of its tiles would refuse it, then by the limits or the size of
/// the buffer, before anything is allocated.
const MAX_PIXELS: u64 = 1 << 22;
/// A side of [`MAX_PIXELS`].
const MAX_SIDE: u32 = 1 << 11;
/// The memory of a decode: a progressive frame of [`MAX_PIXELS`] takes less than half of it, one
/// of 64 times as many pixels (scaled by 1/8) is refused.
const MAX_MEMORY: u64 = 1 << 26;
/// Samples between the rows of the image, which decoding leaves as they are.
const GAP: usize = 5;

/// The options a mode byte picks: format (bits 0 and 1), scale (bits 2 to 4), colour
/// transform (bits 5 and 6; 3 asks for the planes, [`wants_planes`]) and lenient decoding (bit 7).
pub fn options(mode: u8) -> DecodeOptions {
    let format = match mode & 3 {
        0 => PixelFormat::Rgb,
        1 => PixelFormat::Rgba,
        _ => PixelFormat::Gray,
    };
    let transform = match mode >> 5 & 3 {
        1 => ColorTransform::None,
        2 => ColorTransform::YCbCr,
        _ => ColorTransform::Auto,
    };
    DecodeOptions::new(format)
        .with_scale((mode >> 2 & 7) + 1)
        .with_color_transform(transform)
        .with_strict(mode & 0x80 == 0)
        .with_limits(Limits::default().with_max_memory(MAX_MEMORY))
}

/// Whether a mode byte asks for the planes of the components ([`Decoder::decode_planes_into`]).
pub fn wants_planes(mode: u8) -> bool {
    mode >> 5 & 3 == 3
}

/// Decodes `data` with `decoder`; `None` if its frame is too large to try, once it is refused. An
/// image of more than 8 bits gives its samples little-endian ([`Decoder::decode_into_u16`]). The
/// rows are a few samples apart in the buffer, and given without the gaps.
pub fn decode_with(
    decoder: &mut Decoder,
    data: &[u8],
    options: &DecodeOptions,
) -> Option<Result<Vec<u8>, Error>> {
    let header = match decoder.read_header(data) {
        Ok(header) => header,
        Err(error) => return Some(Err(checked(error))),
    };
    let (width, height) = header.scaled_size(options.scale_eighths);
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        refuse_without_buffer(decoder, data, &header, options);
        return None;
    }
    let row = width as usize * options.format.bytes_per_pixel();
    let height = height as usize;
    let result = if header.is_wide() {
        let run = |out: &mut [u16], stride| decoder.decode_into_u16(data, options, out, stride);
        let result = decode_rows(row, height, 0xA5A5, run);
        result.map(|out| out.iter().flat_map(|it| it.to_le_bytes()).collect())
    } else {
        let run = |out: &mut [u8], stride| decoder.decode_into(data, options, out, stride);
        decode_rows(row, height, 0xA5, run)
    };
    Some(result.map_err(checked))
}

/// Runs `decode` on rows of `row` samples, [`GAP`] apart, which start as `fill`: panics if a
/// sample between them changes. Returns the rows, back to back.
fn decode_rows<S: Copy + PartialEq>(
    row: usize,
    height: usize,
    fill: S,
    decode: impl FnOnce(&mut [S], usize) -> Result<Header>,
) -> Result<Vec<S>> {
    let stride = row + GAP;
    // No gap after the last row: the buffer is as small as it may be.
    let mut out = vec![fill; (stride * height).saturating_sub(GAP)];
    let result = decode(&mut out, stride);
    let rows = out.chunks(stride);
    if rows
        .clone()
        .any(|it| it.iter().skip(row).any(|&sample| sample != fill))
    {
        panic!("a decode wrote between the rows");
    }
    result.map(|_| rows.flat_map(|it| it.iter().take(row)).copied().collect())
}

/// A frame over [`MAX_PIXELS`] is refused: larger than `max_frame`, over the limit of pixels,
/// and with no buffer.
fn refuse_without_buffer(
    decoder: &mut Decoder,
    data: &[u8],
    header: &Header,
    options: &DecodeOptions,
) {
    let small_frame = options.with_max_frame(MAX_SIDE, MAX_SIDE);
    let few_pixels = options.with_limits(options.limits.with_max_pixels(MAX_PIXELS));
    for options in [&small_frame, &few_pixels, options] {
        let result = if header.is_wide() {
            decoder.decode_into_u16(data, options, &mut [], 0)
        } else {
            decoder.decode_into(data, options, &mut [], 0)
        };
        match result {
            Ok(_) => panic!(
                "decoded a frame of {}x{} into no buffer",
                header.width, header.height
            ),
            Err(error) => _ = checked(error),
        }
    }
}

/// The planes of `data` ([`Decoder::decode_planes_into`]), each row as wide as the plane.
pub fn decode_planes_with(
    decoder: &mut Decoder,
    data: &[u8],
    options: &DecodeOptions,
) -> Option<Result<Vec<u8>, Error>> {
    let header = match decoder.read_header(data) {
        Ok(header) => header,
        Err(error) => return Some(Err(checked(error))),
    };
    if u64::from(header.width) * u64::from(header.height) > MAX_PIXELS {
        return None;
    }
    let (mut strides, mut len) = ([0; 4], 0);
    for (index, stride) in strides
        .iter_mut()
        .enumerate()
        .take(header.components.into())
    {
        let (width, height) = header.plane_size(index)?;
        *stride = width as usize;
        len += width as usize * height as usize;
    }
    let strides = strides.get(..header.components.into())?;
    let mut out = vec![0; len];
    let result = decoder.decode_planes_into(data, options, &mut out, strides);
    Some(result.map(|_| out).map_err(checked))
}

/// The headers alone: what they say holds together, and a decode that succeeds read them too.
pub fn header(data: &[u8]) {
    let Some((&mode, stream)) = data.split_first() else {
        return;
    };
    let mut decoder = Decoder::new();
    let Ok(header) = decoder.read_header(stream) else {
        if let Some(Ok(_)) = decode_with(&mut decoder, stream, &options(mode)) {
            panic!("decoded a file whose headers it refuses");
        }
        return;
    };
    assert!(header.width > 0 && header.height > 0 && header.components > 0);
    assert!(header.precision >= 2 && header.precision <= 16);
    for index in 0..usize::from(header.components) {
        let (width, height) = header.plane_size(index).unwrap_or_default();
        assert!(width > 0 && width <= header.width && height > 0 && height <= header.height);
    }
    for eighths in 0..=9 {
        let (width, height) = header.scaled_size(eighths);
        assert!(width > 0 && width <= header.width && height > 0 && height <= header.height);
    }
}

fn checked(error: Error) -> Error {
    if error == Error::Internal {
        panic!("Error::Internal: the code was meant to rule this out");
    }
    error
}

/// A mode byte, then a JPEG stream.
pub fn decode(data: &[u8]) {
    let Some((&mode, stream)) = data.split_first() else {
        return;
    };
    if wants_planes(mode) {
        let _ = decode_planes_with(&mut Decoder::new(), stream, &options(mode));
    } else {
        let _ = decode_with(&mut Decoder::new(), stream, &options(mode));
    }
}

/// A mode byte, a 2-byte little-endian length, a table-specification stream of that length, then
/// an abbreviated JPEG stream; the stream is decoded twice with the same decoder.
pub fn decode_with_tables(data: &[u8]) {
    let Some((&mode, rest)) = data.split_first() else {
        return;
    };
    let Some(([low, high], rest)) = rest.split_first_chunk::<2>() else {
        return;
    };
    let (tables, stream) =
        rest.split_at(usize::from(u16::from_le_bytes([*low, *high])).min(rest.len()));
    let mut decoder = Decoder::new();
    if let Err(error) = decoder.set_tables(tables) {
        checked(error);
    }
    let options = options(mode);
    let first = decode_with(&mut decoder, stream, &options);
    let second = decode_with(&mut decoder, stream, &options);
    if first != second {
        panic!("a second decode with the same decoder gave another result");
    }
}

/// The differential target without libjpeg-turbo: every instruction set alike.
#[cfg(test)]
fn differential_replay(data: &[u8]) {
    decode(data);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// The seeds and regressions of the targets (`fuzz/seeds/<target>/`,
    /// `fuzz/regressions/<target>/`) end in an image or an error.
    #[test]
    fn seeds_and_regressions_replay() {
        let fuzz = Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz");
        let mut replayed = 0;
        for kind in ["seeds", "regressions"] {
            for (target, run) in [
                ("decode", decode as fn(&[u8])),
                ("tables", decode_with_tables),
                ("differential", differential_replay),
                ("header", header),
            ] {
                let Ok(entries) = std::fs::read_dir(fuzz.join(kind).join(target)) else {
                    continue;
                };
                let mut paths: Vec<_> = entries
                    .map(|entry| entry.unwrap().path())
                    .filter(|path| !path.file_name().is_some_and(|it| it == ".gitkeep"))
                    .collect();
                paths.sort();
                // Miri (15 s for a 2 KiB file, 2 minutes for 16 KiB): files of at most 4 KiB, one
                // seed per target, so the decode paths keep UB coverage in about a minute
                let max_bytes = if cfg!(miri) { 4096 } else { u64::MAX };
                let max_seeds = if cfg!(miri) { 1 } else { usize::MAX };
                paths.retain(|path| std::fs::metadata(path).unwrap().len() <= max_bytes);
                if kind == "seeds" {
                    paths.truncate(max_seeds);
                }
                for path in paths {
                    run(&std::fs::read(path).unwrap());
                    replayed += 1;
                }
            }
        }
        assert!(replayed > 0);
    }
}
