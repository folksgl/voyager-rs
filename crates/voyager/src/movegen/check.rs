//! The node-local check and pin masks: [`CheckInfo`] (D-9, D-10, D-12).
//!
//! D-12 generates pseudo-legal moves and verifies each one lazily, as the picker yields it.
//! The verification needs to know who is checking the king and which of our pieces are pinned
//! to it, and both are computed **once per node**, here, rather than per move tested. D-10
//! rejects maintaining them incrementally ("pins change on any slider move and on any move of
//! a blocking piece, so the inverse degenerates into recomputation"), and D-9's amendment keeps
//! them out of the `Undo` token for the same reason: recomputed state has no inverse to apply.
//! They live in this value instead, built at node entry and handed to
//! [`is_legal`](super::is_legal), which cannot be called without one. A question that needs
//! the checkers alone, whether a move the search would reduce gives check, goes to `in_check`,
//! which skips the pins and the check mask.
//!
//! # How it is computed
//!
//! Checkers by pawns and knights are a table lookup each. Sliders are found with a single
//! x-ray from the king: the king's rook and bishop attacks are computed with **only the
//! enemy's pieces as blockers**, so our own pieces are transparent and each ray stops at the
//! first enemy piece on it. Every enemy rook, bishop or queen found that way is a *sniper*,
//! and the squares between it and the king decide what it is:
//!
//! - nothing between: it gives check;
//! - exactly one piece between (necessarily ours, since the ray stopped at the first enemy
//!   piece): that piece is pinned;
//! - two or more: neither.
//!
//! The local Chess Programming Wiki subset has no page on pins (`Checks_and_Pinned_Pieces`
//! and `Pin` are cited by D-12 but are not in `../reference/`), so this is derived from the
//! definitions, and the tests check it against a brute-force recomputation that shares none of
//! the sniper logic.

use crate::board::{Bitboard, PieceKind, Position, Square};

use super::rays::between;
use super::{Gen, SlidingAttacks, knight_attacks, pawn_attacks};

/// Who checks the side to move's king, which of its pieces are pinned, and where a non-king
/// move must land to answer a check.
///
/// Computed once per node with [`CheckInfo::new`] and passed to
/// [`is_legal`](super::is_legal) for every move tested there. It describes one position: after
/// `make_move` it is stale, and debug builds catch a stale one being used.
///
/// ```
/// use voyager::board::{Bitboard, Square};
/// use voyager::movegen::CheckInfo;
/// use voyager::notation::fen;
///
/// // The black rook on e8 pins the white knight on e4 to the king on e1.
/// let position = fen::parse("4r1k1/8/8/8/4N3/8/8/4K3 w - - 0 1").unwrap();
/// let info = CheckInfo::new(&position);
/// assert!(!info.in_check());
/// assert_eq!(info.pinned(), Bitboard::from_square(Square::E4));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckInfo {
    /// The side to move's king.
    king: Square,
    /// The enemy pieces giving check.
    checkers: Bitboard,
    /// The side to move's pieces that are absolutely pinned to its king.
    pinned: Bitboard,
    /// Where a non-king move must land: everywhere when not in check; the checker and the
    /// squares between it and the king under a single check; nowhere under double check.
    check_mask: Bitboard,
    /// The key of the position this was computed for, so a stale value is caught in debug
    /// builds. It is not part of the value in release builds.
    #[cfg(debug_assertions)]
    key: crate::board::Key,
}

/// Whether the side to move in `position` is in check: [`CheckInfo::in_check`] without the
/// pins and the check mask. The search asks it of every move it would reduce, after making it,
/// and needs nothing else there.
#[must_use]
pub(crate) fn in_check(position: &Position) -> bool {
    in_check_with::<Gen>(position)
}

/// [`in_check`] over a chosen sliding-attack backend (D-7). It tests the attackers
/// [`CheckInfo::new_with`] collects, cheapest first, and stops at the first.
#[must_use]
pub(crate) fn in_check_with<S: SlidingAttacks>(position: &Position) -> bool {
    let us = position.side_to_move();
    let them = us.opposite();
    let king = position.king_square(us);
    let theirs = position.by_color(them);
    // Kings cannot check: they are never adjacent (FEN rule S8, then legal play).
    let leapers = (pawn_attacks(us, king) & position.pieces(them, PieceKind::Pawn))
        | (knight_attacks(king) & position.pieces(them, PieceKind::Knight));
    if !leapers.is_empty() {
        return true;
    }
    let occupied = position.occupied();
    let queens = position.by_kind(PieceKind::Queen);
    let orthogonal = theirs & (position.by_kind(PieceKind::Rook) | queens);
    if !orthogonal.is_empty() && !(S::rook_attacks(king, occupied) & orthogonal).is_empty() {
        return true;
    }
    let diagonal = theirs & (position.by_kind(PieceKind::Bishop) | queens);
    !diagonal.is_empty() && !(S::bishop_attacks(king, occupied) & diagonal).is_empty()
}

impl CheckInfo {
    /// The check and pin masks of `position`, for its side to move.
    #[must_use]
    pub fn new(position: &Position) -> Self {
        Self::new_with::<Gen>(position)
    }

    /// [`CheckInfo::new`] over a chosen sliding-attack backend (D-7). D-40's authoritative
    /// perft runs this with `RayWalk`, so no magic table participates in it.
    #[must_use]
    pub(crate) fn new_with<S: SlidingAttacks>(position: &Position) -> Self {
        let us = position.side_to_move();
        let them = us.opposite();
        let king = position.king_square(us);
        let theirs = position.by_color(them);
        let occupied = position.occupied();

        // A pawn of `them` attacks the king from exactly the squares a pawn of `us` standing on
        // the king's square would attack. Kings cannot check: they are never adjacent (FEN rule
        // S8, then legal play).
        let mut checkers = (pawn_attacks(us, king) & position.pieces(them, PieceKind::Pawn))
            | (knight_attacks(king) & position.pieces(them, PieceKind::Knight));

        let queens = position.by_kind(PieceKind::Queen);
        let orthogonal = theirs & (position.by_kind(PieceKind::Rook) | queens);
        let diagonal = theirs & (position.by_kind(PieceKind::Bishop) | queens);
        let snipers = (S::rook_attacks(king, theirs) & orthogonal)
            | (S::bishop_attacks(king, theirs) & diagonal);

        let mut pinned = Bitboard::EMPTY;
        for sniper in snipers {
            let blockers = between(king, sniper) & occupied;
            if blockers.is_empty() {
                checkers |= Bitboard::from_square(sniper);
            } else if !blockers.more_than_one() {
                pinned |= blockers;
            }
        }

        let check_mask = if checkers.is_empty() {
            Bitboard::FULL
        } else if checkers.more_than_one() {
            Bitboard::EMPTY
        } else {
            let mut single = checkers;
            let checker = single.pop_lsb().unwrap_or(king);
            checkers | between(king, checker)
        };

        Self {
            king,
            checkers,
            pinned,
            check_mask,
            #[cfg(debug_assertions)]
            key: position.key(),
        }
    }

    /// The side to move's king.
    #[must_use]
    pub const fn king(&self) -> Square {
        self.king
    }

    /// The enemy pieces giving check: empty, one square, or two under double check.
    #[must_use]
    pub const fn checkers(&self) -> Bitboard {
        self.checkers
    }

    /// The side to move's pieces that are absolutely pinned to its king.
    #[must_use]
    pub const fn pinned(&self) -> Bitboard {
        self.pinned
    }

    /// Whether the side to move is in check.
    #[must_use]
    pub const fn in_check(&self) -> bool {
        !self.checkers.is_empty()
    }

    /// Where a move by anything but the king must land: every square when not in check; the
    /// checker plus the squares between it and the king under a single check; no square under
    /// double check, when only the king may move (`Move_Generation.md`, "Special Generators").
    ///
    /// This is also exactly the target set [`evasions`](super::evasions) gives its non-king
    /// pieces.
    #[must_use]
    pub(crate) const fn check_mask(&self) -> Bitboard {
        self.check_mask
    }

    /// Whether this was computed for `position`.
    ///
    /// Debug builds compare position keys. Release builds carry no key, cannot tell, and
    /// answer `true`; the check exists to make a `CheckInfo` reused across `make_move` a loud
    /// failure in tests and in the perft profile.
    #[must_use]
    pub(crate) fn describes(&self, position: &Position) -> bool {
        #[cfg(debug_assertions)]
        {
            self.key == position.key()
        }
        #[cfg(not(debug_assertions))]
        {
            let _ = position;
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Color;
    use crate::movegen::test_support::assert_check_info_agrees as assert_agrees;
    use crate::notation::fen;

    fn parse(record: &str) -> Position {
        fen::parse(record).unwrap_or_else(|e| panic!("{record}: {e}"))
    }

    fn set(squares: &[Square]) -> Bitboard {
        squares.iter().fold(Bitboard::EMPTY, |b, &s| b.set(s))
    }

    #[test]
    fn hand_checked_checks_and_pins() {
        const A1: Square = Square::A1;
        const A5: Square = Square::A5;
        const B1: Square = Square::B1;
        const B4: Square = Square::B4;
        const C1: Square = Square::C1;
        const C3: Square = Square::C3;
        const D1: Square = Square::D1;
        const D2: Square = Square::D2;
        const D3: Square = Square::D3;
        const E2: Square = Square::E2;
        const E3: Square = Square::E3;
        const E4: Square = Square::E4;
        const E8: Square = Square::E8;
        const G2: Square = Square::G2;
        /// (record, checkers, pinned, check mask); a mask of `None` means every square.
        type Case = (
            &'static str,
            &'static [Square],
            &'static [Square],
            Option<&'static [Square]>,
        );
        let cases: &[Case] = &[
            ("4k3/8/8/8/8/8/8/4K3 w - - 0 1", &[], &[], None),
            // Check by each kind. The mask is the checker plus the squares between it and e1.
            ("4k3/8/8/8/8/8/3p4/4K3 w - - 0 1", &[D2], &[], Some(&[D2])),
            ("4k3/8/8/8/8/3n4/8/4K3 w - - 0 1", &[D3], &[], Some(&[D3])),
            (
                "4k3/8/8/b7/8/8/8/4K3 w - - 0 1",
                &[A5],
                &[],
                Some(&[A5, B4, C3, D2]),
            ),
            (
                "4k3/8/8/8/4r3/8/8/4K3 w - - 0 1",
                &[E4],
                &[],
                Some(&[E4, E3, E2]),
            ),
            (
                "4k3/8/8/8/8/8/8/q3K3 w - - 0 1",
                &[A1],
                &[],
                Some(&[A1, B1, C1, D1]),
            ),
            // Double check: no square answers both, so only the king may move.
            (
                "4r1k1/8/8/8/8/3n4/8/3QK3 w - - 0 1",
                &[E8, D3],
                &[],
                Some(&[]),
            ),
            // Pins along a file, along a rank (adjacent to the king), and along a diagonal.
            ("4r1k1/8/8/8/4N3/8/8/4K3 w - - 0 1", &[], &[E4], None),
            ("6k1/8/8/8/8/8/8/r2BK3 w - - 0 1", &[], &[D1], None),
            ("6k1/8/8/b7/8/8/3P4/4K3 w - - 0 1", &[], &[D2], None),
            // Two of our pieces in the way is no pin; neither is one of theirs.
            ("4r1k1/8/8/4N3/4B3/8/8/4K3 w - - 0 1", &[], &[], None),
            ("4r1k1/8/8/4n3/4B3/8/8/4K3 w - - 0 1", &[], &[], None),
            // A pin and a check at once, from different pieces.
            (
                "4r1k1/8/8/8/4N3/8/6n1/4K3 w - - 0 1",
                &[G2],
                &[E4],
                Some(&[G2]),
            ),
        ];
        for &(record, checkers, pinned, mask) in cases {
            let position = parse(record);
            let info = CheckInfo::new(&position);
            assert_eq!(info.checkers(), set(checkers), "{record}: checkers");
            assert_eq!(info.pinned(), set(pinned), "{record}: pinned");
            assert_eq!(info.in_check(), !checkers.is_empty(), "{record}: in check");
            let expected_mask = mask.map_or(Bitboard::FULL, set);
            assert_eq!(info.check_mask(), expected_mask, "{record}: check mask");
            assert_agrees(&position, record);
        }
    }

    #[test]
    fn the_masks_agree_with_brute_force_and_across_backends() {
        let records = [
            fen::STARTING_POSITION,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
            "8/8/8/KPp4r/8/8/8/7k w - c6 0 1",
            "6bk/8/8/3PpP2/8/8/K7/8 w - e6 0 1",
            "k6q/8/8/6pP/3K4/8/8/8 w - g6 0 1",
            "4r1k1/8/8/8/8/3n4/8/3QK3 w - - 0 1",
            "2QQ1Knk/Q4Qpp/2Q4Q/4Q3/1Q4Q1/3Q4/Q4Q2/2QQ3Q w - - 0 1",
        ];
        for record in records {
            let position = parse(record);
            assert_agrees(&position, record);
            assert_agrees(&position.mirror(), &format!("mirror of {record}"));
        }
    }

    #[test]
    fn a_stale_check_info_is_detected_in_debug_builds() {
        let start = Position::startpos();
        let info = CheckInfo::new(&start);
        assert!(info.describes(&start));
        if cfg!(debug_assertions) {
            assert!(!info.describes(&start.mirror()));
        }
        assert_eq!(info.king(), Square::E1);
        assert!(!info.in_check());
        assert_eq!(start.king_square(Color::Black), Square::E8);
    }
}
