/// The operations of the kernels. `L` is the number of 128-bit parts of a vector; each part
/// holds one block row, or one group of 8 pixels, of its own. Lane numbers below are within a part.
pub(crate) trait Simd<const L: usize>: Copy {
    type V: Copy;

    fn zero(self) -> Self::V;
    fn splat_i16(self, value: i16) -> Self::V;
    fn splat_i32(self, value: i32) -> Self::V;
    /// `first` in the even 16-bit lanes, `second` in the odd ones: the weights of [`Self::madd`].
    fn pair(self, first: i16, second: i16) -> Self::V {
        let low = i32::from(first.cast_unsigned());
        self.splat_i32(low | i32::from(second) << 16)
    }

    fn add16(self, a: Self::V, b: Self::V) -> Self::V;
    fn sub16(self, a: Self::V, b: Self::V) -> Self::V;
    /// The low 16 bits of each product.
    fn mul16(self, a: Self::V, b: Self::V) -> Self::V;
    fn add32(self, a: Self::V, b: Self::V) -> Self::V;
    fn sub32(self, a: Self::V, b: Self::V) -> Self::V;
    /// 32-bit lane `i`: `a[2i] * b[2i] + a[2i + 1] * b[2i + 1]` of the 16-bit lanes, wrapping.
    fn madd(self, a: Self::V, b: Self::V) -> Self::V;
    /// Shift left of the 16-bit lanes, wrapping.
    fn shl16<const N: i32>(self, a: Self::V) -> Self::V;
    /// Arithmetic shift right of the 16-bit lanes.
    fn shr16<const N: i32>(self, a: Self::V) -> Self::V;
    /// Arithmetic shift right of the 32-bit lanes.
    fn shr32<const N: i32>(self, a: Self::V) -> Self::V;
    /// The 32-bit lanes of `a`, then those of `b`, saturated to 16 bits.
    fn pack32(self, a: Self::V, b: Self::V) -> Self::V;
    /// The 16-bit lanes of `a`, then those of `b`, saturated to signed 8 bits.
    fn pack16_signed(self, a: Self::V, b: Self::V) -> Self::V;
    fn xor(self, a: Self::V, b: Self::V) -> Self::V;
    /// The 16-bit lanes of `a`, then those of `b`, saturated to unsigned 8 bits.
    fn pack16(self, a: Self::V, b: Self::V) -> Self::V;
    /// Interleaves the low halves of `a` and `b`, by lanes of 8, 16, 32 or 64 bits.
    fn zip_low8(self, a: Self::V, b: Self::V) -> Self::V;
    fn zip_high8(self, a: Self::V, b: Self::V) -> Self::V;
    fn zip_low16(self, a: Self::V, b: Self::V) -> Self::V;
    fn zip_high16(self, a: Self::V, b: Self::V) -> Self::V;
    fn zip_low32(self, a: Self::V, b: Self::V) -> Self::V;
    fn zip_high32(self, a: Self::V, b: Self::V) -> Self::V;
    fn zip_low64(self, a: Self::V, b: Self::V) -> Self::V;
    fn zip_high64(self, a: Self::V, b: Self::V) -> Self::V;

    /// 8 16-bit lanes from each of `rows`, one per part.
    fn load16(self, rows: [&[i16; 8]; L]) -> Self::V;
    /// 16 bytes from each of `rows`.
    fn load8(self, rows: [&[u8; 16]; L]) -> Self::V;
    /// The low 8 bytes of each part.
    fn store_low8(self, v: Self::V, out: [&mut [u8; 8]; L]);
    fn store8(self, v: Self::V, out: [&mut [u8; 16]; L]);
    /// 16 bytes at `AT` (0 or 16) of each 32.
    fn store16_in32<const AT: usize>(self, v: Self::V, out: [&mut [u8; 32]; L]);
    /// 8 pixels per part, from the 8 low bytes of each of `r`, `g` and `b`: 24 bytes. Bytes 24
    /// to 31 may be overwritten.
    fn store_rgb(self, r: Self::V, g: Self::V, b: Self::V, out: [&mut [u8; 32]; L]) {
        let mut rgba = [[0; 32]; L];
        self.store_rgba(r, g, b, rgba.each_mut());
        for (out, rgba) in out.into_iter().zip(&rgba) {
            let (pixels, _) = rgba.as_chunks::<4>();
            let (to, _) = out.as_chunks_mut::<3>();
            for (to, &[r, g, b, _]) in to.iter_mut().zip(pixels) {
                *to = [r, g, b];
            }
        }
    }
    /// The same with alpha 255: 32 bytes per part.
    fn store_rgba(self, r: Self::V, g: Self::V, b: Self::V, out: [&mut [u8; 32]; L]) {
        let opaque = self.splat_i16(-1);
        let red_green = self.zip_low8(r, g);
        let blue_alpha = self.zip_low8(b, opaque);
        let low = self.zip_low16(red_green, blue_alpha);
        let high = self.zip_high16(red_green, blue_alpha);
        let mut out = out;
        self.store16_in32::<0>(low, out.each_mut().map(|it| &mut **it));
        self.store16_in32::<16>(high, out);
    }
}
