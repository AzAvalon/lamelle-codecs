//! CPU capabilities of a decode: where its stages run (the calling thread) and on which vectors.

use crate::native::executor::Executor;

/// Marker of the vector instruction set: the kernels pick it themselves
/// (`crate::simd`, chosen once per process, capped by `LAMELLE_JXR_SIMD`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Level;

impl Level {
    pub(crate) const fn new() -> Self {
        Self
    }
}

/// The capabilities of a decode.
#[derive(Clone, Copy, Debug)]
pub struct CpuCapabilities {
    level: Level,
    executor: Executor,
}

impl CpuCapabilities {
    /// The capabilities of this process.
    #[must_use]
    pub fn detect() -> Self {
        Self {
            level: Level,
            executor: Executor::Sequential,
        }
    }

    /// The same capabilities: every stage already runs on the calling thread.
    #[must_use]
    pub const fn on_calling_thread(self) -> Self {
        self
    }

    pub(crate) const fn level(self) -> Level {
        self.level
    }

    pub(crate) const fn executor(self) -> Executor {
        self.executor
    }
}
