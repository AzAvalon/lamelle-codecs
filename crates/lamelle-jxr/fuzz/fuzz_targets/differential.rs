//! A mode byte, then any bytes as a JPEG XR file, decoded by lamelle-jxr and by jxr 0.5.3, from
//! which it derives: both decode it to the same pixels, or both refuse it.
#![no_main]

use lamelle_jxr::fuzzing::{decode_with, options};
use lamelle_jxr::{ColorSpace, Decoder, PixelFormat, SampleType, Scale};

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let Some((&mode, stream)) = data.split_first() else {
        return;
    };
    let mut options = options(mode);
    options.format = PixelFormat::Native;
    let ours = decode_with(&mut Decoder::new(), stream, &options);
    let Ok(header) = lamelle_jxr::read_header(stream) else {
        assert!(ours.is_err());
        return;
    };
    let layout = match (header.format, header.channels) {
        (_, 1) if header.alpha => jxr::ChannelLayout::LumaAlpha,
        (_, 1) => jxr::ChannelLayout::Luma,
        (PixelFormat::Bgr, _) => jxr::ChannelLayout::Bgr,
        (PixelFormat::Bgra, _) => jxr::ChannelLayout::Bgra,
        (PixelFormat::Rgba, _) => jxr::ChannelLayout::Rgba,
        _ => jxr::ChannelLayout::Rgb,
    };
    let format = match header.sample {
        SampleType::U8 => jxr::PixelFormat::U8(layout),
        SampleType::U16 => jxr::PixelFormat::U16(layout),
        _ => {
            assert!(ours.is_err(), "decoded a sample type it refuses");
            return;
        }
    };
    let mut request = jxr::DecodeRequest::new(format).with_scale(match options.scale {
        Scale::Quarter => jxr::DecodeScale::Quarter,
        Scale::Sixteenth => jxr::DecodeScale::Sixteenth,
        _ => jxr::DecodeScale::Full,
    });
    request.limits.max_pixels = options.limits.max_pixels;
    request.backend = jxr::BackendRequest::Cpu;
    let theirs = jxr::JxrView::parse(stream)
        .and_then(|view| view.decoder().decode(&request))
        .ok()
        .and_then(|image| match image.samples {
            jxr::DecodedSamples::U8(samples) => Some(samples),
            jxr::DecodedSamples::U16(samples) => {
                Some(samples.iter().flat_map(|it| it.to_le_bytes()).collect())
            }
            _ => None,
        });
    match (&ours, &theirs) {
        (Ok(ours), Some(theirs)) => assert!(ours == theirs, "pixels differ from jxr's"),
        (Err(_), None) => {}
        // lamelle-jxr refuses what its limits (memory) refuse earlier than jxr's
        (Err(lamelle_jxr::Error::LimitExceeded), Some(_)) => {}
        // a colour image coded as luma alone: jxr refuses it, lamelle-jxr decodes it as jxrlib
        (Ok(_), None) if header.coded == ColorSpace::Gray && header.channels == 3 => {}
        _ => panic!("lamelle-jxr: {:?}, jxr: {}", ours.as_ref().err(), theirs.is_some()),
    }
});
