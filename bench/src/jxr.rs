//! JPEG XR: the decoders compared, each decoding a file into a caller's buffer in the order
//! jxrlib gives (8-bit colour as B, G, R; 16-bit colour as R, G, B; gray as gray), alpha dropped.

use crate::decoders::Error;

/// The decoders of a run: id, the `LAMELLE_JXR_SIMD` cap of the child.
pub const DECODERS: [(&str, Option<&str>); 5] = [
    ("lamelle-jxr", None),
    ("lamelle-jxr@scalar", Some("scalar")),
    ("jxr", None),
    ("petunia-jpeg-xr", None),
    ("openreadout-jpegxr", None),
];

/// The size of the output of an image: one picture of 1, 1/4 or 1/16 of its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    Full,
    Quarter,
    Sixteenth,
}

impl Scale {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "1" | "full" => Self::Full,
            "4" | "quarter" => Self::Quarter,
            "16" | "sixteenth" => Self::Sixteenth,
            _ => return None,
        })
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Full => "1",
            Self::Quarter => "1/4",
            Self::Sixteenth => "1/16",
        }
    }
}

/// A JPEG XR decoder that keeps its state from one image to the next.
pub trait Unjxr {
    /// Decodes `src` at `scale` into `out` (cleared first) as little-endian sample bytes.
    fn decode(&mut self, src: &[u8], scale: Scale, out: &mut Vec<u8>) -> Result<(), Error>;
}

/// The decoder `id`.
pub fn decoder(id: &str) -> Result<Box<dyn Unjxr>, Error> {
    Ok(match id.split('@').next().unwrap_or(id) {
        "lamelle-jxr" => Box::new(Lamelle::default()),
        "jxr" => Box::new(Jxr),
        "petunia-jpeg-xr" => Box::new(Petunia),
        "openreadout-jpegxr" => Box::new(Openreadout),
        _ => return Err(format!("unknown JPEG XR decoder {id}").into()),
    })
}

/// Whether decoder `id` decodes reduced scales.
pub fn scales(id: &str) -> bool {
    id.starts_with("lamelle-jxr") || id == "jxr" || id == "jxrlib"
}

fn le16(samples: &[u16], out: &mut Vec<u8>) {
    out.clear();
    out.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
}

/// lamelle-jxr, one reused decoder.
#[derive(Default)]
pub struct Lamelle {
    decoder: lamelle_jxr::Decoder,
    wide: Vec<u16>,
}

impl Unjxr for Lamelle {
    fn decode(&mut self, src: &[u8], scale: Scale, out: &mut Vec<u8>) -> Result<(), Error> {
        let options = lamelle_jxr::DecodeOptions {
            scale: match scale {
                Scale::Full => lamelle_jxr::Scale::Full,
                Scale::Quarter => lamelle_jxr::Scale::Quarter,
                Scale::Sixteenth => lamelle_jxr::Scale::Sixteenth,
            },
            ..Default::default()
        };
        let size = self.decoder.output_size(src, &options)?;
        let row = size.width as usize * size.channels;
        let count = row * size.height as usize;
        if lamelle_jxr::read_header(src)?.sample == lamelle_jxr::SampleType::U8 {
            out.resize(count, 0);
            self.decoder.decode_into(src, &options, out, row)?;
        } else {
            self.wide.resize(count, 0);
            self.decoder
                .decode_into_u16(src, &options, &mut self.wide, row)?;
            le16(&self.wide, out);
        }
        Ok(())
    }
}

/// jxr 0.5.3; its rayon pool is held to one thread by `RAYON_NUM_THREADS=1` (the runs set it).
pub struct Jxr;

impl Unjxr for Jxr {
    fn decode(&mut self, src: &[u8], scale: Scale, out: &mut Vec<u8>) -> Result<(), Error> {
        let header = lamelle_jxr::read_header(src)?;
        let wide = header.sample != lamelle_jxr::SampleType::U8;
        let layout = match (header.channels, wide) {
            (1, _) => jxr::ChannelLayout::Luma,
            (_, false) => jxr::ChannelLayout::Bgr,
            (_, true) => jxr::ChannelLayout::Rgb,
        };
        let format = if wide {
            jxr::PixelFormat::U16(layout)
        } else {
            jxr::PixelFormat::U8(layout)
        };
        let request = jxr::DecodeRequest::new(format)
            .with_alpha(jxr::AlphaHandling::Drop)
            .with_scale(match scale {
                Scale::Full => jxr::DecodeScale::Full,
                Scale::Quarter => jxr::DecodeScale::Quarter,
                Scale::Sixteenth => jxr::DecodeScale::Sixteenth,
            });
        let view = jxr::JxrView::parse(src).map_err(|error| error.to_string())?;
        let image = view
            .decoder()
            .decode(&request)
            .map_err(|error| error.to_string())?;
        match image.samples {
            jxr::DecodedSamples::U8(samples) => *out = samples,
            jxr::DecodedSamples::U16(samples) => le16(&samples, out),
            _ => return Err("jxr: unexpected sample type".into()),
        }
        Ok(())
    }
}

/// petunia-jpeg-xr (MPL-2.0), full scale only; it gives R, G, B.
pub struct Petunia;

impl Unjxr for Petunia {
    fn decode(&mut self, src: &[u8], scale: Scale, out: &mut Vec<u8>) -> Result<(), Error> {
        if scale != Scale::Full {
            return Err("petunia-jpeg-xr: no reduced scale".into());
        }
        let header = lamelle_jxr::read_header(src)?;
        if header.sample == lamelle_jxr::SampleType::U8 {
            let tile = petunia_jpeg_xr::decode_tile_u8(src).map_err(|error| error.to_string())?;
            *out = tile.data;
            if tile.components == 3 {
                for pixel in out.as_chunks_mut::<3>().0 {
                    pixel.swap(0, 2);
                }
            }
        } else {
            let tile = petunia_jpeg_xr::decode_tile_u16(src).map_err(|error| error.to_string())?;
            *out = tile.data; // little-endian bytes already
        }
        Ok(())
    }
}

/// openreadout-jpegxr, lamelle's decoder today: `probe` then `decode`, full scale only.
pub struct Openreadout;

impl Unjxr for Openreadout {
    fn decode(&mut self, src: &[u8], scale: Scale, out: &mut Vec<u8>) -> Result<(), Error> {
        if scale != Scale::Full {
            return Err("openreadout-jpegxr: no reduced scale".into());
        }
        let info = openreadout_jpegxr::probe(src).map_err(|error| error.to_string())?;
        let size = (info.width * info.height * info.channels) as usize * info.sample.bytes();
        *out = openreadout_jpegxr::decode(src, size)
            .map_err(|error| error.to_string())?
            .data;
        Ok(())
    }
}
