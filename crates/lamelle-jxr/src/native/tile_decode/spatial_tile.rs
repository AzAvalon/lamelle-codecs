//! Spatial-mode tile packets, read a macroblock row at a time.
//!
//! A spatial-mode tile is one packet with every band of each macroblock
//! interleaved. [`SpatialRows`] reads it for every primary colour format,
//! and reads the macroblocks of an integrated alpha plane after those of
//! the primary plane at each position, each plane with its
//! [`PlaneReader`].

use crate::types::{BandPresence, ColorFormat};

use crate::native::{ImagePlaneHeader, entropy::PacketBitReader};

use super::{
    TileDecodeError,
    output::PlaneWriter,
    plane::{PlaneReader, ReaderPool},
    quantizer::TileQuantizers,
    spatial::{MacroblockPosition, consume_byte_alignment, parse_packet_prefix, read_trim},
};

/// The planes a tile's packets code, and the bands of each that are read.
#[derive(Clone, Copy)]
pub(super) struct TilePlanes<'a> {
    pub(super) primary: &'a ImagePlaneHeader,
    /// The internal colour format the primary plane is coded in.
    pub(super) primary_colour: ColorFormat,
    pub(super) primary_bands: BandPresence,
    /// An integrated alpha plane, which is Y-only, and its bands.
    pub(super) alpha: Option<(&'a ImagePlaneHeader, BandPresence)>,
    /// Whether packets carry a flexbits trim.
    pub(super) trim_present: bool,
}

/// One spatial-mode tile packet and the state of reading it.
pub(super) struct SpatialRows<'a> {
    reader: PacketBitReader<'a>,
    primary: PlaneReader<'a>,
    alpha: Option<PlaneReader<'a>>,
    /// The flexbits trim the planes share.
    trim: u8,
    width: usize,
}

impl<'a> SpatialRows<'a> {
    /// Reads the headers of `packet`, a tile `width` macroblocks wide: the
    /// packet prefix, the flexbits trim the planes share, and the tile
    /// quantizers of the primary plane and then of the alpha plane. The plane
    /// readers take their storage from `readers`.
    pub(super) fn open(
        packet: &'a [u8],
        planes: TilePlanes<'a>,
        width: usize,
        readers: &mut ReaderPool,
    ) -> Result<Self, TileDecodeError> {
        let mut reader = PacketBitReader::new(packet);
        parse_packet_prefix(&mut reader)?;
        let trim = read_trim(&mut reader, planes.trim_present)?;
        // A spatial packet stores each macroblock as soon as it is read, so
        // a plane holds one macroblock at a time.
        let mut plane = |header, colour, bands| {
            let quantizers = TileQuantizers::parse(&mut reader, header)?;
            PlaneReader::new(readers.take(), header, colour, bands, quantizers, width, 1)
        };
        let primary = plane(planes.primary, planes.primary_colour, planes.primary_bands)?;
        let alpha = planes
            .alpha
            .map(|(header, bands)| plane(header, ColorFormat::Luma, bands))
            .transpose()?;
        Ok(Self {
            reader,
            primary,
            alpha,
            trim,
            width,
        })
    }

    /// Keeps the storage of the plane readers in `readers`.
    pub(super) fn release(self, readers: &mut ReaderPool) {
        readers.keep(self.primary);
        if let Some(alpha) = self.alpha {
            readers.keep(alpha);
        }
    }

    /// Reads macroblock row `y` of the tile, which follows the rows already
    /// read, into `output`: the primary components' writers, then the alpha
    /// plane's.
    pub(super) fn decode_row(
        &mut self,
        y: usize,
        output: &mut [PlaneWriter<'_>],
    ) -> Result<(), TileDecodeError> {
        let alpha_writers = usize::from(self.alpha.is_some());
        if output.len() != self.primary.components() + alpha_writers {
            return Err(TileDecodeError::InvalidPlan("decoded component count"));
        }
        let (primary_output, alpha_output) = output.split_at_mut(self.primary.components());
        let width = self.width;
        for x in 0..width {
            let position = MacroblockPosition { width, x, y }.in_two_rows();
            self.primary
                .read_macroblock(&mut self.reader, position, self.trim, primary_output)?;
            if let Some(alpha) = &mut self.alpha {
                alpha.read_macroblock(&mut self.reader, position, self.trim, alpha_output)?;
            }
        }
        self.primary.end_row(width);
        if let Some(alpha) = &mut self.alpha {
            alpha.end_row(width);
        }
        Ok(())
    }

    /// Reads the padding that ends the packet after its last row.
    pub(super) fn finish(&mut self) -> Result<(), TileDecodeError> {
        consume_byte_alignment(&mut self.reader)
    }
}
