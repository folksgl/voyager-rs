//! Bitboard representation for Voyager.
//!
//! A [`Bitboard`] is a `u64` where bit `n` corresponds to
//! [`Square`](crate::board::Square) index `n` (a1 = 0, h8 = 63).

use std::ops::{
    BitAnd, BitAndAssign, BitOr, BitOrAssign, BitXor, BitXorAssign, Not, Sub, SubAssign,
};

use crate::board::Square;

/// A set of squares, one bit per square.
///
/// The field is private, and not because it carries an invariant — every `u64` is a valid
/// bitboard. It is private so that a bare direction shift has to be written on a `u64` that
/// was deliberately unwrapped, which is what makes INVARIANT 7 greppable. Use [`Bitboard::bits`]
/// and [`Bitboard::from_bits`] to cross the boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Bitboard(u64);

impl Bitboard {
    /// The empty set.
    pub const EMPTY: Self = Self(0);
    /// Every square on the board.
    pub const FULL: Self = Self(u64::MAX);

    /// The underlying bits, one per square.
    #[must_use]
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// A bitboard from raw bits, one per square.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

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

impl Sub for Bitboard {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 & !rhs.0)
    }
}

impl BitAndAssign for Bitboard {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl BitOrAssign for Bitboard {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitXorAssign for Bitboard {
    fn bitxor_assign(&mut self, rhs: Self) {
        self.0 ^= rhs.0;
    }
}

impl SubAssign for Bitboard {
    fn sub_assign(&mut self, rhs: Self) {
        self.0 &= !rhs.0;
    }
}

#[cfg(test)]
mod op_tests {
    use super::*;

    #[test]
    fn difference_removes_shared_squares() {
        let a1 = Square::ALL[0];
        let b1 = Square::ALL[1];
        let both = Bitboard::EMPTY.set(a1).set(b1);
        assert_eq!(both - Bitboard::from_square(a1), Bitboard::from_square(b1));

        let mut acc = both;
        acc -= Bitboard::from_square(b1);
        assert_eq!(acc, Bitboard::from_square(a1));
    }

    #[test]
    fn assign_ops_match_their_operators() {
        let a = Bitboard(0b1100);
        let b = Bitboard(0b1010);
        let mut and = a;
        and &= b;
        let mut or = a;
        or |= b;
        let mut xor = a;
        xor ^= b;
        assert_eq!((and, or, xor), (a & b, a | b, a ^ b));
    }
}
