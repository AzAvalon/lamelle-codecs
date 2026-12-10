//! The instruction set the kernels use: the best the processor has, chosen once, at most what
//! `LAMELLE_ZSTD_SIMD` allows (`scalar`, `sse2`, `avx2`, `neon`), for tests.

use std::sync::OnceLock;

/// Ordered from the least to the most capable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Isa {
    /// The safe code of the crate, with no kernel.
    Scalar,
    /// x86-64 without BMI2 and AVX2.
    Sse2,
    /// x86-64 with AVX2, BMI1, BMI2 and LZCNT.
    Avx2,
    Neon,
}

/// By the names that `LAMELLE_ZSTD_SIMD` and the fuzz targets give.
const NAMES: [(&str, Isa); 4] = [
    ("scalar", Isa::Scalar),
    ("sse2", Isa::Sse2),
    ("avx2", Isa::Avx2),
    ("neon", Isa::Neon),
];

impl Isa {
    fn named(name: &str) -> Option<Self> {
        NAMES
            .iter()
            .find(|(it, _)| *it == name)
            .map(|&(_, isa)| isa)
    }

    /// The best that the processor has.
    fn best() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            let all = std::is_x86_feature_detected!("avx2")
                && std::is_x86_feature_detected!("bmi1")
                && std::is_x86_feature_detected!("bmi2")
                && std::is_x86_feature_detected!("lzcnt");
            return if all { Self::Avx2 } else { Self::Sse2 };
        }
        #[cfg(target_arch = "aarch64")]
        return Self::Neon;
        #[allow(unreachable_code, reason = "reached on targets without kernels")]
        Self::Scalar
    }

    /// Whether a processor whose best is `best` runs `self`: the safe code, its best, and SSE2
    /// below AVX2.
    fn runs_on(self, best: Self) -> bool {
        self == Self::Scalar || self == best || (self == Self::Sse2 && best == Self::Avx2)
    }

    pub(crate) fn current() -> Self {
        #[cfg(feature = "fuzzing")]
        if let Some(isa) = OVERRIDE.get() {
            return isa.min(Self::detected());
        }
        Self::detected()
    }

    /// The instruction set of this process, chosen once: a cap below the best is honoured.
    fn detected() -> Self {
        static CURRENT: OnceLock<Isa> = OnceLock::new();
        *CURRENT.get_or_init(|| {
            let best = Self::best();
            let cap = std::env::var("LAMELLE_ZSTD_SIMD").ok();
            cap.as_deref()
                .and_then(Self::named)
                .filter(|&cap| cap < best && cap.runs_on(best))
                .unwrap_or(best)
        })
    }
}

#[cfg(feature = "fuzzing")]
std::thread_local! {
    /// For the fuzz targets: the instruction set of this thread, at most the processor's.
    static OVERRIDE: core::cell::Cell<Option<Isa>> = const { core::cell::Cell::new(None) };
}

/// For the fuzz targets: every instruction set this processor runs, by name.
#[cfg(feature = "fuzzing")]
pub(crate) fn available() -> Vec<&'static str> {
    let best = Isa::detected();
    let runs = NAMES.into_iter().filter(|&(_, isa)| isa.runs_on(best));
    runs.map(|(name, _)| name).collect()
}

/// For the fuzz targets: runs `run` with the instruction set `name` on this thread.
#[cfg(feature = "fuzzing")]
pub(crate) fn with<T>(name: &str, run: impl FnOnce() -> T) -> T {
    OVERRIDE.set(Isa::named(name));
    let result = run();
    OVERRIDE.set(None);
    result
}
