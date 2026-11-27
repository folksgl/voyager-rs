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

    /// Whether the set holds two or more squares.
    ///
    /// Resetting the lowest set bit leaves something behind exactly when there was more than
    /// one: the Chess Programming Wiki's "Single Populated Bitboards" idiom
    /// (`Population_Count.md`), cheaper than a full count. Move generation asks it of the
    /// checker set, where two checkers means only the king may move.
    #[must_use]
    pub const fn more_than_one(self) -> bool {
        self.0 & self.0.wrapping_sub(1) != 0
    }

    /// Removes and returns the lowest-indexed square in the set.
    ///
    /// Returns `None` when the set is empty. This is the primitive
    /// [`Bitboard`]'s [`Iterator`] is built from; reach for the iterator unless
    /// the loop needs to modify the set as it goes.
    // `u8::try_from` is not a `const fn`, and the alternative — dropping `const` to gain
    // a `try_from` whose error arm is unreachable — trades a compile-time guarantee for a
    // branch that can never be taken. The cast is total here: the early return means
    // `self.0` is non-zero, so `trailing_zeros()` is in `0..64` and the low eight bits it
    // truncates to are the whole value.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "trailing_zeros() of a non-zero u64 is < 64; see above"
    )]
    pub const fn pop_lsb(&mut self) -> Option<Square> {
        if self.0 == 0 {
            return None;
        }
        // `Square::new` would hand back an `Option` no caller could act on, and
        // `expect` is banned outside `#[cfg(test)]`. `from_u6` is the total decode
        // rec 1.2 adds for exactly this shape.
        let square = Square::from_u6(self.0.trailing_zeros() as u8);
        self.0 &= self.0 - 1;
        Some(square)
    }
}

/// Yields each square in the set, lowest index first.
///
/// The bitboard is consumed as it is walked — it is [`Copy`], so `for square in
/// position.pieces(us, Knight)` iterates a register-resident copy and leaves the
/// caller's value alone. That is the point of iterating by value rather than by
/// reference: the accumulator stays in a register.
///
/// [`Bitboard::count`] is an inherent method and therefore wins name resolution
/// against [`Iterator::count`]. The two agree on the answer — both are the number
/// of squares in the set — so the shadowing costs nothing beyond knowing it happens.
///
/// [`Bitboard::is_empty`] is the one place this bites. It takes `self` by value, so on a
/// `Bitboard` it wins as expected; but on a `&Bitboard` — inside `iter().all(|b| …)`, say —
/// the by-reference `ExactSizeIterator::is_empty` matches first and rustc warns about the
/// ambiguity under `future_incompatible`. That method is still unstable, so the code means
/// what it looks like today, but with `-D warnings` the build fails. Write `b.bits() == 0`
/// on a reference receiver, or dereference it.
///
/// `clippy::copy_iterator` objects to this pairing in general, because iterating a
/// `Copy` type leaves the original untouched and that surprises a reader expecting
/// `for` to consume. Here it is the specification rather than an accident: rec 1.8
/// asks for it precisely so the accumulator stays in a register, and
/// `iterating_leaves_the_callers_bitboard_untouched` pins the behaviour so it cannot
/// drift into a surprise later.
#[allow(
    clippy::copy_iterator,
    reason = "rec 1.8 wants iteration over a register-resident copy; pinned by test"
)]
impl Iterator for Bitboard {
    type Item = Square;

    fn next(&mut self) -> Option<Square> {
        self.pop_lsb()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.count() as usize;
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for Bitboard {}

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

    #[test]
    fn pop_lsb_walks_the_set_in_ascending_order_and_empties_it() {
        let mut board = Bitboard::FULL;
        for expected in Square::ALL {
            assert_eq!(board.pop_lsb(), Some(expected));
        }
        assert!(board.is_empty());
        assert_eq!(board.pop_lsb(), None);
    }

    #[test]
    fn pop_lsb_on_the_empty_set_yields_nothing() {
        let mut board = Bitboard::EMPTY;
        assert_eq!(board.pop_lsb(), None);
        assert!(board.is_empty());
    }

    #[test]
    fn iteration_visits_exactly_the_squares_the_set_contains() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..1_000 {
            state ^= state << 12;
            state ^= state >> 25;
            state ^= state << 27;
            let board = Bitboard::from_bits(state);

            let visited: Vec<Square> = board.collect();

            assert_eq!(visited.len(), board.count() as usize);
            assert!(visited.windows(2).all(|w| w[0].index() < w[1].index()));
            for square in Square::ALL {
                assert_eq!(
                    board.contains(square),
                    visited.contains(&square),
                    "{square:?} in {:#018x}",
                    board.bits()
                );
            }
        }
    }

    #[test]
    fn iterating_leaves_the_callers_bitboard_untouched() {
        // `Bitboard: Copy`, so the `for` loop takes a copy. If that ever stops being
        // true, every `for square in position.pieces(..)` in movegen silently starts
        // consuming the position's bitboard.
        let board = Bitboard::FULL;
        let count = board.into_iter().count();
        assert_eq!(count, 64);
        assert_eq!(board.count(), 64);
    }

    #[test]
    fn more_than_one_agrees_with_the_count() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut boards = vec![
            Bitboard::EMPTY,
            Bitboard::FULL,
            Bitboard::from_bits(1 << 63),
        ];
        for _ in 0..1_000 {
            state ^= state << 12;
            state ^= state >> 25;
            state ^= state << 27;
            // Sparse words too, so the one- and two-square cases are well represented.
            boards.push(Bitboard::from_bits(
                state & state.rotate_left(17) & state.rotate_left(31),
            ));
            boards.push(Bitboard::from_bits(state));
        }
        for square in Square::ALL {
            boards.push(Bitboard::from_square(square));
        }
        for board in boards {
            assert_eq!(
                board.more_than_one(),
                board.count() > 1,
                "{:#018x}",
                board.bits()
            );
        }
    }

    #[test]
    fn size_hint_is_exact() {
        let mut board = Bitboard::from_bits(0x0000_0000_0000_00ff);
        assert_eq!(board.size_hint(), (8, Some(8)));
        assert_eq!(board.len(), 8);
        board.pop_lsb();
        assert_eq!(board.size_hint(), (7, Some(7)));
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
