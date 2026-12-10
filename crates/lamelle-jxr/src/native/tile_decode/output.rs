//! Plane-major coefficient windows written directly by tile decoders.

use crate::types::{
    BandPresence, CoefficientPlane, MacroblockMetadata, PredictionMode, QuantizerSet, TilePlan,
};

use super::{
    ComponentGeometry, TileDecodeError, coefficients_per_macroblock, dispatch::DecodedRows,
    tile_edges,
};

/// Metadata retained for one decoded macroblock after its coefficients are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::native::tile_decode) struct MacroblockRecord {
    pub(in crate::native::tile_decode) quantizers: QuantizerSet,
    pub(in crate::native::tile_decode) bands: BandPresence,
    pub(in crate::native::tile_decode) prediction: PredictionMode,
    pub(in crate::native::tile_decode) hp_prediction: PredictionMode,
}

/// Coefficient geometry shared by every macroblock of one component plane.
#[derive(Debug, Clone, Copy)]
pub(in crate::native::tile_decode) struct PlaneLayout {
    pub(in crate::native::tile_decode) geometry: ComponentGeometry,
    pub(in crate::native::tile_decode) coefficients_per_macroblock: usize,
}

/// One tile's exact window into one component plane of the coefficient arena.
///
/// Macroblocks are written in raster order, so a window whose cursor reaches
/// its end has had every element overwritten.
pub(in crate::native::tile_decode) struct PlaneWriter<'a> {
    coefficients: &'a mut [i32],
    written: usize,
    block_count: usize,
    macroblocks: usize,
    records: Vec<MacroblockRecord>,
}

impl<'a> PlaneWriter<'a> {
    pub(in crate::native::tile_decode) fn new(
        coefficients: &'a mut [i32],
        block_count: usize,
        macroblocks: usize,
        mut records: Vec<MacroblockRecord>,
    ) -> Self {
        records.clear();
        records.reserve(macroblocks);
        Self {
            coefficients,
            written: 0,
            block_count,
            macroblocks,
            records,
        }
    }

    /// Store one macroblock in arena order: per block, its DC/LP value then
    /// its 15 HP values. `high` uses the 16-entry block stride of the HP
    /// decoders; entry 0 of each block is replaced by the block's DC/LP value.
    pub(in crate::native::tile_decode) fn push(
        &mut self,
        low: &[i32; 16],
        high: &[i32; 256],
        record: MacroblockRecord,
    ) -> Result<(), TileDecodeError> {
        let count = coefficients_per_macroblock(record.bands, self.block_count);
        let end = self
            .written
            .checked_add(count)
            .ok_or(TileDecodeError::ArithmeticOverflow(
                "external coefficient write",
            ))?;
        let target =
            self.coefficients
                .get_mut(self.written..end)
                .ok_or(TileDecodeError::InvalidPlan(
                    "external coefficient storage overflow",
                ))?;
        match record.bands {
            BandPresence::DcOnly => target[0] = low[0],
            BandPresence::NoHighPass => target.copy_from_slice(&low[..count]),
            BandPresence::NoFlexbits | BandPresence::All => {
                // A block at a time: a copy of a fixed size is a few loads
                // and stores, where WebAssembly without bulk memory (the
                // MVP target) calls `memcpy` for one whose size is known
                // only when it runs.
                let blocks = target.as_chunks_mut::<16>().0;
                for ((block, source), &value) in
                    blocks.iter_mut().zip(high.as_chunks::<16>().0).zip(low)
                {
                    *block = *source;
                    block[0] = value;
                }
                // The arena holds the high-pass coefficients with their
                // prediction resolved, which reconstruction reads in place.
                predict_high_pass(blocks, record.hp_prediction)?;
            }
        }
        self.written = end;
        self.records.push(record);
        Ok(())
    }

    /// Require a complete window and return its macroblock records.
    pub(in crate::native::tile_decode) fn finish(
        self,
    ) -> Result<Vec<MacroblockRecord>, TileDecodeError> {
        if self.records.len() != self.macroblocks {
            return Err(TileDecodeError::InvalidPlan(
                "decoded tile macroblock count",
            ));
        }
        if self.written != self.coefficients.len() {
            return Err(TileDecodeError::InvalidPlan(
                "external coefficient storage fill length",
            ));
        }
        Ok(self.records)
    }
}

/// A selected tile's coefficient windows, one for each component plane, in
/// component order.
pub(in crate::native::tile_decode) struct TileWriters<'a, T> {
    /// What names the tile: its index, or the reader that fills it.
    pub(in crate::native::tile_decode) tile: T,
    /// Macroblocks each window stores.
    macroblocks: usize,
    pub(in crate::native::tile_decode) writers: Vec<PlaneWriter<'a>>,
}

/// Adds to each high-pass coefficient its prediction (T.832 9.8.3): the first
/// column of a block from the block to its left, or the first row from the
/// block above, within the macroblock of `blocks` (16, 8 or 4 blocks).
fn predict_high_pass(
    blocks: &mut [[i32; 16]],
    mode: PredictionMode,
) -> Result<(), TileDecodeError> {
    let columns = if blocks.len() == 16 { 4 } else { 2 };
    let (stride, positions) = match mode {
        PredictionMode::FromLeft => (1, [4, 8, 12]),
        PredictionMode::FromTop => (columns, [1, 2, 3]),
        PredictionMode::None => return Ok(()),
        PredictionMode::FromTopLeft => {
            return Err(TileDecodeError::InvalidPlan(
                "high-pass prediction direction",
            ));
        }
    };
    for block in 0..blocks.len() {
        let predicted = match mode {
            PredictionMode::FromLeft => block % columns != 0,
            _ => block >= columns,
        };
        if !predicted {
            continue;
        }
        let source = blocks[block - stride];
        let target = &mut blocks[block];
        for position in positions {
            target[position] = target[position].checked_add(source[position]).ok_or(
                TileDecodeError::ArithmeticOverflow("high-pass coefficient prediction"),
            )?;
        }
    }
    Ok(())
}

/// Storage that the windows of one band leave for the next: the record
/// lists of every tile and component, and the writer lists of every tile.
#[derive(Default)]
pub(in crate::native::tile_decode) struct WriterPool {
    pub(in crate::native::tile_decode) records: Vec<Vec<MacroblockRecord>>,
    pub(in crate::native::tile_decode) lists: Vec<Vec<Vec<MacroblockRecord>>>,
    writers: Vec<Vec<PlaneWriter<'static>>>,
}

impl WriterPool {
    /// An empty writer list with the storage of one kept from an earlier band.
    fn writers<'a>(&mut self, capacity: usize) -> Vec<PlaneWriter<'a>> {
        let mut writers = recycle(self.writers.pop().unwrap_or_default());
        writers.reserve(capacity);
        writers
    }

    /// Keeps the storage of `writers`, which it empties.
    pub(in crate::native::tile_decode) fn keep_writers(&mut self, writers: Vec<PlaneWriter<'_>>) {
        self.writers.push(recycle(writers));
    }
}

/// `vector` emptied, as a vector of another lifetime with the same storage
/// (an in-place collect of a type of the same layout keeps its allocation).
#[expect(
    clippy::unnecessary_filter_map,
    reason = "`filter` would keep the source lifetime; `filter_map` changes the item type"
)]
fn recycle<'b>(vector: Vec<PlaneWriter<'_>>) -> Vec<PlaneWriter<'b>> {
    vector.into_iter().filter_map(|_| None).collect()
}

/// Split exact-size storage into plane-major windows for each selected tile.
///
/// Planes are stored in component order; within a plane, tiles follow plan
/// order and macroblocks follow tile raster order.
pub(in crate::native::tile_decode) fn split_planes<'a>(
    destination: &'a mut [i32],
    layouts: &[PlaneLayout],
    tiles: &[TilePlan],
) -> Result<Vec<TileWriters<'a, usize>>, TileDecodeError> {
    let mut selected = Vec::with_capacity(tiles.len());
    for (index, tile) in tiles.iter().enumerate() {
        if tile.required_for_reconstruction {
            let macroblocks = usize::try_from(tile.macroblock_count)
                .map_err(|_| TileDecodeError::ArithmeticOverflow("plane macroblock count"))?;
            selected.push((index, macroblocks));
        }
    }
    split_windows(destination, layouts, selected, &mut WriterPool::default())
}

/// Split exact-size storage into plane-major windows for the tiles of
/// `tiles`, each given with the macroblocks it stores: all of a tile's, or
/// those of some of its macroblock rows.
pub(in crate::native::tile_decode) fn split_windows<'a, T>(
    destination: &'a mut [i32],
    layouts: &[PlaneLayout],
    tiles: impl IntoIterator<Item = (T, usize)>,
    pool: &mut WriterPool,
) -> Result<Vec<TileWriters<'a, T>>, TileDecodeError> {
    let mut selected: Vec<TileWriters<'a, T>> = tiles
        .into_iter()
        .map(|(tile, macroblocks)| TileWriters {
            tile,
            macroblocks,
            writers: pool.writers(layouts.len()),
        })
        .collect();
    let mut rest = destination;
    for layout in layouts {
        for selected in &mut selected {
            let macroblocks = selected.macroblocks;
            let length = macroblocks
                .checked_mul(layout.coefficients_per_macroblock)
                .ok_or(TileDecodeError::ArithmeticOverflow(
                    "coefficient arena size",
                ))?;
            let (window, tail) = core::mem::take(&mut rest)
                .split_at_mut_checked(length)
                .ok_or(TileDecodeError::InvalidPlan(
                    "external coefficient storage length",
                ))?;
            selected.writers.push(PlaneWriter::new(
                window,
                layout.geometry.block_count(),
                macroblocks,
                pool.records.pop().unwrap_or_default(),
            ));
            rest = tail;
        }
    }
    if !rest.is_empty() {
        return Err(TileDecodeError::InvalidPlan(
            "external coefficient storage length",
        ));
    }
    Ok(selected)
}

/// Most planes a tile codes: YUV with an integrated alpha plane, or four
/// components; an image of more is refused.
pub(in crate::native::tile_decode) const MAX_PLANES: usize = 5;

/// Exact-size storage of a band, plane-major, cut into the windows of its
/// tiles one tile after the other, in plan order.
pub(in crate::native::tile_decode) struct BandWindows<'a> {
    planes: [&'a mut [i32]; MAX_PLANES],
    count: usize,
}

impl<'a> BandWindows<'a> {
    /// The planes of `destination`, each holding `macroblocks` macroblocks.
    pub(in crate::native::tile_decode) fn new(
        destination: &'a mut [i32],
        layouts: &[PlaneLayout],
        macroblocks: usize,
    ) -> Result<Self, TileDecodeError> {
        if layouts.len() > MAX_PLANES {
            return Err(TileDecodeError::Unsupported(
                "more planes than a tile holds",
            ));
        }
        let mut planes: [&'a mut [i32]; MAX_PLANES] = Default::default();
        let mut rest = destination;
        for (plane, layout) in planes.iter_mut().zip(layouts) {
            let length = macroblocks
                .checked_mul(layout.coefficients_per_macroblock)
                .ok_or(TileDecodeError::ArithmeticOverflow(
                    "coefficient arena size",
                ))?;
            let (window, tail) = core::mem::take(&mut rest)
                .split_at_mut_checked(length)
                .ok_or(TileDecodeError::InvalidPlan(
                    "external coefficient storage length",
                ))?;
            *plane = window;
            rest = tail;
        }
        if !rest.is_empty() {
            return Err(TileDecodeError::InvalidPlan(
                "external coefficient storage length",
            ));
        }
        Ok(Self {
            planes,
            count: layouts.len(),
        })
    }

    /// The windows of the next tile, which stores `macroblocks` macroblocks,
    /// one writer for each plane, in `writers`, whose storage it reuses.
    pub(in crate::native::tile_decode) fn next(
        &mut self,
        layouts: &[PlaneLayout],
        macroblocks: usize,
        pool: &mut WriterPool,
    ) -> Result<Vec<PlaneWriter<'a>>, TileDecodeError> {
        let mut writers = pool.writers(self.count);
        for (plane, layout) in self.planes.iter_mut().zip(layouts).take(self.count) {
            let length = macroblocks
                .checked_mul(layout.coefficients_per_macroblock)
                .ok_or(TileDecodeError::ArithmeticOverflow(
                    "coefficient arena size",
                ))?;
            let (window, tail) = core::mem::take(plane).split_at_mut_checked(length).ok_or(
                TileDecodeError::InvalidPlan("external coefficient storage length"),
            )?;
            *plane = tail;
            writers.push(PlaneWriter::new(
                window,
                layout.geometry.block_count(),
                macroblocks,
                pool.records.pop().unwrap_or_default(),
            ));
        }
        Ok(writers)
    }
}

/// Append plane descriptors and macroblock metadata for decoded tile records.
///
/// Returns the number of coefficients the records describe.
pub(in crate::native::tile_decode) fn append_metadata(
    metadata: &mut MacroblockMetadata,
    planes: &mut Vec<CoefficientPlane>,
    decoded: &[DecodedRows],
    layouts: &[PlaneLayout],
) -> Result<usize, TileDecodeError> {
    if decoded
        .iter()
        .any(|tile| tile.records.len() != layouts.len())
    {
        return Err(TileDecodeError::InvalidPlan("decoded component count"));
    }
    let mut coefficients = 0_usize;
    for (component, layout) in layouts.iter().enumerate() {
        let coefficient_offset = coefficients;
        let macroblock_offset = metadata.len();
        for tile in decoded {
            coefficients = append_tile(
                metadata,
                &tile.records[component],
                tile,
                layout.geometry.block_count(),
                coefficients,
            )?;
        }
        planes.push(CoefficientPlane {
            coefficient_offset,
            coefficient_count: coefficients - coefficient_offset,
            macroblock_offset,
            macroblock_count: metadata.len() - macroblock_offset,
            block_columns: layout.geometry.columns,
            block_rows: layout.geometry.rows,
        });
    }
    Ok(coefficients)
}

/// Appends the metadata of one component's records of the rows `tile`
/// holds of its tile.
fn append_tile(
    metadata: &mut MacroblockMetadata,
    records: &[MacroblockRecord],
    tile: &DecodedRows,
    block_count: usize,
    mut coefficients: usize,
) -> Result<usize, TileDecodeError> {
    let location = tile.location;
    let width = usize::try_from(location.width)
        .map_err(|_| TileDecodeError::ArithmeticOverflow("tile width"))?;
    let height = usize::try_from(location.height)
        .map_err(|_| TileDecodeError::ArithmeticOverflow("tile height"))?;
    let first_row = usize::try_from(tile.rows.start)
        .map_err(|_| TileDecodeError::ArithmeticOverflow("tile row"))?;
    let rows = usize::try_from(tile.rows.end - tile.rows.start)
        .map_err(|_| TileDecodeError::ArithmeticOverflow("tile rows"))?;
    let expected = width
        .checked_mul(rows)
        .ok_or(TileDecodeError::ArithmeticOverflow("tile traversal"))?;
    if records.len() != expected {
        return Err(TileDecodeError::InvalidPlan(
            "decoded tile macroblock count",
        ));
    }
    for (index, record) in records.iter().enumerate() {
        let x = index % width;
        let y = first_row + index / width;
        let coefficient_offset = u32::try_from(coefficients)
            .map_err(|_| TileDecodeError::ArithmeticOverflow("coefficient offset"))?;
        metadata.coefficient_offsets.push(coefficient_offset);
        metadata.quantizers.push(record.quantizers);
        metadata.bands.push(record.bands);
        metadata.predictions.push(record.prediction);
        metadata.hp_predictions.push(record.hp_prediction);
        metadata
            .tile_edges
            .push(tile_edges(x, y, width, height, location.hard));
        let x_mb = location
            .global_x
            .checked_add(
                u32::try_from(x)
                    .map_err(|_| TileDecodeError::ArithmeticOverflow("macroblock x conversion"))?,
            )
            .ok_or(TileDecodeError::ArithmeticOverflow("macroblock x"))?;
        let y_mb = location
            .global_y
            .checked_add(
                u32::try_from(y)
                    .map_err(|_| TileDecodeError::ArithmeticOverflow("macroblock y conversion"))?,
            )
            .ok_or(TileDecodeError::ArithmeticOverflow("macroblock y"))?;
        metadata.coded_x.push(x_mb);
        metadata.coded_y.push(y_mb);
        metadata
            .output_x
            .push(x_mb.saturating_mul(16).saturating_sub(location.margin_left));
        metadata
            .output_y
            .push(y_mb.saturating_mul(16).saturating_sub(location.margin_top));
        coefficients = coefficients
            .checked_add(coefficients_per_macroblock(record.bands, block_count))
            .ok_or(TileDecodeError::ArithmeticOverflow(
                "coefficient arena size",
            ))?;
    }
    Ok(coefficients)
}
