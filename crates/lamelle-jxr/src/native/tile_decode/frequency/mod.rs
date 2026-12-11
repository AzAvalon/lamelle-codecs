//! Frequency-mode tile packets, read a macroblock row at a time.
//!
//! A frequency-mode tile is a packet for each band it codes: DC, low-pass,
//! high-pass and flexbits. No band's syntax reads another band's adaptive
//! state, so [`FrequencyRows`] advances the packets together, a macroblock
//! row of each in turn, and has every band of a row before it moves to the
//! next. It reads every primary colour format, and the macroblocks of an
//! integrated alpha plane after those of the primary plane at each position
//! of each packet, each plane with its [`PlaneReader`].

mod ranges;

use crate::types::{BandPresence, ColorFormat};

use crate::native::entropy::PacketBitReader;

use super::{
    TileDecodeError,
    high_pass::HighpassPayload,
    output::PlaneWriter,
    packet_slice,
    plane::PlaneReader,
    quantizer::TileQuantizers,
    spatial::{MacroblockPosition, consume_byte_alignment, parse_packet_prefix, read_trim},
    spatial_tile::TilePlanes,
};

use crate::native::tail::PacketBand;

pub(super) use ranges::{FrequencyPacketRanges, packet_ranges};

/// The stages a macroblock row passes through, in the order a reader that
/// took each packet whole would reach them: the four band packets, in the
/// order of a tile's packets, then the storing of the coefficients they add
/// up to.
const DC: usize = PacketBand::Dc.index();
const LOW_PASS: usize = PacketBand::LowPass.index();
const HIGH_PASS: usize = PacketBand::HighPass.index();
const FLEXBITS: usize = PacketBand::Flexbits.index();
const STORE: usize = FLEXBITS + 1;

/// The band packets of one frequency-mode tile and the state of reading
/// them together.
pub(super) struct FrequencyRows<'a> {
    /// The primary plane, then an integrated alpha plane.
    planes: Vec<PlaneReader<'a>>,
    width: usize,
    height: usize,
    dc: PacketBitReader<'a>,
    low_pass: Option<PacketBitReader<'a>>,
    high_pass: Option<PacketBitReader<'a>>,
    /// The flexbits packet, unless the tile codes none or its index marks
    /// the packet as left out.
    flexbits: Option<PacketBitReader<'a>>,
    /// Flexbits trim of the tile.
    trim: u8,
    /// The stage that failed and its error, held while the stages before
    /// it are read to the end of the tile.
    failed: Option<(usize, TileDecodeError)>,
}

impl<'a> FrequencyRows<'a> {
    /// Reads the headers of the band packets of a tile `width` by `height`
    /// macroblocks, which `ranges` locates in `source`.
    ///
    /// A packet after the DC packet that cannot be opened does not fail
    /// here. A reader that took each packet whole would have read every
    /// packet before it first, and reported what it found there; so the
    /// failure is held until [`Self::decode_row`] has done the same.
    pub(super) fn open(
        source: &'a [u8],
        planes: TilePlanes<'a>,
        ranges: FrequencyPacketRanges,
        width: usize,
        height: usize,
    ) -> Result<Self, TileDecodeError> {
        if let Some((_, alpha_bands)) = planes.alpha {
            validate_band_subset(planes.primary_bands, alpha_bands)?;
        }
        let bands = planes.primary_bands;
        let mut dc = PacketBitReader::new(packet_slice(source, ranges.dc)?);
        parse_packet_prefix(&mut dc)?;
        // A row is stored once every band packet has been read for it, so
        // a plane holds the macroblocks of a whole row.
        let mut plane = |header, colour, bands| {
            let quantizers = TileQuantizers::parse_dc_packet(&mut dc, header)?;
            PlaneReader::new(header, colour, bands, quantizers, width, width)
        };
        let mut states = vec![plane(planes.primary, planes.primary_colour, bands)?];
        if let Some((header, bands)) = planes.alpha {
            states.push(plane(header, ColorFormat::Luma, bands)?);
        }
        let mut rows = Self {
            planes: states,
            width,
            height,
            dc,
            low_pass: None,
            high_pass: None,
            flexbits: None,
            trim: 0,
            failed: None,
        };
        for band in [LOW_PASS, HIGH_PASS, FLEXBITS] {
            if let Err(error) = rows.open_band(source, ranges, band, planes.trim_present) {
                rows.failed = Some((band, error));
                break;
            }
        }
        Ok(rows)
    }

    /// The planes the reader reads: the primary, and an integrated alpha.
    pub(super) fn plane_count(&self) -> usize {
        self.planes.len()
    }

    /// [`Self::open`] in the storage of `self`, the reader of a tile read
    /// to its end.
    pub(super) fn reopen(
        &mut self,
        source: &'a [u8],
        planes: TilePlanes<'a>,
        ranges: FrequencyPacketRanges,
        width: usize,
        height: usize,
    ) -> Result<(), TileDecodeError> {
        if let Some((_, alpha_bands)) = planes.alpha {
            validate_band_subset(planes.primary_bands, alpha_bands)?;
        }
        let mut dc = PacketBitReader::new(packet_slice(source, ranges.dc)?);
        parse_packet_prefix(&mut dc)?;
        let count = 1 + usize::from(planes.alpha.is_some());
        if self.planes.len() != count {
            return Err(TileDecodeError::InvalidPlan("reused tile reader planes"));
        }
        for (index, plane) in self.planes.iter_mut().enumerate() {
            let (header, colour, bands) = match (index, planes.alpha) {
                (0, _) => (planes.primary, planes.primary_colour, planes.primary_bands),
                (_, Some((header, bands))) => (header, ColorFormat::Luma, bands),
                (_, None) => return Err(TileDecodeError::InvalidPlan("reused tile reader planes")),
            };
            let quantizers = TileQuantizers::parse_dc_packet(&mut dc, header)?;
            plane.reset(header, colour, bands, quantizers, width, width)?;
        }
        self.width = width;
        self.height = height;
        self.dc = dc;
        self.low_pass = None;
        self.high_pass = None;
        self.flexbits = None;
        self.trim = 0;
        self.failed = None;
        for band in [LOW_PASS, HIGH_PASS, FLEXBITS] {
            if let Err(error) = self.open_band(source, ranges, band, planes.trim_present) {
                self.failed = Some((band, error));
                break;
            }
        }
        Ok(())
    }

    /// Opens the packet of `band`, if the tile codes one, and reads its
    /// header.
    fn open_band(
        &mut self,
        source: &'a [u8],
        ranges: FrequencyPacketRanges,
        band: usize,
        trim_present: bool,
    ) -> Result<(), TileDecodeError> {
        let bands = self.planes[0].bands();
        let (coded, range, missing) = match band {
            LOW_PASS => (
                bands.has_low_pass(),
                ranges.low_pass,
                "missing LP frequency packet",
            ),
            HIGH_PASS => (
                bands.has_high_pass(),
                ranges.high_pass,
                "missing HP frequency packet",
            ),
            // An escaped flexbits packet is not an error: the high-pass
            // coefficients are normalized without it.
            _ => (
                bands.has_flexbits() && ranges.flexbits.is_some(),
                ranges.flexbits,
                "",
            ),
        };
        if !coded {
            return Ok(());
        }
        let range = range.ok_or(TileDecodeError::InvalidPlan(missing))?;
        let mut reader = PacketBitReader::new(packet_slice(source, range)?);
        parse_packet_prefix(&mut reader)?;
        match band {
            LOW_PASS => {
                for plane in &mut self.planes {
                    plane.read_low_pass_header(&mut reader)?;
                }
                self.low_pass = Some(reader);
            }
            HIGH_PASS => {
                for plane in &mut self.planes {
                    plane.read_high_pass_header(&mut reader)?;
                }
                self.high_pass = Some(reader);
            }
            _ => {
                self.trim = read_trim(&mut reader, trim_present)?;
                self.flexbits = Some(reader);
            }
        }
        Ok(())
    }

    /// Reads macroblock row `y` of the tile, which follows the rows already
    /// read, from every band packet and stores it in `output`: the primary
    /// components' writers, then the alpha plane's.
    ///
    /// When a stage fails, the stages before it are read on to the end of
    /// the tile, and the first of them to fail is the error returned: the
    /// error of a reader that took each packet whole, in band order.
    pub(super) fn decode_row(
        &mut self,
        y: usize,
        output: &mut [PlaneWriter<'_>],
    ) -> Result<(), TileDecodeError> {
        if self.failed.is_some() {
            // A packet that could not be opened: nothing of this row is read.
            return Err(self.read_on(y));
        }
        for stage in DC..=STORE {
            let result = if stage == STORE {
                self.store_row(y == 0, output)
            } else {
                self.band_row(stage, y == 0)
            };
            if let Err(error) = result {
                self.failed = Some((stage, error));
                self.end_row();
                return Err(self.read_on(y + 1));
            }
        }
        self.end_row();
        Ok(())
    }

    /// Reads the stages before the one that failed from macroblock row
    /// `row` to the end of the tile, and returns the error to report: the
    /// first of them to fail, or else the failure that was held.
    fn read_on(&mut self, row: usize) -> TileDecodeError {
        for row in row..self.height {
            let limit = self.failed.as_ref().map_or(DC, |(stage, _)| *stage);
            for stage in DC..limit {
                if let Err(error) = self.band_row(stage, row == 0) {
                    self.failed = Some((stage, error));
                    break;
                }
            }
            self.end_row();
        }
        let limit = self.failed.as_ref().map_or(DC, |(stage, _)| *stage);
        match (self.finish_bands(limit), self.failed.take()) {
            (Err(error), _) | (Ok(()), Some((_, error))) => error,
            (Ok(()), None) => TileDecodeError::InvalidPlan("frequency tile state"),
        }
    }

    /// Reads one macroblock row of the packet of `band` for every plane
    /// that has the band, each macroblock in the slot of its column.
    ///
    /// The flexbits stage completes the high-pass blocks of the row whether
    /// or not there is a flexbits packet to read them from.
    fn band_row(&mut self, band: usize, first_row: bool) -> Result<(), TileDecodeError> {
        // Each band's loop is compiled for that band alone.
        match band {
            DC => self.read_row::<DC>(first_row),
            LOW_PASS => self.read_row::<LOW_PASS>(first_row),
            HIGH_PASS => self.read_row::<HIGH_PASS>(first_row),
            _ => self.read_row::<FLEXBITS>(first_row),
        }
    }

    /// [`Self::band_row`] of the band `BAND`.
    fn read_row<const BAND: usize>(&mut self, first_row: bool) -> Result<(), TileDecodeError> {
        let width = self.width;
        let trim = self.trim;
        let mut reader = match BAND {
            DC => Some(&mut self.dc),
            LOW_PASS => self.low_pass.as_mut(),
            HIGH_PASS => self.high_pass.as_mut(),
            _ => self.flexbits.as_mut(),
        };
        if reader.is_none() && BAND != FLEXBITS {
            return Ok(());
        }
        for x in 0..width {
            let position = MacroblockPosition {
                width,
                x,
                y: usize::from(!first_row),
            };
            for plane in &mut self.planes {
                match reader.as_deref_mut() {
                    Some(reader) => read_band::<BAND>(plane, reader, position, trim)?,
                    // Without a flexbits packet, the high-pass blocks are
                    // completed without flexbits.
                    None if BAND == FLEXBITS && plane.bands().has_high_pass() => {
                        plane.scale_high_pass(x)?;
                    }
                    None => {}
                }
            }
        }
        Ok(())
    }

    /// Stores the row every band has been read for.
    fn store_row(
        &mut self,
        first_row: bool,
        output: &mut [PlaneWriter<'_>],
    ) -> Result<(), TileDecodeError> {
        let mut rest = output;
        for plane in &mut self.planes {
            let (writers, after) = rest
                .split_at_mut_checked(plane.components())
                .ok_or(TileDecodeError::InvalidPlan("decoded component count"))?;
            for x in 0..self.width {
                let position = MacroblockPosition {
                    width: self.width,
                    x,
                    y: usize::from(!first_row),
                };
                plane.store(position, x, writers)?;
            }
            rest = after;
        }
        if !rest.is_empty() {
            return Err(TileDecodeError::InvalidPlan("decoded component count"));
        }
        Ok(())
    }

    /// Makes the row just read the row above the next.
    fn end_row(&mut self) {
        for plane in &mut self.planes {
            plane.end_row(self.width);
        }
    }

    /// Reads the padding that ends each packet after its last row.
    pub(super) fn finish(&mut self) -> Result<(), TileDecodeError> {
        if let Some((_, error)) = self.failed.take() {
            // A packet that could not be opened, in a tile without rows.
            return Err(error);
        }
        self.finish_bands(STORE)
    }

    /// Reads the padding that ends the packets of the bands before `limit`.
    fn finish_bands(&mut self, limit: usize) -> Result<(), TileDecodeError> {
        if limit > DC {
            consume_byte_alignment(&mut self.dc)?;
        }
        if limit > LOW_PASS
            && let Some(reader) = &mut self.low_pass
        {
            consume_byte_alignment(reader)?;
        }
        if limit > HIGH_PASS
            && let Some(reader) = &mut self.high_pass
        {
            consume_byte_alignment(reader)?;
        }
        if limit > FLEXBITS
            && let Some(reader) = &mut self.flexbits
        {
            consume_byte_alignment(reader)?;
        }
        Ok(())
    }
}

/// Reads stage `BAND` of the macroblock at `position` of `plane`, which
/// keeps it in the slot of its column, from `reader`, the packet of the
/// band. `trim_flexbits` is the tile's flexbits trim.
fn read_band<const BAND: usize>(
    plane: &mut PlaneReader<'_>,
    reader: &mut PacketBitReader<'_>,
    position: MacroblockPosition,
    trim_flexbits: u8,
) -> Result<(), TileDecodeError> {
    let slot = position.x;
    let bands = plane.bands();
    match BAND {
        DC => plane.read_dc(reader, position, slot),
        LOW_PASS if bands.has_low_pass() => {
            plane.read_low_pass_index(reader, slot)?;
            plane.read_low_pass(reader, position, slot)
        }
        HIGH_PASS if bands.has_high_pass() => {
            plane.read_high_pass_index(reader, slot)?;
            plane.read_high_pass(reader, position, slot, HighpassPayload::VlcOnly)
        }
        // An alpha plane whose band set leaves flexbits out has none in the
        // primary plane's packet.
        FLEXBITS if bands.has_flexbits() => plane.refine_high_pass(slot, reader, trim_flexbits),
        FLEXBITS if bands.has_high_pass() => plane.scale_high_pass(slot),
        _ => Ok(()),
    }
}

fn validate_band_subset(primary: BandPresence, alpha: BandPresence) -> Result<(), TileDecodeError> {
    if (alpha.has_low_pass() && !primary.has_low_pass())
        || (alpha.has_high_pass() && !primary.has_high_pass())
        || (alpha.has_flexbits() && !primary.has_flexbits())
    {
        Err(TileDecodeError::Unsupported(
            "integrated alpha bands exceed primary bands",
        ))
    } else {
        Ok(())
    }
}
