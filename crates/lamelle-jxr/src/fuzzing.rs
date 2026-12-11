//! Entry points of the fuzz targets (`fuzz/`), behind the feature `fuzzing`: not part of the API.
//! Each takes any bytes and ends in an image or an error. A panic, or the error `Internal`
//! (which the code rules out), is a bug: it panics here so that the fuzzer reports it.
#![allow(clippy::panic, reason = "a fuzz target reports a bug by panicking")]

use crate::{DecodeOptions, Decoder, Error, Limits, PixelFormat, Region, SampleType, Scale};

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

/// The largest image the targets decode: larger ones are refused by the limits, as a caller that
/// knows the size of its tiles would refuse them.
const MAX_PIXELS: u64 = 1 << 22;

/// The options a mode byte picks: the scale (bits 0 and 1) and the format (bits 2 to 4).
pub fn options(mode: u8) -> DecodeOptions {
    DecodeOptions {
        scale: match mode & 3 {
            1 => Scale::Quarter,
            2 => Scale::Sixteenth,
            _ => Scale::Full,
        },
        format: match mode >> 2 & 7 {
            1 => PixelFormat::Gray,
            2 => PixelFormat::Rgb,
            3 => PixelFormat::Bgra,
            4 => PixelFormat::GrayAlpha,
            _ => PixelFormat::Native,
        },
        region: None,
        limits: Limits {
            max_pixels: MAX_PIXELS,
            max_memory: 1 << 28,
        },
    }
}

/// Decodes `data` with `decoder` into a buffer of its size; samples of more than 8 bits
/// little-endian.
pub fn decode_with(
    decoder: &mut Decoder,
    data: &[u8],
    options: &DecodeOptions,
) -> Result<Vec<u8>, Error> {
    let header = decoder.read_header(data).map_err(checked)?;
    let size = decoder.output_size(data, options).map_err(checked)?;
    let row = size.width as usize * size.channels;
    let len = row * size.height as usize;
    let result = if header.sample == SampleType::U16 {
        let mut out = vec![0_u16; len];
        decoder
            .decode_into_u16(data, options, &mut out, row)
            .map(|_| out.iter().flat_map(|it| it.to_le_bytes()).collect())
    } else {
        let mut out = vec![0; len];
        decoder
            .decode_into(data, options, &mut out, row)
            .map(|_| out)
    };
    result.map_err(checked)
}

/// Decodes `data` at every instruction set and panics unless they all give the same result.
pub fn decode_on_every_isa(data: &[u8], options: &DecodeOptions) -> Result<Vec<u8>, Error> {
    let mut first: Option<Result<Vec<u8>, Error>> = None;
    for isa in instruction_sets() {
        let result = with_instruction_set(isa, || decode_with(&mut Decoder::new(), data, options));
        match &first {
            None => first = Some(result),
            Some(expected) if *expected != result => panic!("{isa} gives other pixels than scalar"),
            Some(_) => {}
        }
    }
    first.unwrap_or(Err(Error::Internal))
}

fn checked(error: Error) -> Error {
    if error == Error::Internal {
        panic!("Error::Internal: the code was meant to rule this out");
    }
    error
}

/// `data` decoded with `decoder` into rows `pad` samples longer than the picture's, as
/// [`decode_with`] gives it; panics if the padding is written.
fn decode_padded(
    decoder: &mut Decoder,
    data: &[u8],
    options: &DecodeOptions,
    pad: usize,
) -> Result<Vec<u8>, Error> {
    const UNTOUCHED: u16 = 0xa55a;
    let header = decoder.read_header(data).map_err(checked)?;
    let size = decoder.output_size(data, options).map_err(checked)?;
    let row = size.width as usize * size.channels;
    let stride = row + pad;
    let len = (size.height as usize).saturating_sub(1) * stride + row;
    let mut bytes = Vec::with_capacity(row * size.height as usize * 2);
    if header.sample == SampleType::U16 {
        let mut out = vec![UNTOUCHED; len];
        decoder
            .decode_into_u16(data, options, &mut out, stride)
            .map_err(checked)?;
        for line in out.chunks(stride) {
            let (pixels, padding) = line.split_at(row);
            if padding.iter().any(|&it| it != UNTOUCHED) {
                panic!("the padding between rows is written");
            }
            bytes.extend(pixels.iter().flat_map(|it| it.to_le_bytes()));
        }
    } else {
        let [untouched, _] = UNTOUCHED.to_le_bytes();
        let mut out = vec![untouched; len];
        decoder
            .decode_into(data, options, &mut out, stride)
            .map_err(checked)?;
        for line in out.chunks(stride) {
            let (pixels, padding) = line.split_at(row);
            if padding.iter().any(|&it| it != untouched) {
                panic!("the padding between rows is written");
            }
            bytes.extend_from_slice(pixels);
        }
    }
    Ok(bytes)
}

/// A mode byte, four bytes placing a region, a byte of row padding, then a JPEG XR file. The
/// region, decoded into rows that padding longer, is the crop of the whole picture at the same
/// scale, and the padding is left as it was; a fresh decoder gives the same region at every
/// instruction set.
pub fn region(data: &[u8]) {
    let Some((&[mode, x, y, width, height, pad], stream)) = data.split_first_chunk::<6>() else {
        return;
    };
    let mut options = options(mode);
    let mut decoder = Decoder::new();
    let Ok(header) = decoder.read_header(stream).map_err(checked) else {
        return;
    };
    let Ok(whole) = decode_with(&mut decoder, stream, &options) else {
        return;
    };
    let Ok(size) = decoder.output_size(stream, &options) else {
        panic!("output_size refuses what was decoded");
    };
    // the bytes place the region in proportion to the image
    let at = |byte: u8, extent: u32| (u64::from(byte) * u64::from(extent) / 256) as u32;
    let x = at(x, header.width);
    let y = at(y, header.height);
    let region = Region {
        x,
        y,
        width: 1 + at(width, header.width - x),
        height: 1 + at(height, header.height - y),
    };
    options.region = Some(region);
    let Ok(part) = decode_padded(&mut decoder, stream, &options, usize::from(pad & 7)) else {
        panic!("{region:?} refused in a picture that decodes whole");
    };
    let d = options.scale.denominator();
    let pixel = whole.len() / (size.width as usize * size.height as usize);
    let left = (region.x / d) as usize * pixel;
    let right = (region.x + region.width).div_ceil(d) as usize * pixel;
    let mut crop = Vec::with_capacity(part.len());
    for row in region.y / d..(region.y + region.height).div_ceil(d) {
        let start = row as usize * size.width as usize * pixel;
        crop.extend_from_slice(&whole[start + left..start + right]);
    }
    if part != crop {
        panic!("{region:?} is not the crop of the whole picture");
    }
    // the same region by a fresh decoder, at every instruction set
    for isa in instruction_sets() {
        let fresh = with_instruction_set(isa, || {
            decode_padded(
                &mut Decoder::new(),
                stream,
                &options,
                usize::from(pad >> 3 & 7),
            )
        });
        if fresh.as_ref() != Ok(&part) {
            panic!("{region:?} by a fresh decoder at {isa} is not that of a reused one");
        }
    }
}

/// A mode byte, then a JPEG XR file: decoded at every instruction set, and twice with one decoder
/// (its reused storage must not change the result).
pub fn decode(data: &[u8]) {
    let Some((&mode, stream)) = data.split_first() else {
        return;
    };
    let options = options(mode);
    let every = decode_on_every_isa(stream, &options);
    let mut decoder = Decoder::new();
    let _ = decode_with(&mut decoder, stream, &options);
    let again = decode_with(&mut decoder, stream, &options);
    if again != every {
        panic!("a reused decoder gives another result");
    }
}
