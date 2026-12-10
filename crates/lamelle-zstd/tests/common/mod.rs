//! What the integration tests share: contents to compress, and libzstd (not on WebAssembly).
#![allow(dead_code, reason = "each test uses some of it")]

use lamelle_zstd::{Decoder, Result};

/// Whether the tests take fewer inputs (`LAMELLE_TEST_REDUCED`, set by `make msan`, where an
/// unoptimised build runs ~50 times slower).
pub fn reduced() -> bool {
    std::env::var_os("LAMELLE_TEST_REDUCED").is_some()
}

/// xorshift: the same bytes on every run.
pub struct Noise(pub u64);

impl Noise {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, end: u64) -> u64 {
        self.next() % end.max(1)
    }
}

/// Contents of `len` bytes of a few kinds: 16-bit samples of a smooth image with noise (as
/// tiles have), text-like repeats, bytes that do not compress (raw blocks), runs of one byte
/// (RLE blocks), and all of them in turn.
pub fn content(kind: usize, len: usize, seed: u64) -> Vec<u8> {
    let mut noise = Noise(seed | 1);
    let words: Vec<Vec<u8>> = (0..64)
        .map(|_| {
            (0..3 + noise.below(9))
                .map(|_| b'a' + noise.below(26) as u8)
                .collect()
        })
        .collect();
    let mut out = Vec::with_capacity(len + 16);
    while out.len() < len {
        match kind % 5 {
            0 => {
                let at = out.len() as u64 / 2;
                let sample = (at % 512 * 37 + at / 512 * 11 + noise.below(24)) as u16;
                out.extend(sample.to_le_bytes());
            }
            1 => {
                out.extend(&words[noise.below(64) as usize]);
                out.push(b' ');
            }
            2 => out.extend(noise.next().to_le_bytes()),
            3 => {
                let byte = noise.below(4) as u8;
                out.extend(std::iter::repeat_n(byte, 1 + noise.below(5000) as usize));
            }
            _ => {
                let kind = noise.below(4) as usize;
                let part = content(kind, 1 + noise.below(20_000) as usize, noise.next());
                out.extend(part);
            }
        }
    }
    out.truncate(len);
    out
}

/// `src` into a buffer of `room` bytes.
pub fn decode(decoder: &mut Decoder, src: &[u8], room: usize) -> Result<Vec<u8>> {
    let mut out = vec![0xA5; room];
    let written = decoder.decode_into(src, &mut out)?;
    out.truncate(written);
    Ok(out)
}

/// A skippable frame of `len` bytes.
pub fn skippable(len: u32, nibble: u8) -> Vec<u8> {
    let mut frame = (0x184D_2A50u32 | u32::from(nibble & 15))
        .to_le_bytes()
        .to_vec();
    frame.extend(len.to_le_bytes());
    frame.extend((0..len).map(|it| it as u8));
    frame
}

#[cfg(not(target_family = "wasm"))]
pub mod libzstd {
    use zstd::zstd_safe::{CParameter, ParamSwitch};

    /// How a frame is compressed.
    #[derive(Clone, Copy, Debug)]
    pub struct Settings {
        pub level: i32,
        pub window_log: Option<u32>,
        pub content_size: bool,
        pub checksum: bool,
        /// Literals that are not Huffman-coded.
        pub raw_literals: bool,
        pub max_block: Option<u32>,
        pub long_matches: bool,
    }

    impl Settings {
        pub fn level(level: i32) -> Self {
            Self {
                level,
                window_log: None,
                content_size: true,
                checksum: false,
                raw_literals: false,
                max_block: None,
                long_matches: false,
            }
        }
    }

    pub fn compress(content: &[u8], settings: Settings) -> Vec<u8> {
        let mut compressor = zstd::bulk::Compressor::new(settings.level).unwrap();
        let mut set = |parameter| compressor.set_parameter(parameter).unwrap();
        if let Some(log) = settings.window_log {
            set(CParameter::WindowLog(log));
        }
        set(CParameter::ContentSizeFlag(settings.content_size));
        set(CParameter::ChecksumFlag(settings.checksum));
        if settings.raw_literals {
            set(CParameter::LiteralCompressionMode(ParamSwitch::Disable));
        }
        if let Some(len) = settings.max_block {
            set(CParameter::MaxBlockSize(len));
        }
        set(CParameter::EnableLongDistanceMatching(
            settings.long_matches,
        ));
        compressor.compress(content).unwrap()
    }

    /// libzstd's content of `src`, into a buffer of `room` bytes (`ZSTD_decompressDCtx`).
    pub fn decompress(src: &[u8], room: usize) -> Result<Vec<u8>, usize> {
        let mut decompressor = zstd::bulk::Decompressor::new().unwrap();
        // libzstd's largest window: 2^31, 2^30 on 32-bit targets (ZSTD_WINDOWLOG_MAX_32)
        let most = if cfg!(target_pointer_width = "32") {
            30
        } else {
            31
        };
        decompressor
            .set_parameter(zstd::zstd_safe::DParameter::WindowLogMax(most))
            .unwrap();
        let mut out = vec![0; room];
        match decompressor.decompress_to_buffer(src, &mut out) {
            Ok(len) => {
                out.truncate(len);
                Ok(out)
            }
            Err(_) => Err(0),
        }
    }
}
