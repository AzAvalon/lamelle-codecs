//! The instruction set the kernels use: the best the processor has, chosen once, at most what
//! `LAMELLE_JPEG_SIMD` allows (`scalar`, `sse2`, `avx2`, `neon`, `simd128`), for tests.

use std::sync::OnceLock;

/// Ordered from the least to the most capable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Isa {
    Scalar,
    Sse2,
    Avx2,
    Neon,
    Simd128,
}

impl Isa {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "scalar" => Self::Scalar,
            "sse2" => Self::Sse2,
            "avx2" => Self::Avx2,
            "neon" => Self::Neon,
            "simd128" => Self::Simd128,
            _ => return None,
        })
    }

    /// The best that the processor has.
    fn best() -> Self {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        if std::is_x86_feature_detected!("avx2") {
            return Self::Avx2;
        }
        #[cfg(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ))]
        return Self::Sse2;
        #[cfg(target_arch = "aarch64")]
        return Self::Neon;
        #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
        return Self::Simd128;
        #[allow(unreachable_code, reason = "reached on targets without vector kernels")]
        Self::Scalar
    }

    pub(crate) fn current() -> Self {
        static CURRENT: OnceLock<Isa> = OnceLock::new();
        *CURRENT.get_or_init(|| {
            let best = Self::best();
            let cap = std::env::var("LAMELLE_JPEG_SIMD").ok();
            match cap.as_deref().and_then(Self::named) {
                // Within one family: SSE2 below AVX2; any cap below what is there is honoured.
                Some(cap) if cap < best && (cap == Self::Scalar || cap == Self::Sse2) => cap,
                _ => best,
            }
        })
    }
}
