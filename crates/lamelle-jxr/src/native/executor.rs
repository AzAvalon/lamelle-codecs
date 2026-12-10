//! Where a decode runs the work it shares out: always the calling thread.
//!
//! jxr 0.5.3 spreads tasks over a rayon pool; lamelle-jxr never starts a thread, so the caller
//! decides the parallelism (tiles are independent). The stages keep their task structure: this
//! runs every task in order on the calling thread.

/// Where a stage runs its tasks: in order, on the calling thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Executor {
    /// Every task on the calling thread, in order.
    Sequential,
}

pub(crate) fn admitted(_unit_bytes: u64, _most: usize, _limit: u64) -> usize {
    1
}

impl Executor {
    pub(crate) const fn if_worth(self, _worth_sharing: bool) -> Self {
        self
    }

    pub(crate) const fn threads(self) -> usize {
        1
    }

    pub(crate) fn join<RA, RB>(
        self,
        first: impl FnOnce() -> RA,
        second: impl FnOnce() -> RB,
    ) -> (RA, RB) {
        (first(), second())
    }

    pub(crate) fn enter<R>(self, operation: impl FnOnce() -> R) -> R {
        operation()
    }

    pub(crate) fn map<I, R>(self, items: Vec<I>, operation: impl Fn(I) -> R) -> Vec<R> {
        items.into_iter().map(operation).collect()
    }

    pub(crate) fn try_map<I, R, E>(
        self,
        items: Vec<I>,
        operation: impl Fn(I) -> Result<R, E>,
    ) -> Result<Vec<R>, E> {
        items.into_iter().map(operation).collect()
    }

    pub(crate) fn try_for_each<T, E>(
        self,
        items: &mut [T],
        operation: impl Fn(usize, &mut T) -> Result<(), E>,
    ) -> Result<(), E> {
        items
            .iter_mut()
            .enumerate()
            .try_for_each(|(index, item)| operation(index, item))
    }

    pub(crate) fn try_for_each_chunk<T, E>(
        self,
        items: &mut [T],
        size: usize,
        operation: impl Fn(usize, &mut [T]) -> Result<(), E>,
    ) -> Result<(), E> {
        items
            .chunks_mut(size.max(1))
            .enumerate()
            .try_for_each(|(index, chunk)| operation(index, chunk))
    }

    pub(crate) fn fold_chunks<T, R>(
        self,
        items: &mut [T],
        size: usize,
        identity: R,
        operation: impl Fn(usize, &mut [T]) -> R,
        combine: impl Fn(R, R) -> R,
    ) -> R {
        items
            .chunks_mut(size.max(1))
            .enumerate()
            .fold(identity, |total, (index, chunk)| {
                combine(total, operation(index, chunk))
            })
    }

    pub(crate) fn extend_with<R>(
        self,
        output: &mut Vec<R>,
        count: usize,
        _min_len: usize,
        operation: impl Fn(usize) -> R,
    ) {
        output.extend((0..count).map(operation));
    }
}
