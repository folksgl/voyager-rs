//! The transposition table (D-19): the only search data threads share (INVARIANT 19).
//!
//! **STUB(S4.4).** No storage yet. The table records the size the `Hash` option asked for,
//! and an age counter that `ucinewgame` resets. That is enough for the control layer to drive
//! its whole lifecycle. S4.4 fills it with real buckets:
//! - 16-byte entries, 4 per 64-byte bucket
//! - lockless XOR verification
//! - the bound flag derived at a single store site
//!
//! Every method already takes `&self`, so the table can sit behind an `Arc` and be cleared
//! without exclusive access.

use std::sync::atomic::{AtomicU8, Ordering};

/// A shared transposition table.
#[derive(Debug)]
pub struct TranspositionTable {
    /// The size the table was asked for, in mebibytes.
    megabytes: usize,
    /// Incremented once per search and stored in each entry for replacement (D-19).
    age: AtomicU8,
}

impl TranspositionTable {
    /// The `Hash` option's default size, in mebibytes (D-36).
    pub const DEFAULT_MEGABYTES: usize = 16;

    /// A table of `megabytes` mebibytes.
    ///
    /// **STUB(S4.4):** allocates nothing.
    #[must_use]
    pub const fn new(megabytes: usize) -> Self {
        Self {
            megabytes,
            age: AtomicU8::new(0),
        }
    }

    /// The size the table was asked for, in mebibytes.
    #[must_use]
    pub const fn megabytes(&self) -> usize {
        self.megabytes
    }

    /// Empties the table and resets its age. `ucinewgame` requires this (INVARIANT 30).
    ///
    /// **STUB(S4.4):** there are no entries to empty, so only the age is reset.
    pub fn clear(&self) {
        self.age.store(0, Ordering::Relaxed);
    }

    /// Marks the start of a new search, so older entries become preferred for replacement.
    pub fn new_search(&self) {
        self.age.fetch_add(1, Ordering::Relaxed);
    }

    /// The current age: the number of searches since the last clear, wrapping.
    #[must_use]
    pub fn age(&self) -> u8 {
        self.age.load(Ordering::Relaxed)
    }

    /// How full the table is, in permille, as `info hashfull` reports it.
    ///
    /// **STUB(S4.4):** always 0.
    #[must_use]
    pub const fn hashfull(&self) -> u32 {
        0
    }
}

impl Default for TranspositionTable {
    fn default() -> Self {
        Self::new(Self::DEFAULT_MEGABYTES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_resets_the_age() {
        let tt = TranspositionTable::new(32);
        assert_eq!(tt.megabytes(), 32);
        tt.new_search();
        tt.new_search();
        assert_eq!(tt.age(), 2);
        tt.clear();
        assert_eq!(tt.age(), 0);
        assert_eq!(tt.hashfull(), 0);
    }
}
