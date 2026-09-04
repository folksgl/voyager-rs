//! Bitboard representation for Voyager.
//!
//! A [`Bitboard`] is a `u64` where bit `n` corresponds to
//! [`Square`](voyager_core::Square) index `n` (a1 = 0, h8 = 63).

use std::ops::{BitAnd, BitOr, BitXor, Not};

use voyager_core::Square;

/// A set of squares, one bit per square.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Bitboard(pub u64);

impl Bitboard {
    /// The empty set.
    pub const EMPTY: Self = Self(0);
    /// Every square on the board.
    pub const FULL: Self = Self(u64::MAX);

    /// A bitboard containing only `square`.
    #[must_use]
    pub const fn from_square(square: Square) -> Self {
        Self(1u64 << square.index())
    }

    /// Whether `square` is in the set.
    #[must_use]
    pub const fn contains(self, square: Square) -> bool {
        self.0 & (1u64 << square.index()) != 0
    }

    /// Adds `square` to the set.
    #[must_use]
    pub const fn set(self, square: Square) -> Self {
        Self(self.0 | (1u64 << square.index()))
    }

    /// Removes `square` from the set.
    #[must_use]
    pub const fn clear(self, square: Square) -> Self {
        Self(self.0 & !(1u64 << square.index()))
    }

    /// The number of squares in the set.
    #[must_use]
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    /// Whether the set is empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl BitAnd for Bitboard {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl BitOr for Bitboard {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitXor for Bitboard {
    type Output = Self;
    fn bitxor(self, rhs: Self) -> Self {
        Self(self.0 ^ rhs.0)
    }
}

impl Not for Bitboard {
    type Output = Self;
    fn not(self) -> Self {
        Self(!self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_and_clear() {
        let a1 = Square::new(0).unwrap();
        let board = Bitboard::EMPTY.set(a1);
        assert!(board.contains(a1));
        assert_eq!(board.count(), 1);
        assert!(board.clear(a1).is_empty());
    }
}
