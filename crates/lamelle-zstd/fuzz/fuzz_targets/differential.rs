//! lamelle-zstd against libzstd. Every instruction set of lamelle-zstd gives the same result,
//! always. Frames that libzstd compressed decode to their content (or its start, for a prefix),
//! or `DstSizeTooSmall` when it does not fit. Any other input that both decode gives the same
//! bytes. Where libzstd decodes an input that lamelle-zstd refuses, the error is
//! `CorruptionDetected`: libzstd's fast Huffman decoder accepts streams of literals whose first
//! bits are left unread, which the format (and libzstd's other decoder) refuses.
//!
//! Input: a mode byte (`lamelle_zstd::fuzzing::Mode`), then either zstd frames, or, after a byte
//! of `0xF0` or more, a byte of settings and a content that libzstd compresses first (frames
//! that are valid, of every kind).
#![no_main]

use lamelle_zstd::Error;
use lamelle_zstd::fuzzing::{MAX_OUTPUT, Mode, decode_on_every_isa};
use zstd::zstd_safe::{CParameter, DParameter, ParamSwitch};

/// libzstd's content of `src` (`ZSTD_decompressDCtx`), if it fits in `MAX_OUTPUT`.
fn libzstd(src: &[u8]) -> Option<Vec<u8>> {
    let mut decompressor = zstd::bulk::Decompressor::new().ok()?;
    decompressor.set_parameter(DParameter::WindowLogMax(31)).ok()?;
    let mut out = vec![0; MAX_OUTPUT];
    let len = decompressor.decompress_to_buffer(src, &mut out).ok()?;
    out.truncate(len);
    Some(out)
}

/// `content` compressed as `flags` and `settings` say.
fn compress(flags: u8, settings: u8, content: &[u8]) -> Option<Vec<u8>> {
    let mut compressor = zstd::bulk::Compressor::new(i32::from(settings % 30) - 7).ok()?;
    let mut set = |parameter| compressor.set_parameter(parameter).ok();
    set(CParameter::WindowLog(10 + u32::from(settings >> 5) * 2))?;
    set(CParameter::ContentSizeFlag(flags & 1 != 0))?;
    set(CParameter::ChecksumFlag(flags & 2 != 0))?;
    if flags & 4 != 0 {
        set(CParameter::LiteralCompressionMode(ParamSwitch::Disable))?;
    }
    if flags & 8 != 0 {
        set(CParameter::MaxBlockSize(1024 + u32::from(settings) * 61))?;
    }
    compressor.compress(content).ok()
}

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let Some((&mode, rest)) = data.split_first() else { return };
    let (stream, expected, is_valid) = match rest {
        [flags @ 0xF0..=0xFF, settings, content @ ..] => {
            let Some(frame) = compress(*flags, *settings, content) else { return };
            (frame, Some(content.to_vec()), true)
        }
        _ => (rest.to_vec(), libzstd(rest), false),
    };
    let mode = Mode::new(mode, &stream);
    let ours = decode_on_every_isa(&stream, mode);
    let Some(expected) = expected else { return };
    let want = if mode.prefix {
        Ok(expected[..expected.len().min(mode.output_len)].to_vec())
    } else if expected.len() <= mode.output_len {
        Ok(expected)
    } else {
        Err(Error::DstSizeTooSmall)
    };
    let is_lenient = !is_valid && ours == Err(Error::CorruptionDetected);
    assert!(ours == want || is_lenient, "differs from libzstd: {ours:?}");
});
