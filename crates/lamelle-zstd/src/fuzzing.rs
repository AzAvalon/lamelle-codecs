//! Entry points of the fuzz targets (`fuzz/`), behind the feature `fuzzing`: not part of the API.
//! Each takes any bytes and ends in content or an error. A panic, or the error `Internal` (which
//! the code rules out), is a bug: it panics here so that the fuzzer reports it.
#![allow(clippy::panic, reason = "a fuzz target reports a bug by panicking")]

use crate::{DecodeOptions, Decoder, Error, frame_content_size};

/// The largest output the targets decode into.
pub const MAX_OUTPUT: usize = 4 << 20;

#[cfg(feature = "simd")]
use crate::simd::{available_isas, with_isa};

/// Without the kernels, the safe code is the only instruction set.
#[cfg(not(feature = "simd"))]
fn available_isas() -> Vec<&'static str> {
    vec!["scalar"]
}

#[cfg(not(feature = "simd"))]
fn with_isa<T>(_: &str, run: impl FnOnce() -> T) -> T {
    run()
}

/// Every instruction set of this processor, by name (`scalar` first).
pub fn instruction_sets() -> Vec<&'static str> {
    available_isas()
}

/// Runs `run` with the instruction set `name` on this thread.
pub fn with_instruction_set<T>(name: &str, run: impl FnOnce() -> T) -> T {
    with_isa(name, run)
}

/// What a mode byte asks for.
#[derive(Clone, Copy, Debug)]
pub struct Mode {
    /// [`Decoder::decode_prefix_into`] rather than [`Decoder::decode_into`].
    pub prefix: bool,
    pub verify_checksum: bool,
    /// The length of the output buffer.
    pub output_len: usize,
}

impl Mode {
    /// Bit 0: a prefix; bit 1: no checksum verified; bits 2 and 3: the output is as long as the
    /// content size of the first frame (or [`MAX_OUTPUT`] if it declares none), half of it, or
    /// `bits 4 to 7` times 4099 bytes.
    pub fn new(mode: u8, stream: &[u8]) -> Self {
        let declared = frame_content_size(stream).ok().flatten();
        let declared = declared.map_or(MAX_OUTPUT, |it| it.min(MAX_OUTPUT as u64) as usize);
        let output_len = match mode >> 2 & 3 {
            0 => declared,
            1 => declared / 2,
            2 => (declared + 100).min(MAX_OUTPUT),
            _ => usize::from(mode >> 4) * 4099,
        };
        Self {
            prefix: mode & 1 != 0,
            verify_checksum: mode & 2 == 0,
            output_len,
        }
    }
}

fn checked(error: Error) -> Error {
    if error == Error::Internal {
        panic!("Error::Internal: the code was meant to rule this out");
    }
    error
}

/// Decodes `stream` with `decoder` as `mode` says: the content, or the error.
pub fn decode_with(decoder: &mut Decoder, stream: &[u8], mode: Mode) -> Result<Vec<u8>, Error> {
    decoder.set_options(DecodeOptions::new().with_verify_checksum(mode.verify_checksum));
    let mut out = vec![0; mode.output_len];
    let written = if mode.prefix {
        decoder.decode_prefix_into(stream, &mut out)
    } else {
        decoder.decode_into(stream, &mut out)
    };
    let written = written.map_err(checked)?;
    assert!(written <= out.len());
    out.truncate(written);
    Ok(out)
}

/// Decodes `stream` at every instruction set and panics unless they all give the same result.
/// A second decode with the same decoder gives it too.
pub fn decode_on_every_isa(stream: &[u8], mode: Mode) -> Result<Vec<u8>, Error> {
    let mut first: Option<Result<Vec<u8>, Error>> = None;
    for isa in instruction_sets() {
        let result = with_instruction_set(isa, || {
            let mut decoder = Decoder::new();
            let result = decode_with(&mut decoder, stream, mode);
            if decode_with(&mut decoder, stream, mode) != result {
                panic!("{isa}: a second decode with the same decoder gave another result");
            }
            result
        });
        match &first {
            None => first = Some(result),
            Some(expected) if *expected != result => {
                panic!("{isa} gives another result than scalar: {result:?} {expected:?}")
            }
            Some(_) => {}
        }
    }
    first.unwrap_or(Err(Error::Internal))
}

/// A mode byte, then any bytes as zstd frames.
pub fn decode(data: &[u8]) {
    let Some((&mode, stream)) = data.split_first() else {
        return;
    };
    let mode = Mode::new(mode, stream);
    let all = decode_on_every_isa(stream, mode);
    // Into a vector of the same size at most, the same result.
    if !mode.prefix {
        let mut decoder = Decoder::new();
        decoder.set_options(DecodeOptions::new().with_verify_checksum(mode.verify_checksum));
        let to_vec = decoder
            .decode_to_vec(stream, mode.output_len)
            .map_err(checked);
        assert_eq!(
            to_vec, all,
            "decode_to_vec gives another result than decode_into"
        );
    }
    // What a prefix holds is the start of all of it.
    if let (false, Ok(all)) = (mode.prefix, &all) {
        let len = all.len() / 2;
        let prefix = Mode {
            prefix: true,
            output_len: len,
            ..mode
        };
        let start = decode_on_every_isa(stream, prefix);
        match start {
            Ok(start) => assert!(all.starts_with(&start) && start.len() == len),
            Err(error) => panic!("decodes whole, but its start fails: {error:?}"),
        }
    }
}

/// The differential target without libzstd: every instruction set alike.
#[cfg(test)]
fn differential_replay(data: &[u8]) {
    decode(data);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// The seeds and regressions of the targets (`fuzz/seeds/<target>/`,
    /// `fuzz/regressions/<target>/`) end in content or an error.
    #[test]
    fn seeds_and_regressions_replay() {
        let fuzz = Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz");
        let mut replayed = 0;
        for kind in ["seeds", "regressions"] {
            for (target, run) in [
                ("decode", decode as fn(&[u8])),
                ("differential", differential_replay),
            ] {
                let Ok(entries) = std::fs::read_dir(fuzz.join(kind).join(target)) else {
                    continue;
                };
                let mut paths: Vec<_> = entries
                    .map(|entry| entry.unwrap().path())
                    .filter(|path| !path.file_name().is_some_and(|it| it == ".gitkeep"))
                    .collect();
                paths.sort();
                // Miri: small files, a few seeds per target
                let max_bytes = if cfg!(miri) { 2048 } else { u64::MAX };
                let max_seeds = if cfg!(miri) { 2 } else { usize::MAX };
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
