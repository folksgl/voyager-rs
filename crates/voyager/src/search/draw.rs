//! The single draw-score choke point (D-23, D-30, INVARIANT 18), and the draw rules that
//! aren't repetition.
//!
//! Every draw the search returns goes through [`draw_score`]: fifty-move, repetition,
//! stalemate and insufficient material. None of them is written as a literal zero. Contempt,
//! if it ever arrives, is a one-line change here and never touches the evaluation
//! (INVARIANT 27).
//!
//! Repetition is detected by the search's key stack (`repetition`). This module holds the
//! fifty-move threshold and the dead-position test.

use crate::board::{Bitboard, Color, PieceKind, Position};

/// The halfmove clock at which the fifty-move rule draws (D-3).
pub(crate) const FIFTY_MOVE_PLIES: u16 = 100;

/// The light squares: b1, a2 and every square of their colour.
const LIGHT_SQUARES: Bitboard = Bitboard::from_bits(0x55AA_55AA_55AA_55AA);

/// The score of a draw reached `ply` plies from the root, from the side to move's point of
/// view.
///
/// Exactly 0 in v1, which `bench` reproducibility requires (D-39).
#[must_use]
pub const fn draw_score(ply: usize) -> i32 {
    let _ = ply;
    0
}

/// Whether neither side can ever checkmate, whatever is played: a dead position (FIDE 5.2.2,
/// D-3). That means bare kings, a lone minor piece, or bishops that all stand on squares of
/// one colour. `KNvKN` and `KNNvK` aren't dead, because a mate is still possible there.
///
/// It reads D-10's incremental material counts (D-30). Only positions without pawns, rooks or
/// queens get as far as the bishop squares.
pub(crate) fn insufficient_material(position: &Position) -> bool {
    let count = |kind| position.count(Color::White, kind) + position.count(Color::Black, kind);
    if count(PieceKind::Pawn) + count(PieceKind::Rook) + count(PieceKind::Queen) > 0 {
        return false;
    }
    let (knights, bishops) = (count(PieceKind::Knight), count(PieceKind::Bishop));
    if knights + bishops <= 1 {
        return true;
    }
    if knights > 0 {
        return false;
    }
    let bishops = position.pieces(Color::White, PieceKind::Bishop)
        | position.pieces(Color::Black, PieceKind::Bishop);
    (bishops & LIGHT_SQUARES).is_empty() || (bishops & !LIGHT_SQUARES).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::fen;

    #[test]
    fn a_draw_is_zero_at_every_ply() {
        assert!((0..256).all(|ply| draw_score(ply) == 0));
    }

    #[test]
    fn the_light_squares_are_b1_and_a2s_colour() {
        // Indices from a1 = 0: b1, a2, h1, a8 are light; a1, h8, e1, d8 are dark.
        let light = |index| LIGHT_SQUARES.contains(crate::board::Square::new(index).unwrap());
        assert!([1, 8, 7, 56].into_iter().all(light));
        assert!(![0, 63, 4, 59].into_iter().any(light));
        assert_eq!(LIGHT_SQUARES.count(), 32);
    }

    #[test]
    fn only_dead_positions_have_insufficient_material() {
        let cases = [
            ("4k3/8/8/8/8/8/8/4K3 w - - 0 1", true),
            ("4k3/8/8/8/8/8/8/2N1K3 w - - 0 1", true),
            ("4k3/8/8/8/8/8/8/2b1K3 b - - 0 1", true),
            // Bishops all on dark squares, on both sides (c1, f8) or one (a1, c1).
            ("4kb2/8/8/8/8/8/8/2B1K3 w - - 0 1", true),
            ("4k3/8/8/8/8/8/8/B1B1K3 w - - 0 1", true),
            // Bishops on both colours, on both sides (c1, c8) or one (b1, c1).
            ("2b1k3/8/8/8/8/8/8/2B1K3 w - - 0 1", false),
            ("4k3/8/8/8/8/8/8/1BB1K3 w - - 0 1", false),
            // Mate is possible, though it can't be forced.
            ("4kn2/8/8/8/8/8/8/2N1K3 w - - 0 1", false),
            ("4k3/8/8/8/8/8/8/1NN1K3 w - - 0 1", false),
            ("4k3/8/8/8/8/8/8/2NBK3 w - - 0 1", false),
            ("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1", false),
            ("4k3/8/8/8/8/8/8/R3K3 w - - 0 1", false),
            ("4k3/8/8/8/8/8/8/3QK3 w - - 0 1", false),
        ];
        for (fen, expected) in cases {
            assert_eq!(
                insufficient_material(&fen::parse(fen).unwrap()),
                expected,
                "{fen}"
            );
        }
    }
}
