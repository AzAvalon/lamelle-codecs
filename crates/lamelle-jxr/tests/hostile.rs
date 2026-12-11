//! Malformed input: every byte flipped, every truncation, crafted headers. Each decode ends in
//! pixels or an error, never a panic; where jxr 0.5.3 decodes the damaged file too, the pixels are
//! its own. Nothing is allocated for what a header declares.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use common::{data_dir, decode, goldens};
use lamelle_jxr::{DecodeOptions, Decoder, Error, Limits, Scale};

thread_local! {
    /// The largest allocation of this thread since the last [`largest_allocation`].
    static LARGEST: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

// SAFETY: allocations are left to `System`.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = LARGEST.try_with(|it| it.set(it.get().max(layout.size())));
        // SAFETY: the caller's promises are passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The largest allocation of `run` on this thread.
fn largest_allocation<T>(run: impl FnOnce() -> T) -> (usize, T) {
    LARGEST.set(0);
    let result = run();
    (LARGEST.get(), result)
}

/// Fewer inputs under Miri and the sanitizers (`LAMELLE_TEST_REDUCED`).
fn reduced() -> bool {
    cfg!(miri) || std::env::var_os("LAMELLE_TEST_REDUCED").is_some()
}

fn options() -> [DecodeOptions; 3] {
    [Scale::Full, Scale::Quarter, Scale::Sixteenth].map(|scale| DecodeOptions {
        scale,
        ..DecodeOptions::default()
    })
}

fn sweep(name: &str, damaged: &[u8], decoder: &mut Decoder) {
    for options in options() {
        let ours = decode(decoder, damaged, &options, 0);
        assert_ne!(ours, Err(Error::Internal), "{name}");
        #[cfg(not(target_family = "wasm"))]
        if options.scale == Scale::Full
            && let Ok(ours) = &ours
            && let Some(theirs) = jxr_full(damaged)
        {
            assert!(*ours == theirs, "{name}: pixels other than jxr's");
        }
    }
}

/// jxr's pixels of a file it decodes, in the format lamelle-jxr gives natively (gray, RGB or BGR
/// without alpha; `None` for the others).
#[cfg(not(target_family = "wasm"))]
fn jxr_full(data: &[u8]) -> Option<Vec<u8>> {
    let header = lamelle_jxr::read_header(data).ok()?;
    if header.alpha {
        return None;
    }
    let layout = match (header.channels, header.format) {
        (1, _) => jxr::ChannelLayout::Luma,
        (_, lamelle_jxr::PixelFormat::Bgr) => jxr::ChannelLayout::Bgr,
        (_, lamelle_jxr::PixelFormat::Rgb) => jxr::ChannelLayout::Rgb,
        _ => return None,
    };
    let format = if header.sample == lamelle_jxr::SampleType::U8 {
        jxr::PixelFormat::U8(layout)
    } else {
        jxr::PixelFormat::U16(layout)
    };
    let image = jxr::JxrView::parse(data)
        .and_then(|view| view.decoder().decode(&jxr::DecodeRequest::new(format)))
        .ok()?;
    match image.samples {
        jxr::DecodedSamples::U8(samples) => Some(samples),
        jxr::DecodedSamples::U16(samples) => {
            Some(samples.iter().flat_map(|it| it.to_le_bytes()).collect())
        }
        _ => None,
    }
}

#[test]
fn every_byte_flipped() {
    let mut decoder = Decoder::new();
    // every byte in an optimised build, a sample of them in a debug one
    let step = if reduced() {
        97
    } else if cfg!(debug_assertions) {
        11
    } else {
        1
    };
    for (name, data, _) in goldens().into_iter().filter(|(name, ..)| {
        [
            "bgr24-o1",
            "gray8-tiled-spatial",
            "gray16-o2",
            "bgr24-420",
            "bgra32p-tiled",
        ]
        .iter()
        .any(|it| name.starts_with(it))
    }) {
        for at in (0..data.len()).step_by(step) {
            for mask in [0x01, 0x80, 0xff] {
                let mut damaged = data.clone();
                damaged[at] ^= mask;
                sweep(
                    &format!("{name} byte {at} ^ {mask:#x}"),
                    &damaged,
                    &mut decoder,
                );
            }
        }
    }
}

#[test]
fn every_truncation() {
    let mut decoder = Decoder::new();
    let step = if reduced() {
        61
    } else if cfg!(debug_assertions) {
        7
    } else {
        1
    };
    for (name, data, _) in goldens()
        .into_iter()
        .take(if reduced() { 3 } else { usize::MAX })
    {
        for len in (0..data.len()).step_by(step) {
            sweep(&format!("{name} cut at {len}"), &data[..len], &mut decoder);
        }
    }
}

#[test]
fn crafted_streams_end_in_an_error() {
    let dir = data_dir().join("hostile");
    let mut decoder = Decoder::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let data = std::fs::read(&path).unwrap();
        for options in options() {
            let result = decode(&mut decoder, &data, &options, 0);
            assert!(
                result.is_err() && result != Err(Error::Internal),
                "{}: {result:?}",
                path.display()
            );
        }
    }
}

/// 4096 × 4096 tiles of four packets: an index of 2^26 entries, of which the 8 KB file holds
/// none.
#[test]
fn a_declared_tile_index_is_not_allocated() {
    let data = std::fs::read(data_dir().join("hostile/tile-index-4096x4096.jxr")).unwrap();
    let (largest, result) = largest_allocation(|| lamelle_jxr::read_header(&data));
    assert_eq!(result, Err(Error::TruncatedData));
    assert!(largest <= 16 * data.len(), "{largest} bytes allocated");
    let mut decoder = Decoder::new();
    let (largest, result) = largest_allocation(|| decode(&mut decoder, &data, &options()[2], 0));
    assert_eq!(result, Err(Error::TruncatedData));
    assert!(largest <= 16 * data.len(), "{largest} bytes allocated");
}

#[test]
fn limits_refuse_before_allocating() {
    let (_, data, _) = goldens().into_iter().next().unwrap();
    let mut decoder = Decoder::new();
    let options = DecodeOptions {
        limits: Limits {
            max_pixels: 100,
            ..Limits::default()
        },
        ..DecodeOptions::default()
    };
    assert_eq!(
        decode(&mut decoder, &data, &options, 0),
        Err(Error::LimitExceeded)
    );
    let options = DecodeOptions {
        limits: Limits {
            max_memory: 10,
            ..Limits::default()
        },
        ..DecodeOptions::default()
    };
    assert_eq!(
        decode(&mut decoder, &data, &options, 0),
        Err(Error::LimitExceeded)
    );
}

#[test]
fn small_buffers_and_strides_are_refused() {
    let (_, data, _) = goldens().into_iter().next().unwrap();
    let mut decoder = Decoder::new();
    let options = DecodeOptions::default();
    let size = decoder.output_size(&data, &options).unwrap();
    let row = size.width as usize * size.channels;
    let mut out = vec![0; row * size.height as usize - 1];
    assert_eq!(
        decoder.decode_into(&data, &options, &mut out, row),
        Err(Error::InvalidBufferSize)
    );
    let mut out = vec![0; row * size.height as usize];
    assert_eq!(
        decoder.decode_into(&data, &options, &mut out, row - 1),
        Err(Error::InvalidBufferSize)
    );
    let mut wide = vec![0_u16; row * size.height as usize];
    assert_eq!(
        decoder.decode_into_u16(&data, &options, &mut wide, row),
        Err(Error::InvalidRequest)
    );
}

#[test]
fn not_jpeg_xr() {
    for data in [&b""[..], b"II", b"II\xbc\x01", b"WMPHOTO\0", &[0xff; 64]] {
        assert!(lamelle_jxr::read_header(data).is_err());
    }
}
