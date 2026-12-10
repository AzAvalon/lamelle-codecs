//! What the kernels write to: what was written, and room behind it.

pub(crate) struct Tape<'a> {
    pub(super) start: *mut u8,
    /// So many bytes from `start` on are initialized.
    pub(super) initialized: usize,
    pub(super) capacity: usize,
    _bytes: core::marker::PhantomData<&'a mut [u8]>,
}

impl<'a> Tape<'a> {
    pub(crate) fn slice(bytes: &'a mut [u8]) -> Self {
        Self {
            start: bytes.as_mut_ptr(),
            initialized: bytes.len(),
            capacity: bytes.len(),
            _bytes: core::marker::PhantomData,
        }
    }
}
