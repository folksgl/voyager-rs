//! Castling rights, and the 64-entry mask that maintains them.
//!
//! Split out of `position.rs` (rec 1.6) because make/unmake needs a table here and
//! `position.rs` was already long enough. What the split buys beyond line count is that the
//! rights type and the one table that updates it sit next to each other, so the update rule
//! cannot be reimplemented somewhere else by accident.
//!
//! # Why a table and not four branches
//!
//! Castling rights are lost by a king move, by a rook move, **and by a rook being captured on
//! its home square**. Written as branches, the third case is the one that gets forgotten — it
//! is the only one where the side losing the right is not the side moving, and it produces a
//! perft mismatch at depth four rather than a visible failure. As a table it is one
//! expression covering all three:
//!
//! ```text
//! rights &= UPDATE_MASK[from] & UPDATE_MASK[to]
//! ```
//!
//! `from` covers the king and rook moves, `to` covers the rook capture, and every square that
//! is not a home square masks nothing. D-3 excluded Chess960, so the six home squares are
//! constants rather than per-position state.

use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign};

use super::Square;

/// Which castlings remain potentially legal.
///
/// The bits are ordered so that numeric descent is the canonical `KQkq` spelling,
/// which is what lets a parser check ordering and uniqueness with one comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct CastlingRights(u8);

impl CastlingRights {
    /// No side may castle.
    pub const NONE: Self = Self(0);
    /// White may castle kingside.
    pub const WHITE_KING: Self = Self(0b1000);
    /// White may castle queenside.
    pub const WHITE_QUEEN: Self = Self(0b0100);
    /// Black may castle kingside.
    pub const BLACK_KING: Self = Self(0b0010);
    /// Black may castle queenside.
    pub const BLACK_QUEEN: Self = Self(0b0001);
    /// Both sides may castle both ways.
    pub const ALL: Self = Self(0b1111);

    /// Creates rights from the raw four-bit mask.
    #[must_use]
    pub(crate) const fn from_bits(bits: u8) -> Self {
        Self(bits & 0b1111)
    }

    /// The raw four-bit mask.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether every right in `other` is present.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether no side may castle.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl BitAnd for CastlingRights {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for CastlingRights {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl BitOr for CastlingRights {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for CastlingRights {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// The six squares whose involvement in a move destroys a right, and the right destroyed.
///
/// Written once, read by both the `const fn` builder and the runtime re-derivation test, so
/// the two are not independent about *which* squares matter — only about how the table is
/// assembled from them. That is the part worth cross-checking: the square list is six lines
/// of prose anyone can read against the rules, and the assembly is a loop.
const HOME_SQUARES: [(Square, CastlingRights); 6] = [
    (Square::E1, CastlingRights(0b1100)),
    (Square::H1, CastlingRights::WHITE_KING),
    (Square::A1, CastlingRights::WHITE_QUEEN),
    (Square::E8, CastlingRights(0b0011)),
    (Square::H8, CastlingRights::BLACK_KING),
    (Square::A8, CastlingRights::BLACK_QUEEN),
];

/// Builds [`UPDATE_MASK`] at compile time.
const fn build_update_mask() -> [CastlingRights; 64] {
    let mut table = [CastlingRights::ALL; 64];

    let mut index = 0;
    while index < HOME_SQUARES.len() {
        let (square, lost) = HOME_SQUARES[index];
        let slot = square.index() as usize;
        // `!lost` restricted to four bits: the entry keeps every right the square does not
        // destroy. Written as an XOR against `ALL` because `!` on a `u8` would set the four
        // unused high bits and `from_bits` masking them off again would read as an accident.
        table[slot] = CastlingRights(CastlingRights::ALL.0 ^ lost.0);
        index += 1;
    }

    table
}

/// What castling rights survive a move touching each square.
///
/// `rights & UPDATE_MASK[from] & UPDATE_MASK[to]` is the whole update. Sixty-four entries are
/// `ALL`; six are not.
pub(crate) static UPDATE_MASK: [CastlingRights; 64] = build_update_mask();

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Color, PieceKind, Position};

    /// An independent runtime re-derivation of [`UPDATE_MASK`] (rec 3.3).
    ///
    /// Built by asking, for every square, which of the four rights that square can destroy —
    /// a per-right question over `Square::ALL` rather than a per-square write over a short
    /// list, so it fails if the `const fn` builder writes the right value into the wrong slot.
    fn runtime_update_mask() -> [CastlingRights; 64] {
        let rules = [
            (CastlingRights::WHITE_KING, [Square::E1, Square::H1]),
            (CastlingRights::WHITE_QUEEN, [Square::E1, Square::A1]),
            (CastlingRights::BLACK_KING, [Square::E8, Square::H8]),
            (CastlingRights::BLACK_QUEEN, [Square::E8, Square::A8]),
        ];

        let mut table = [CastlingRights::ALL; 64];
        for square in Square::ALL {
            let mut surviving = 0u8;
            for (right, destroyers) in rules {
                if !destroyers.contains(&square) {
                    surviving |= right.bits();
                }
            }
            table[usize::from(square.index())] = CastlingRights::from_bits(surviving);
        }
        table
    }

    #[test]
    fn const_table_matches_a_runtime_re_derivation() {
        let runtime = runtime_update_mask();
        for square in Square::ALL {
            let slot = usize::from(square.index());
            assert_eq!(UPDATE_MASK[slot], runtime[slot], "{square:?}");
        }
    }

    #[test]
    fn only_the_six_home_squares_mask_anything() {
        let home: Vec<Square> = HOME_SQUARES.iter().map(|&(square, _)| square).collect();
        for square in Square::ALL {
            let entry = UPDATE_MASK[usize::from(square.index())];
            if home.contains(&square) {
                assert_ne!(entry, CastlingRights::ALL, "{square:?}");
            } else {
                assert_eq!(entry, CastlingRights::ALL, "{square:?}");
            }
        }
    }

    #[test]
    fn the_masks_name_the_rights_the_rules_name() {
        let cases = [
            (Square::E1, 0b0011),
            (Square::H1, 0b0111),
            (Square::A1, 0b1011),
            (Square::E8, 0b1100),
            (Square::H8, 0b1101),
            (Square::A8, 0b1110),
        ];
        for (square, expected) in cases {
            assert_eq!(
                UPDATE_MASK[usize::from(square.index())].bits(),
                expected,
                "{square:?}"
            );
        }
    }

    #[test]
    fn a_rook_capture_on_h1_clears_white_kingside() {
        // The case branches forget: Black's rook takes on h1, and it is *White* that loses a
        // right. `to` is what covers it.
        let rights = CastlingRights::ALL
            & UPDATE_MASK[usize::from(Square::A8.index())]
            & UPDATE_MASK[usize::from(Square::H1.index())];
        assert!(!rights.contains(CastlingRights::WHITE_KING));
        assert!(!rights.contains(CastlingRights::BLACK_QUEEN));
        assert!(rights.contains(CastlingRights::WHITE_QUEEN));
        assert!(rights.contains(CastlingRights::BLACK_KING));
    }

    #[test]
    fn a_king_move_clears_both_of_its_sides_rights() {
        let rights = CastlingRights::ALL & UPDATE_MASK[usize::from(Square::E1.index())];
        assert_eq!(rights, CastlingRights::from_bits(0b0011));
    }

    #[test]
    fn the_starting_position_has_every_right_and_its_kings_at_home() {
        // Ties the table's square list to the board it describes, rather than to itself.
        let start = Position::startpos();
        assert_eq!(start.castling(), CastlingRights::ALL);
        for (square, color) in [(Square::E1, Color::White), (Square::E8, Color::Black)] {
            assert_eq!(
                start
                    .piece_at(square)
                    .map(|piece| (piece.color, piece.kind)),
                Some((color, PieceKind::King))
            );
        }
    }
}
