//! A mode byte, then a JPEG stream. Every instruction set of lamelle-jpeg gives the same result,
//! always. Wherever libjpeg-turbo decodes the stream with no error and no warning, and every
//! dequantized coefficient is in range (`IN_RANGE`), lamelle-jpeg gives its bytes too. Beyond the
//! range the pixels follow Bun's rule (the same on every processor), not libjpeg-turbo's.
#![no_main]

use lamelle_jpeg::fuzzing::{IN_RANGE, decode_on_every_isa, options, take_largest_coefficient};
use lamelle_jpeg::{ColorTransform, PixelFormat};
use turbojpeg::{Decompressor, Image, ScalingFactor};

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let Some((&mode, stream)) = data.split_first() else { return };
    // libjpeg-turbo takes the colour transform from the file only.
    let options = options(mode).with_color_transform(ColorTransform::Auto);
    take_largest_coefficient();
    let Some(ours) = decode_on_every_isa(stream, &options) else { return };
    let in_range = take_largest_coefficient() <= IN_RANGE;
    let Ok(mut turbo) = Decompressor::new() else { return };
    let eighths = options.scale_eighths;
    let Ok(()) = turbo.set_scaling_factor(ScalingFactor::new(eighths.into(), 8)) else { return };
    let Ok(header) = turbo.read_header(stream) else { return };
    let scaled = header.scaled(ScalingFactor::new(eighths.into(), 8));
    let format = match options.format {
        PixelFormat::Rgb => turbojpeg::PixelFormat::RGB,
        PixelFormat::Rgba => turbojpeg::PixelFormat::RGBA,
        _ => turbojpeg::PixelFormat::GRAY,
    };
    let pitch = scaled.width * format.size();
    let mut pixels = vec![0; pitch * scaled.height];
    let image = Image { pixels: &mut pixels[..], width: scaled.width, pitch, height: scaled.height, format };
    // An error or a warning (damaged data): libjpeg-turbo's guesses are not compared.
    if turbo.decompress(stream, image).is_err() {
        return;
    }
    match ours {
        Ok(ours) => assert!(ours == pixels || !in_range, "pixels differ from libjpeg-turbo's"),
        Err(error) => panic!("libjpeg-turbo decodes this; lamelle-jpeg: {error}"),
    }
});
