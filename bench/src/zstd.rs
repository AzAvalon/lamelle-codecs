//! zstd frames: the sets of `.zst` files, and each decoder compared, decoding into a caller's
//! buffer.

use crate::decoders::Error;
use std::path::{Path, PathBuf};

/// The decoders of the native run: id, library, variant, the `LAMELLE_ZSTD_SIMD` cap of the child.
pub const DECODERS: [(&str, &str, &str, Option<&str>); 5] = [
    ("lamelle-zstd", "lamelle-zstd", "simd", None),
    (
        "lamelle-zstd-scalar",
        "lamelle-zstd",
        "scalar",
        Some("scalar"),
    ),
    ("libzstd", "libzstd", "plain", None),
    ("ruzstd", "ruzstd", "plain", None),
    ("petunia-zstd", "petunia-zstd", "plain", None),
];

/// The largest content a frame of the corpora may have (the buffer of `content`).
const MOST: usize = 256 << 20;

/// A zstd decoder that keeps its state from one frame to the next.
pub trait Unzstd {
    /// Decodes the frame `src` into `out` (exactly its content's size); the bytes written.
    fn decode(&mut self, src: &[u8], out: &mut [u8]) -> Result<usize, Error>;
}

/// lamelle-zstd, checksums verified (its default).
#[derive(Default)]
pub struct Lamelle(pub lamelle_zstd::Decoder);

impl Unzstd for Lamelle {
    fn decode(&mut self, src: &[u8], out: &mut [u8]) -> Result<usize, Error> {
        Ok(self.0.decode_into(src, out)?)
    }
}

/// libzstd (C) through the `zstd` crate, a reused context: the reference of the bytes.
#[cfg(not(target_family = "wasm"))]
pub struct Libzstd(zstd::bulk::Decompressor<'static>);

#[cfg(not(target_family = "wasm"))]
impl Libzstd {
    pub fn new() -> Result<Self, Error> {
        Ok(Self(zstd::bulk::Decompressor::new()?))
    }
}

#[cfg(not(target_family = "wasm"))]
impl Unzstd for Libzstd {
    fn decode(&mut self, src: &[u8], out: &mut [u8]) -> Result<usize, Error> {
        Ok(self.0.decompress_to_buffer(src, out)?)
    }
}

/// ruzstd, a reused frame decoder.
#[derive(Default)]
pub struct Ruzstd(ruzstd::decoding::FrameDecoder);

impl Unzstd for Ruzstd {
    fn decode(&mut self, src: &[u8], out: &mut [u8]) -> Result<usize, Error> {
        self.0
            .decode_all(src, out)
            .map_err(|it| format!("ruzstd: {it:?}").into())
    }
}

/// petunia-zstd (MPL-2.0), a reused decoder.
#[derive(Default)]
pub struct Petunia(petunia_zstd::Decoder);

impl Unzstd for Petunia {
    fn decode(&mut self, src: &[u8], out: &mut [u8]) -> Result<usize, Error> {
        self.0
            .decode_frame(src, out)
            .map(|it| it.written)
            .map_err(|it| format!("petunia-zstd: {it:?}").into())
    }
}

/// The decoder of an id (`lamelle-zstd-scalar` is `lamelle-zstd`, capped by its environment).
pub fn decoder(id: &str) -> Result<Box<dyn Unzstd>, Error> {
    Ok(match id {
        "lamelle-zstd" | "lamelle-zstd-scalar" => Box::new(Lamelle::default()),
        #[cfg(not(target_family = "wasm"))]
        "libzstd" => Box::new(Libzstd::new()?),
        "ruzstd" => Box::new(Ruzstd::default()),
        "petunia-zstd" => Box::new(Petunia::default()),
        other => return Err(format!("unknown zstd decoder {other}").into()),
    })
}

/// A zstd frame and the size of its content.
pub struct Frame {
    pub name: String,
    pub data: Vec<u8>,
    pub len: usize,
}

/// The `.zst` files of `dir`, sorted by name.
pub fn files_of(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)?
        .map(|entry| entry.map(|it| it.path()))
        .collect::<Result<_, _>>()?;
    paths.retain(|path| path.extension().is_some_and(|it| it == "zst"));
    paths.sort();
    Ok(paths)
}

/// The content of a frame, decoded by lamelle-zstd (setup only: never timed). On a native run
/// every decoder's bytes, lamelle-zstd's included, are then compared with libzstd's.
pub fn content(src: &[u8]) -> Result<Vec<u8>, Error> {
    Ok(lamelle_zstd::Decoder::new().decode_to_vec(src, MOST)?)
}

/// The frames of `files`, with their content's size.
pub fn read(files: &[PathBuf]) -> Result<Vec<Frame>, Error> {
    files
        .iter()
        .map(|path| {
            let data = std::fs::read(path)?;
            Ok(Frame {
                name: path
                    .file_name()
                    .map(|it| it.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                len: content(&data)?.len(),
                data,
            })
        })
        .collect()
}

/// libzstd's content of a frame (the streaming decoder: no size needed).
#[cfg(not(target_family = "wasm"))]
pub fn reference(src: &[u8]) -> Result<Vec<u8>, Error> {
    Ok(zstd::stream::decode_all(src)?)
}

/// One pass over `frames`, each into the front of `out`; milliseconds.
pub fn pass(decoder: &mut dyn Unzstd, frames: &[Frame], out: &mut [u8]) -> Result<f64, Error> {
    let start = std::time::Instant::now();
    for frame in frames {
        let dst = out.get_mut(..frame.len).ok_or("buffer too small")?;
        let written = decoder.decode(std::hint::black_box(&frame.data), dst)?;
        if written != frame.len {
            return Err(format!("{}: {written} bytes, not {}", frame.name, frame.len).into());
        }
    }
    std::hint::black_box(&out);
    Ok(start.elapsed().as_secs_f64() * 1e3)
}

/// Two warm-up passes, then the median of `reps` passes, and the fastest; milliseconds.
pub fn time(decoder: &mut dyn Unzstd, frames: &[Frame], reps: usize) -> Result<(f64, f64), Error> {
    let largest = frames.iter().map(|it| it.len).max().unwrap_or(0);
    let mut out = vec![0; largest];
    pass(decoder, frames, &mut out)?;
    pass(decoder, frames, &mut out)?;
    let mut times = (0..reps)
        .map(|_| pass(decoder, frames, &mut out))
        .collect::<Result<Vec<_>, _>>()?;
    times.sort_by(f64::total_cmp);
    Ok((
        times.get(times.len() / 2).copied().unwrap_or(f64::NAN),
        times.first().copied().unwrap_or(f64::NAN),
    ))
}
