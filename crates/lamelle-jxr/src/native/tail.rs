//! Tile index and profile-level syntax between image headers and tile packets.

use crate::types::BandPresence;

use crate::native::{NativeError, ParsedHeaders, metadata::band_presence};

/// One declared JPEG XR profile and level pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileLevel {
    /// T.832 profile identifier.
    pub profile_idc: u8,
    /// T.832 level identifier.
    pub level_idc: u8,
}

/// Parsed syntax locating coded tile packets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodestreamDirectory {
    /// Tile packet offsets in normative index order.
    pub tile_offsets: Vec<u64>,
    /// Declared profile-level pairs; empty means Advanced/255 is inferred.
    pub profiles: Vec<ProfileLevel>,
    /// Byte offset of the first coded tile packet.
    pub tile_data_offset: usize,
}

impl CodestreamDirectory {
    /// Parse the tile index, subsequent-data length, and profile-level records.
    pub fn parse(bytes: &[u8], headers: &ParsedHeaders) -> Result<Self, NativeError> {
        let mut cursor = ByteCursor::new(bytes, headers.bytes_consumed)?;
        let tile_count = tile_count(headers)?;
        if headers.image.requires_index() && !headers.image.flags.index_table_present() {
            return Err(NativeError::ReservedValue {
                field: "INDEX_TABLE_PRESENT_FLAG",
                value: 0,
            });
        }
        let tile_offsets = if headers.image.flags.index_table_present() {
            parse_index(&mut cursor, headers, tile_count)?
        } else {
            Vec::new()
        };
        let subsequent_bytes = cursor.read_vlw()?;
        let subsequent_bytes =
            usize::try_from(subsequent_bytes).map_err(|_| NativeError::IntegerOverflow {
                operation: "converting SubsequentBytes",
            })?;
        let profiles = parse_profile_area(&mut cursor, subsequent_bytes)?;
        Ok(Self {
            tile_offsets,
            profiles,
            tile_data_offset: cursor.position(),
        })
    }
}

/// The band a tile packet of a frequency-mode codestream carries.
///
/// A spatial-mode tile is one packet and has one index entry. A
/// frequency-mode tile is one packet per band its image codes, and the tile
/// index lists them tile by tile in the order of the variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PacketBand {
    Dc,
    LowPass,
    HighPass,
    Flexbits,
}

impl PacketBand {
    /// The packets each tile of a frequency-mode image coding `bands` has,
    /// in tile index order.
    pub(crate) const fn coded(bands: BandPresence) -> &'static [Self] {
        const ORDER: [PacketBand; 4] = [
            PacketBand::Dc,
            PacketBand::LowPass,
            PacketBand::HighPass,
            PacketBand::Flexbits,
        ];
        let count = match bands {
            BandPresence::DcOnly => 1,
            BandPresence::NoHighPass => 2,
            BandPresence::NoFlexbits => 3,
            BandPresence::All => 4,
        };
        ORDER.split_at(count).0
    }

    /// Packets, and index entries, of each tile of an image: one in spatial
    /// mode, and one for each band it codes, [`Self::coded`], in frequency
    /// mode.
    pub(crate) const fn per_tile(frequency_mode: bool, bands: BandPresence) -> usize {
        if frequency_mode {
            Self::coded(bands).len()
        } else {
            1
        }
    }

    /// Position of this band's packet among those of its tile, which is
    /// also its position among the tile's index entries.
    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

const INDEX_TABLE_START_CODE: u16 = 1;
/// Length of one `PROFILE_LEVEL_INFO` record.
const PROFILE_LEVEL_BYTES: usize = 4;

fn tile_count(headers: &ParsedHeaders) -> Result<usize, NativeError> {
    headers
        .image
        .tile_widths_mb
        .len()
        .checked_add(1)
        .and_then(|columns| {
            headers
                .image
                .tile_heights_mb
                .len()
                .checked_add(1)
                .and_then(|rows| columns.checked_mul(rows))
        })
        .ok_or(NativeError::IntegerOverflow {
            operation: "computing tile count",
        })
}

fn parse_index(
    cursor: &mut ByteCursor<'_>,
    headers: &ParsedHeaders,
    tile_count: usize,
) -> Result<Vec<u64>, NativeError> {
    let start_code = cursor.read_u16()?;
    if start_code != INDEX_TABLE_START_CODE {
        return Err(NativeError::ReservedValue {
            field: "INDEX_TABLE_STARTCODE",
            value: u64::from(start_code),
        });
    }
    let frequency_mode = headers.image.flags.frequency_mode();
    let bands = if frequency_mode {
        band_presence(headers.primary.bands_present)?
    } else {
        BandPresence::All
    };
    let count = tile_count
        .checked_mul(PacketBand::per_tile(frequency_mode, bands))
        .ok_or(NativeError::IntegerOverflow {
            operation: "computing tile index entry count",
        })?;
    // An entry takes a byte at least: the input bounds the capacity, not the declared tiles.
    let mut offsets = Vec::with_capacity(count.min(cursor.remaining()));
    for _ in 0..count {
        offsets.push(cursor.read_vlw()?);
    }
    Ok(offsets)
}

fn parse_profile_area(
    cursor: &mut ByteCursor<'_>,
    subsequent_bytes: usize,
) -> Result<Vec<ProfileLevel>, NativeError> {
    if subsequent_bytes == 0 {
        return Ok(Vec::new());
    }
    if subsequent_bytes < PROFILE_LEVEL_BYTES {
        return Err(NativeError::ReservedValue {
            field: "SubsequentBytes",
            value: subsequent_bytes as u64,
        });
    }
    let end =
        cursor
            .position()
            .checked_add(subsequent_bytes)
            .ok_or(NativeError::IntegerOverflow {
                operation: "locating profile-level data",
            })?;
    cursor.require_position(end)?;
    let mut profiles = Vec::new();
    loop {
        if cursor.position().saturating_add(PROFILE_LEVEL_BYTES) > end {
            return Err(NativeError::Truncated {
                bit_position: cursor.position().saturating_mul(8),
                requested_bits: 32,
            });
        }
        let profile_idc = cursor.read_u8()?;
        let level_idc = cursor.read_u8()?;
        let reserved_and_last = cursor.read_u16()?;
        if reserved_and_last & !1 != 0 {
            return Err(NativeError::ReservedValue {
                field: "PROFILE_LEVEL_INFO reserved bits",
                value: u64::from(reserved_and_last & !1),
            });
        }
        profiles.push(ProfileLevel {
            profile_idc,
            level_idc,
        });
        if reserved_and_last & 1 != 0 {
            break;
        }
    }
    cursor.set_position(end);
    Ok(profiles)
}

struct ByteCursor<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> ByteCursor<'a> {
    fn new(bytes: &'a [u8], position: usize) -> Result<Self, NativeError> {
        let cursor = Self { bytes, position };
        cursor.require_position(position)?;
        Ok(cursor)
    }

    const fn position(&self) -> usize {
        self.position
    }

    const fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.position)
    }

    fn set_position(&mut self, position: usize) {
        self.position = position;
    }

    fn require_position(&self, position: usize) -> Result<(), NativeError> {
        if position <= self.bytes.len() {
            Ok(())
        } else {
            Err(NativeError::RangeOutsideInput {
                field: "codestream syntax",
                offset: position,
                length: 0,
                input_length: self.bytes.len(),
            })
        }
    }

    fn read_u8(&mut self) -> Result<u8, NativeError> {
        let value = *self
            .bytes
            .get(self.position)
            .ok_or(NativeError::Truncated {
                bit_position: self.position.saturating_mul(8),
                requested_bits: 8,
            })?;
        self.position += 1;
        Ok(value)
    }

    fn read_u16(&mut self) -> Result<u16, NativeError> {
        let high = self.read_u8()?;
        let low = self.read_u8()?;
        Ok(u16::from_be_bytes([high, low]))
    }

    fn read_u32(&mut self) -> Result<u32, NativeError> {
        let mut bytes = [0_u8; 4];
        for byte in &mut bytes {
            *byte = self.read_u8()?;
        }
        Ok(u32::from_be_bytes(bytes))
    }

    fn read_u64(&mut self) -> Result<u64, NativeError> {
        let mut bytes = [0_u8; 8];
        for byte in &mut bytes {
            *byte = self.read_u8()?;
        }
        Ok(u64::from_be_bytes(bytes))
    }

    fn read_vlw(&mut self) -> Result<u64, NativeError> {
        let first = self.read_u8()?;
        match first {
            0x00..=0xFA => Ok(u64::from(first) * 256 + u64::from(self.read_u8()?)),
            0xFB => self.read_u32().map(u64::from),
            0xFC => self.read_u64(),
            0xFD..=0xFF => Ok(0),
        }
    }
}
