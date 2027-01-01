use std::ops::Deref;

/// Something of the session that is only ever replaced whole, and counts how
/// often it was: what was worked out from it is still right while the count is
/// the same. Comparing the count costs nothing, where a digest of the contents
/// costs more than all else there is to a frame of a drag.
#[derive(Debug)]
pub(super) struct Edition<T> {
    value: T,
    count: u64,
}

impl<T> Edition<T> {
    pub(super) fn new(value: T) -> Self {
        Self { value, count: 0 }
    }

    /// Puts `next` in its place and gives back what was there.
    pub(super) fn replace(&mut self, next: T) -> T {
        self.count += 1;
        std::mem::replace(&mut self.value, next)
    }

    pub(super) fn count(&self) -> u64 {
        self.count
    }
}

/// There is no way to change it in place: that would go uncounted.
impl<T> Deref for Edition<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}
