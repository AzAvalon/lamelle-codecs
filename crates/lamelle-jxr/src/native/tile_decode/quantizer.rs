//! Tile quantizer headers, inheritance, and macroblock indices.

use crate::types::{BandPresence, QuantizerSet as ReconstructionQuantizers};

use crate::native::{
    ImagePlaneHeader,
    entropy::{EntropyError, PacketBitReader},
    metadata::band_presence,
};

use super::TileDecodeError;

/// Most quantization parameters a tile header holds inline: 16 sets of 4
/// components. A tile of more is refused (`Unsupported`), which only
/// n-component images could reach.
const QP_CAPACITY: usize = 64;

/// The quantization parameters of a tile band, set after set, without an
/// allocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct QpTable {
    len: usize,
    values: [u8; QP_CAPACITY],
}

impl QpTable {
    const EMPTY: Self = Self {
        len: 0,
        values: [0; QP_CAPACITY],
    };

    fn from_slice(values: &[u8]) -> Result<Self, TileDecodeError> {
        let mut table = Self::EMPTY;
        table.extend(values)?;
        Ok(table)
    }

    fn extend(&mut self, values: &[u8]) -> Result<(), TileDecodeError> {
        let end = self.len + values.len();
        self.values
            .get_mut(self.len..end)
            .ok_or(TileDecodeError::Unsupported(
                "more quantizers than a tile holds",
            ))?
            .copy_from_slice(values);
        self.len = end;
        Ok(())
    }

    fn len(&self) -> usize {
        self.len
    }
}

impl core::ops::Deref for QpTable {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.values.get(..self.len).unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TileQuantizers {
    components: usize,
    dc: QpTable,
    low_pass: QpTable,
    high_pass: QpTable,
    lp_inherits_dc: bool,
    hp_inherits_lp: bool,
}

impl TileQuantizers {
    pub(super) fn parse(
        reader: &mut PacketBitReader<'_>,
        plane: &ImagePlaneHeader,
    ) -> Result<Self, TileDecodeError> {
        let dc = match &plane.dc_quantizers {
            Some(values) => QpTable::from_slice(&values.components)?,
            None => parse_set(reader, plane.components)?,
        };
        let (low_pass, lp_inherits_dc) = parse_low_pass(reader, plane, &dc)?;
        let (high_pass, hp_inherits_lp) = parse_high_pass(reader, plane, &low_pass)?;
        Ok(Self {
            components: usize::from(plane.components),
            dc,
            low_pass,
            high_pass,
            lp_inherits_dc,
            hp_inherits_lp,
        })
    }

    /// Parse only the DC tile header used by frequency-mode codestreams.
    pub(super) fn parse_dc_packet(
        reader: &mut PacketBitReader<'_>,
        plane: &ImagePlaneHeader,
    ) -> Result<Self, TileDecodeError> {
        let dc = match &plane.dc_quantizers {
            Some(values) => QpTable::from_slice(&values.components)?,
            None => parse_set(reader, plane.components)?,
        };
        Ok(Self {
            components: usize::from(plane.components),
            low_pass: dc,
            high_pass: dc,
            dc,
            lp_inherits_dc: true,
            hp_inherits_lp: true,
        })
    }

    /// Parse the LP tile header and retain its inheritance/index policy.
    pub(super) fn parse_low_pass_packet(
        &mut self,
        reader: &mut PacketBitReader<'_>,
        plane: &ImagePlaneHeader,
    ) -> Result<(), TileDecodeError> {
        let (low_pass, inherits) = parse_low_pass(reader, plane, &self.dc)?;
        self.low_pass = low_pass;
        self.lp_inherits_dc = inherits;
        Ok(())
    }

    /// Parse the HP tile header after the LP header has established its QP set.
    pub(super) fn parse_high_pass_packet(
        &mut self,
        reader: &mut PacketBitReader<'_>,
        plane: &ImagePlaneHeader,
    ) -> Result<(), TileDecodeError> {
        let (high_pass, inherits) = parse_high_pass(reader, plane, &self.low_pass)?;
        self.high_pass = high_pass;
        self.hp_inherits_lp = inherits;
        Ok(())
    }

    pub(super) fn low_pass_index(
        &self,
        reader: &mut PacketBitReader<'_>,
    ) -> Result<u8, TileDecodeError> {
        let sets = self.low_pass.len() / self.components;
        if self.lp_inherits_dc || sets == 1 {
            Ok(0)
        } else {
            decode_index(reader, sets)
        }
    }

    pub(super) fn high_pass_index(
        &self,
        reader: &mut PacketBitReader<'_>,
        low_pass_index: u8,
    ) -> Result<u8, TileDecodeError> {
        let sets = self.high_pass.len() / self.components;
        if self.hp_inherits_lp {
            Ok(low_pass_index)
        } else if sets == 1 {
            Ok(0)
        } else {
            decode_index(reader, sets)
        }
    }

    pub(super) fn reconstruction_steps_for(
        &self,
        component: usize,
        indices: QuantizerIndices,
        scaled: bool,
    ) -> Result<ReconstructionQuantizers, TileDecodeError> {
        if component >= self.components {
            return Err(TileDecodeError::InvalidPlan("quantizer component index"));
        }
        let dc = table_component(&self.dc, 0, self.components, component)?;
        let lp = table_component(
            &self.low_pass,
            usize::from(indices.lp),
            self.components,
            component,
        )?;
        let hp = table_component(
            &self.high_pass,
            usize::from(indices.hp),
            self.components,
            component,
        )?;
        component_steps(component, [dc, lp, hp], scaled)
    }
}

/// Quantization steps of one component from its coded DC, low-pass, and
/// high-pass parameters.
///
/// In scaled streams every high-pass step and the first component's DC and
/// low-pass steps carry one more factor of two than the other components' DC
/// and low-pass steps. An encoder divides by the steps this returns so that
/// it quantizes with exactly the steps reconstruction multiplies by.
pub(crate) fn component_steps(
    component: usize,
    [dc, low_pass, high_pass]: [u8; 3],
    scaled: bool,
) -> Result<ReconstructionQuantizers, TileDecodeError> {
    let low_band_shift = u32::from(component == 0);
    Ok(ReconstructionQuantizers {
        dc: quant_map(dc, scaled, low_band_shift)?,
        low_pass: quant_map(low_pass, scaled, low_band_shift)?,
        high_pass: quant_map(high_pass, scaled, 1)?,
    })
}

fn table_component(
    table: &[u8],
    set_index: usize,
    components: usize,
    component: usize,
) -> Result<u8, TileDecodeError> {
    set_index
        .checked_mul(components)
        .and_then(|offset| offset.checked_add(component))
        .and_then(|index| table.get(index).copied())
        .ok_or(TileDecodeError::InvalidPlan(
            "component quantizer table index",
        ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct QuantizerIndices {
    pub(super) lp: u8,
    pub(super) hp: u8,
}

fn parse_low_pass(
    reader: &mut PacketBitReader<'_>,
    plane: &ImagePlaneHeader,
    dc: &[u8],
) -> Result<(QpTable, bool), TileDecodeError> {
    if band_presence(plane.bands_present).is_ok_and(|bands| !bands.has_low_pass()) {
        return Ok((QpTable::from_slice(dc)?, true));
    }
    if let Some(values) = &plane.lp_quantizers {
        return Ok((QpTable::from_slice(&values.components)?, false));
    }
    let inherits = reader.read_bit()?;
    if inherits {
        Ok((QpTable::from_slice(dc)?, true))
    } else {
        let count = usize::try_from(reader.read_bits(4)? + 1)
            .map_err(|_| TileDecodeError::ArithmeticOverflow("LP QP count"))?;
        Ok((parse_sets(reader, plane.components, count)?, false))
    }
}

fn parse_high_pass(
    reader: &mut PacketBitReader<'_>,
    plane: &ImagePlaneHeader,
    low_pass: &[u8],
) -> Result<(QpTable, bool), TileDecodeError> {
    if !band_presence(plane.bands_present).is_ok_and(BandPresence::has_high_pass) {
        return Ok((QpTable::from_slice(low_pass)?, true));
    }
    if let Some(values) = &plane.hp_quantizers {
        return Ok((QpTable::from_slice(&values.components)?, false));
    }
    let inherits = reader.read_bit()?;
    if inherits {
        Ok((QpTable::from_slice(low_pass)?, true))
    } else {
        let count = usize::try_from(reader.read_bits(4)? + 1)
            .map_err(|_| TileDecodeError::ArithmeticOverflow("HP QP count"))?;
        Ok((parse_sets(reader, plane.components, count)?, false))
    }
}

fn parse_sets(
    reader: &mut PacketBitReader<'_>,
    components: u16,
    count: usize,
) -> Result<QpTable, TileDecodeError> {
    let mut values = QpTable::EMPTY;
    for _ in 0..count {
        values.extend(&parse_set(reader, components)?)?;
    }
    Ok(values)
}

fn parse_set(
    reader: &mut PacketBitReader<'_>,
    components: u16,
) -> Result<QpTable, TileDecodeError> {
    let mode = if components == 1 {
        0
    } else {
        reader.read_bits(2)?
    };
    let mut parameter = || {
        reader
            .read_bits(8)
            .map(|value| u8::try_from(value).unwrap_or(u8::MAX))
    };
    let count = usize::from(components);
    if count > QP_CAPACITY {
        return Err(TileDecodeError::Unsupported(
            "more quantizers than a tile holds",
        ));
    }
    let mut table = QpTable::EMPTY;
    table.len = count;
    match mode {
        0 => table.values[..count].fill(parameter()?),
        1 => {
            let luma = parameter()?;
            table.values[..count].fill(parameter()?);
            table.values[0] = luma;
        }
        2 => {
            for value in &mut table.values[..count] {
                *value = parameter()?;
            }
        }
        _ => return Err(TileDecodeError::Unsupported("reserved QP component mode")),
    }
    Ok(table)
}

/// The quantization parameter of each of `components` components that a
/// `QUANTIZER` syntax structure codes, in a plane header or a tile header:
/// one for all, one for the first and one for the rest, or one each. `None`
/// for the reserved `COMPONENT_MODE`.
pub(crate) fn read_quantizer_set(
    reader: &mut PacketBitReader<'_>,
    components: u16,
) -> Result<Option<Vec<u8>>, EntropyError> {
    let mode = if components == 1 {
        0
    } else {
        reader.read_bits(2)?
    };
    let mut parameter = || {
        reader
            .read_bits(8)
            .map(|value| u8::try_from(value).expect("an eight-bit read fits a byte"))
    };
    let count = usize::from(components);
    Ok(Some(match mode {
        0 => vec![parameter()?; count],
        1 => {
            let luma = parameter()?;
            let mut values = vec![parameter()?; count];
            values[0] = luma;
            values
        }
        2 => (0..count).map(|_| parameter()).collect::<Result<_, _>>()?,
        _ => return Ok(None),
    }))
}

fn decode_index(
    reader: &mut PacketBitReader<'_>,
    table_length: usize,
) -> Result<u8, TileDecodeError> {
    let table_length_u8 = u8::try_from(table_length)
        .map_err(|_| TileDecodeError::ArithmeticOverflow("QP table length"))?;
    if table_length == 0 || table_length > 16 {
        return Err(TileDecodeError::InvalidPlan("QP table length"));
    }
    if !reader.read_bit()? {
        return Ok(0);
    }
    let bits = match table_length {
        2..=3 => 1,
        4..=5 => 2,
        6..=9 => 3,
        10..=16 => 4,
        _ => 0,
    };
    let index = u8::try_from(reader.read_bits(bits)? + 1)
        .map_err(|_| TileDecodeError::ArithmeticOverflow("QP index"))?;
    if usize::from(index) >= table_length {
        return Err(TileDecodeError::InvalidQuantizerIndex {
            table_length: table_length_u8,
            index,
        });
    }
    Ok(index)
}

/// Quantization step selected by a coded QP for a band of a component.
fn quant_map(qp: u8, scaled: bool, scaled_shift: u32) -> Result<u32, TileDecodeError> {
    if qp == 0 {
        return Ok(1);
    }
    let qp = u32::from(qp);
    let (mantissa, exponent) = if scaled {
        if qp < 16 {
            (qp, scaled_shift)
        } else {
            (16 + qp % 16, (qp >> 4) - 1 + scaled_shift)
        }
    } else if qp < 32 {
        ((qp + 3) >> 2, 0)
    } else if qp < 48 {
        (u32::midpoint(17, qp % 16), (qp >> 4) - 2)
    } else {
        (16 + qp % 16, (qp >> 4) - 3)
    };
    mantissa
        .checked_shl(exponent)
        .ok_or(TileDecodeError::ArithmeticOverflow("quantizer scaling"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qp_index_rejects_reserved_tail_values() {
        let mut reader = PacketBitReader::with_bit_length(&[0b1100_0000], 2).unwrap();
        assert_eq!(
            decode_index(&mut reader, 2).unwrap_err(),
            TileDecodeError::InvalidQuantizerIndex {
                table_length: 2,
                index: 2,
            }
        );
    }

    #[test]
    fn ten_entry_qp_index_consumes_four_payload_bits() {
        let mut reader = PacketBitReader::with_bit_length(&[0b1100_0000], 5).unwrap();
        assert_eq!(decode_index(&mut reader, 10).unwrap(), 9);
        assert_eq!(reader.bits_remaining(), 0);
    }

    #[test]
    fn quant_map_covers_scaled_and_unscaled_boundaries() {
        assert_eq!(quant_map(0, false, 0).unwrap(), 1);
        assert_eq!(quant_map(31, false, 1).unwrap(), 8);
        assert_eq!(quant_map(32, false, 1).unwrap(), 8);
        assert_eq!(quant_map(48, false, 1).unwrap(), 16);
        assert_eq!(quant_map(15, true, 1).unwrap(), 30);
        assert_eq!(quant_map(16, true, 1).unwrap(), 32);
    }

    #[test]
    fn single_component_set_is_exactly_one_byte() {
        let mut reader = PacketBitReader::new(&[37]);
        assert_eq!(&*parse_set(&mut reader, 1).unwrap(), &[37][..]);
        assert_eq!(reader.bits_remaining(), 0);
    }

    #[test]
    fn scaled_quantizer_shifts_follow_component_and_band_semantics() {
        let quantizers = TileQuantizers {
            components: 2,
            dc: QpTable::from_slice(&[5, 5]).unwrap(),
            low_pass: QpTable::from_slice(&[5, 5]).unwrap(),
            high_pass: QpTable::from_slice(&[5, 5]).unwrap(),
            lp_inherits_dc: false,
            hp_inherits_lp: false,
        };
        let indices = QuantizerIndices { lp: 0, hp: 0 };
        assert_eq!(
            quantizers
                .reconstruction_steps_for(0, indices, true)
                .unwrap(),
            ReconstructionQuantizers {
                dc: 10,
                low_pass: 10,
                high_pass: 10,
            }
        );
        assert_eq!(
            quantizers
                .reconstruction_steps_for(1, indices, true)
                .unwrap(),
            ReconstructionQuantizers {
                dc: 5,
                low_pass: 5,
                high_pass: 10,
            }
        );
    }
}
