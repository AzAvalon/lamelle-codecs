//! Coded-block-pattern coding and prediction shared by tile decoding and encoding.

use crate::types::ChromaSampling;

use crate::native::entropy::{AdaptiveVlc, PacketBitReader, PrefixTable, decode_prefix};

use super::TileDecodeError;

const NUM_CODE_LISTS: [[(u16, u8, u8); 5]; 2] = [
    [
        (0b1, 1, 0),
        (0b01, 2, 1),
        (0b001, 3, 2),
        (0b0000, 4, 3),
        (0b0001, 4, 4),
    ],
    [
        (0b1, 1, 0),
        (0b000, 3, 1),
        (0b001, 3, 2),
        (0b010, 3, 3),
        (0b011, 3, 4),
    ],
];
const NUM_CODE_LISTS_YUV: [[(u16, u8, u8); 9]; 2] = [
    [
        (0b010, 3, 0),
        (0b00000, 5, 1),
        (0b0010, 4, 2),
        (0b00001, 5, 3),
        (0b00010, 5, 4),
        (0b1, 1, 5),
        (0b011, 3, 6),
        (0b00011, 5, 7),
        (0b0011, 4, 8),
    ],
    [
        (0b1, 1, 0),
        (0b001, 3, 1),
        (0b010, 3, 2),
        (0b0001, 4, 3),
        (0b00_0001, 6, 4),
        (0b011, 3, 5),
        (0b00001, 5, 6),
        (0b000_0000, 7, 7),
        (0b000_0001, 7, 8),
    ],
];
const CHROMA_CODE_LIST: [(u16, u8, u8); 3] = [(0b1, 1, 0), (0b01, 2, 1), (0b00, 2, 2)];
const CHROMA_BLOCK_CODE_LIST: [(u16, u8, u8); 4] =
    [(0b1, 1, 0), (0b01, 2, 1), (0b000, 3, 2), (0b001, 3, 3)];
const REF_TWO_CODE_LIST: [(u16, u8, u8); 6] = [
    (0b00, 2, 3),
    (0b01, 2, 5),
    (0b100, 3, 6),
    (0b101, 3, 9),
    (0b110, 3, 10),
    (0b111, 3, 12),
];
static NUM_CODES: [PrefixTable; 2] = [
    PrefixTable::new(&NUM_CODE_LISTS[0]),
    PrefixTable::new(&NUM_CODE_LISTS[1]),
];
static NUM_CODES_YUV: [PrefixTable; 2] = [
    PrefixTable::new(&NUM_CODE_LISTS_YUV[0]),
    PrefixTable::new(&NUM_CODE_LISTS_YUV[1]),
];
static CHROMA_CODES: PrefixTable = PrefixTable::new(&CHROMA_CODE_LIST);
static CHROMA_BLOCK_CODES: PrefixTable = PrefixTable::new(&CHROMA_BLOCK_CODE_LIST);
static REF_TWO: PrefixTable = PrefixTable::new(&REF_TWO_CODE_LIST);
const DELTA: [i8; 5] = [0, -1, 0, 1, 1];
const DELTA_YUV: [i8; 9] = [2, 2, 1, 1, -1, -2, -2, -2, -3];
const BLOCK_OUTPUT: [u16; 16] = [0, 15, 3, 12, 1, 2, 4, 8, 5, 6, 9, 10, 7, 11, 13, 14];
const BLOCK_OFFSET: [usize; 6] = [0, 4, 2, 8, 12, 1];
const BLOCK_BITS: [u8; 6] = [0, 2, 1, 2, 2, 0];
/// Bit of a 4:2:2 chroma pattern holding the first of the two blocks each
/// group covers. The group's second block, one block row below the first,
/// is two bits above it.
const GROUP_SHIFT_422: [usize; 4] = [0, 1, 4, 5];

/// The pattern bits of one group of a 4:2:2 chroma component, from the two
/// bits saying which of the group's blocks are coded: the first in bit
/// zero, the second in bit one.
const fn spread_422(blocks: u8) -> u16 {
    (blocks & 1) as u16 | ((blocks & 2) as u16) << 1
}

/// Tile-local CBPHP entropy and spatial-prediction state.
///
/// The number of groups and of blocks in a group are each coded with one of
/// two code tables, which adapt as coefficient levels do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CbphpState {
    groups: AdaptiveVlc,
    blocks: AdaptiveVlc,
    prediction: [PredictionState; 2],
    previous_rows: Vec<Vec<u16>>,
}

impl CbphpState {
    /// The state a tile `tile_width` macroblocks wide of a plane of
    /// `components` components starts with.
    /// [`Self::new`] in the storage of `self`.
    pub(crate) fn reset(&mut self, tile_width: usize, components: usize) {
        self.groups = AdaptiveVlc::two_tables();
        self.blocks = AdaptiveVlc::two_tables();
        self.prediction = [PredictionState::new(), PredictionState::new()];
        self.previous_rows.resize_with(components, Vec::new);
        for row in &mut self.previous_rows {
            row.clear();
            row.resize(tile_width, 0);
        }
    }

    pub(crate) fn new(tile_width: usize, components: usize) -> Self {
        Self {
            groups: AdaptiveVlc::two_tables(),
            blocks: AdaptiveVlc::two_tables(),
            prediction: [PredictionState::new(), PredictionState::new()],
            previous_rows: (0..components).map(|_| vec![0; tile_width]).collect(),
        }
    }

    /// Reads one component's coded-block pattern: one bit per 4-by-4 block
    /// in hierarchical block order.
    pub(super) fn decode_component(
        &mut self,
        reader: &mut PacketBitReader<'_>,
        x: usize,
        y: usize,
        component: usize,
    ) -> Result<u16, TileDecodeError> {
        if component >= self.previous_rows.len() {
            return Err(TileDecodeError::InvalidPlan("CBPHP component index"));
        }
        let group_count =
            decode_prefix(reader, "NUM_CBPHP", &NUM_CODES[self.groups.table_index()])?;
        self.groups.observe_one(group_count, &DELTA);
        let groups = refine(reader, group_count)?;
        let mut residual = 0_u16;
        for group in 0..4 {
            if groups & (1 << group) == 0 {
                continue;
            }
            let block_count = decode_prefix(
                reader,
                "NUM_BLKCBPHP",
                &NUM_CODES[self.blocks.table_index()],
            )?;
            self.blocks.observe_one(block_count, &DELTA);
            let value = usize::from(block_count) + 1;
            let increment = if BLOCK_BITS[value] == 0 {
                0
            } else {
                usize::try_from(reader.read_bits(BLOCK_BITS[value])?)
                    .map_err(|_| TileDecodeError::ArithmeticOverflow("CBPHP code increment"))?
            };
            let code = BLOCK_OFFSET[value]
                .checked_add(increment)
                .ok_or(TileDecodeError::ArithmeticOverflow("CBPHP code"))?;
            residual |= BLOCK_OUTPUT[code] << (group * 4);
        }
        let class = usize::from(component != 0);
        let top = (y != 0).then(|| self.previous_rows[component][x]);
        let left = (x != 0).then(|| self.previous_rows[component][x - 1]);
        let actual = self.prediction[class].predict_444(residual, left, top);
        self.previous_rows[component][x] = actual;
        Ok(actual)
    }

    /// Reads the jointly coded patterns of the three components of a YUV
    /// macroblock: see [`Self::encode_yuv`] for their shape.
    pub(super) fn decode_yuv(
        &mut self,
        reader: &mut PacketBitReader<'_>,
        x: usize,
        y: usize,
        sampling: ChromaSampling,
    ) -> Result<[u16; 3], TileDecodeError> {
        let group_count =
            decode_prefix(reader, "NUM_CBPHP", &NUM_CODES[self.groups.table_index()])?;
        self.groups.observe_one(group_count, &DELTA);
        let groups = refine(reader, group_count)?;
        let mut residual = [0_u16; 3];
        for group in 0..4 {
            if groups & (1 << group) == 0 {
                continue;
            }
            let block_count = decode_prefix(
                reader,
                "NUM_BLKCBPHP_YUV",
                &NUM_CODES_YUV[self.blocks.table_index()],
            )?;
            self.blocks.observe_one(block_count, &DELTA_YUV);
            decode_yuv_group(reader, block_count, group, sampling, &mut residual)?;
        }
        for (component, residual_value) in residual.iter_mut().enumerate() {
            let class = usize::from(component != 0);
            let top = (y != 0).then(|| self.previous_rows[component][x]);
            let left = (x != 0).then(|| self.previous_rows[component][x - 1]);
            let actual = match (component, sampling) {
                (0, _) | (_, ChromaSampling::Cs444) => {
                    self.prediction[class].predict_444(*residual_value, left, top)
                }
                (_, ChromaSampling::Cs422) => {
                    self.prediction[class].predict_422(*residual_value, left, top)
                }
                (_, ChromaSampling::Cs420) => {
                    self.prediction[class].predict_420(*residual_value, left, top)
                }
            };
            self.previous_rows[component][x] = actual;
            *residual_value = actual;
        }
        Ok(residual)
    }

    pub(crate) fn adapt(&mut self) {
        self.groups.adapt_one();
        self.blocks.adapt_one();
    }
}

fn decode_yuv_group(
    reader: &mut PacketBitReader<'_>,
    block_count: u8,
    group: usize,
    sampling: ChromaSampling,
    residual: &mut [u16; 3],
) -> Result<(), TileDecodeError> {
    let mut value = usize::from(block_count) + 1;
    let mut chroma_mask = 0_u8;
    if value >= 6 {
        chroma_mask = decode_prefix(reader, "CHR_CBPHP", &CHROMA_CODES)? + 1;
        if value >= 9 {
            value = value
                .checked_add(usize::from(decode_prefix(
                    reader,
                    "VAL_INC",
                    &CHROMA_CODES,
                )?))
                .ok_or(TileDecodeError::ArithmeticOverflow("YUV CBPHP value"))?;
        }
        value -= 6;
    }
    let increment = if BLOCK_BITS[value] == 0 {
        0
    } else {
        usize::try_from(reader.read_bits(BLOCK_BITS[value])?)
            .map_err(|_| TileDecodeError::ArithmeticOverflow("YUV CBPHP increment"))?
    };
    let code = BLOCK_OFFSET[value]
        .checked_add(increment)
        .ok_or(TileDecodeError::ArithmeticOverflow("YUV CBPHP code"))?;
    residual[0] |= (BLOCK_OUTPUT[code] & 0x0f) << (group * 4);
    for component in 0..2 {
        if chroma_mask & (1 << component) != 0 {
            match sampling {
                ChromaSampling::Cs444 => {
                    let count = decode_prefix(reader, "NUM_CH_BLK", &CHROMA_BLOCK_CODES)? + 1;
                    residual[component + 1] |= refine(reader, count)? << (group * 4);
                }
                ChromaSampling::Cs422 => {
                    let blocks = decode_prefix(reader, "CBPHP_CH_BLK", &CHROMA_CODES)? + 1;
                    residual[component + 1] |= spread_422(blocks) << GROUP_SHIFT_422[group];
                }
                ChromaSampling::Cs420 => {
                    residual[component + 1] |= 1 << group;
                }
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PredictionState {
    state: i8,
    ones: i8,
    zeroes: i8,
}

impl PredictionState {
    const fn new() -> Self {
        Self {
            state: 0,
            ones: -4,
            zeroes: 4,
        }
    }

    fn predict_444(&mut self, residual: u16, left: Option<u16>, top: Option<u16>) -> u16 {
        let mut actual = residual;
        if self.state == 0 {
            actual ^= seed(left, top, 5, 10);
            actual ^= 0x0002 & (actual << 1);
            actual ^= 0x0010 & (actual << 3);
            actual ^= 0x0020 & (actual << 1);
            actual ^= (actual & 0x0033) << 2;
            actual ^= (actual & 0x00cc) << 6;
            actual ^= (actual & 0x3300) << 2;
        } else if self.state == 2 {
            actual ^= u16::MAX;
        }
        self.update(i8::try_from(actual.count_ones()).unwrap_or(16));
        actual
    }

    fn predict_422(&mut self, residual: u16, left: Option<u16>, top: Option<u16>) -> u16 {
        let mut actual = residual;
        if self.state == 0 {
            actual ^= seed(left, top, 1, 6);
            actual ^= (actual & 0x01) << 1;
            actual ^= (actual & 0x03) << 2;
            actual ^= (actual & 0x0c) << 2;
            actual ^= (actual & 0x30) << 2;
        } else if self.state == 2 {
            actual ^= 0x00ff;
        }
        self.update(i8::try_from(actual.count_ones() * 2).unwrap_or(16));
        actual
    }

    fn predict_420(&mut self, residual: u16, left: Option<u16>, top: Option<u16>) -> u16 {
        let mut actual = residual;
        if self.state == 0 {
            actual ^= seed(left, top, 1, 2);
            actual ^= 0x02 & (actual << 1);
            actual ^= (actual & 0x03) << 2;
        } else if self.state == 2 {
            actual ^= 0x000f;
        }
        self.update(i8::try_from(actual.count_ones() * 4).unwrap_or(16));
        actual
    }

    fn update(&mut self, count: i8) {
        self.ones = (self.ones + count - 3).clamp(-16, 15);
        self.zeroes = (self.zeroes + 16 - count - 3).clamp(-16, 15);
        self.state = if self.ones < 0 {
            if self.ones < self.zeroes { 1 } else { 2 }
        } else if self.zeroes < 0 {
            2
        } else {
            0
        };
    }
}

/// The bit that predicts the first block of a pattern: the neighbouring
/// pattern's bit for the block beside it, `left_bit` of the pattern to the
/// left or else `top_bit` of the pattern above, and one in a tile's first
/// macroblock.
const fn seed(left: Option<u16>, top: Option<u16>, left_bit: u32, top_bit: u32) -> u16 {
    match (left, top) {
        (None, None) => 1,
        (None, Some(top)) => (top >> top_bit) & 1,
        (Some(left), _) => (left >> left_bit) & 1,
    }
}

fn refine(reader: &mut PacketBitReader<'_>, count: u8) -> Result<u16, TileDecodeError> {
    match count {
        0 => Ok(0),
        1 => Ok(1 << reader.read_bits(2)?),
        2 => Ok(u16::from(decode_prefix(reader, "REF_CBPHP1", &REF_TWO)?)),
        3 => Ok(0x0f ^ (1 << reader.read_bits(2)?)),
        4 => Ok(0x0f),
        _ => Err(TileDecodeError::InvalidPlan("CBPHP group count")),
    }
}
