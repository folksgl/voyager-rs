//! The dedicated evasion generator: the pseudo-legal moves that might answer a check (D-20).
//!
//! A king in check can be saved in three ways: it moves, the checker is captured, or a piece
//! blocks the line between a sliding checker and the king. Under double check no single
//! capture or block answers both checkers, so only the king may move (`Move_Generation.md`,
//! "Special Generators"). [`evasions`] generates exactly those candidates and nothing else, so
//! an in-check node filters a handful of moves rather than the whole pseudo-legal list.
//!
//! # The contract
//!
//! The output is the **order-preserving subsequence** of [`generate`](super::generate)'s output
//! made of:
//!
//! - every king move except castling (castling out of check is never legal);
//! - under a single check, every other move that lands in the
//!   [`CheckInfo`]'s check mask (the checker and the squares between it and the king);
//! - under a single check, en passant when the target square **or the captured pawn** is in the
//!   mask. The second case is taking a pawn that has just given check with its double push.
//!
//! So every move here is one `generate` would produce, and the pseudo-legal contract still
//! applies. A king step onto an attacked square, or a block by a pinned piece, is still
//! generated and left for [`is_legal`](super::is_legal) to reject (D-12).
//!
//! # How it is verified
//!
//! D-20 names this the third generation path and the risk that comes with it: a wrong
//! evasion generator and the legality filter can agree with each other while both are wrong.
//! INVARIANT 12 is the guard. In every in-check position, the evasions that pass `is_legal`
//! must be the same **set** as the full generator's moves that pass it. Three places check it,
//! none of them on the engine's runtime path:
//!
//! - the tests below, over random legal games;
//! - `tests/position_corpus.rs`, over the position corpus's in-check rows (D-43), against
//!   python-chess's legal moves;
//! - `PerftMode::Checked`, at every in-check node of D-40's authoritative run.

use crate::board::{Color, PieceKind, Position};

use super::generate::{BlackPawns, WhitePawns, pawn_moves, piece_moves};
use super::{CheckInfo, Gen, MoveList, SlidingAttacks, king_attacks, knight_attacks};

/// Writes the pseudo-legal moves that might get the side to move out of check into `list`,
/// replacing what was there (D-20).
///
/// The side to move must be in check, and `check_info` must have been computed for
/// `position`; debug builds assert both. Filter each move through
/// [`is_legal`](super::is_legal) before playing it, as with [`generate`](super::generate). The
/// module documentation states the contract exactly.
///
/// ```
/// use voyager::movegen::{CheckInfo, MoveList, evasions, is_legal};
/// use voyager::notation::fen;
///
/// // Double check from the rook on e8 and the knight on d3: only the king may move.
/// let position = fen::parse("4r1k1/8/8/8/8/3n4/8/3QK3 w - - 0 1").unwrap();
/// let info = CheckInfo::new(&position);
/// let mut list = MoveList::new();
/// evasions(&position, &info, &mut list);
/// let mut legal: Vec<String> = list
///     .as_slice()
///     .iter()
///     .filter(|&&m| is_legal(&position, &info, m))
///     .map(|m| m.to_string())
///     .collect();
/// legal.sort();
/// assert_eq!(legal, ["e1d2", "e1f1"]);
/// ```
pub fn evasions(position: &Position, check_info: &CheckInfo, list: &mut MoveList) {
    evasions_with::<Gen>(position, check_info, list);
}

/// [`evasions`] over a chosen sliding-attack backend (D-7).
pub(crate) fn evasions_with<S: SlidingAttacks>(
    position: &Position,
    check_info: &CheckInfo,
    list: &mut MoveList,
) {
    debug_assert!(
        check_info.describes(position),
        "evasions was handed the CheckInfo of a different position"
    );
    debug_assert!(
        check_info.in_check(),
        "evasions was called for a side that is not in check"
    );
    list.clear();

    let us = position.side_to_move();
    let occupied = position.occupied();
    let empty = !occupied;
    let capturable = position.by_color(us.opposite()) - position.by_kind(PieceKind::King);

    // Under double check the mask is empty and nothing but the king can help, so skip
    // the other pieces.
    if !check_info.checkers().more_than_one() {
        let mask = check_info.check_mask();
        match us {
            Color::White => pawn_moves::<WhitePawns>(position, us, empty, capturable, mask, list),
            Color::Black => pawn_moves::<BlackPawns>(position, us, empty, capturable, mask, list),
        }

        // Captures must take the checker; quiet moves must block.
        let (takes, blocks) = (capturable & mask, empty & mask);
        for from in position.pieces(us, PieceKind::Knight) {
            piece_moves(from, knight_attacks(from), takes, blocks, list);
        }
        for from in position.pieces(us, PieceKind::Bishop) {
            piece_moves(from, S::bishop_attacks(from, occupied), takes, blocks, list);
        }
        for from in position.pieces(us, PieceKind::Rook) {
            piece_moves(from, S::rook_attacks(from, occupied), takes, blocks, list);
        }
        for from in position.pieces(us, PieceKind::Queen) {
            piece_moves(from, S::queen_attacks(from, occupied), takes, blocks, list);
        }
    }

    let king = check_info.king();
    piece_moves(king, king_attacks(king), capturable, empty, list);
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::movegen::generate::generate_with;
    use crate::movegen::test_support::{legal_playout_positions, pseudo_legal_moves, xorshift};
    use crate::movegen::{
        Magic, Move, MoveFlag, RayWalk, en_passant_victim, generate, is_legal, make_move,
    };
    use crate::notation::fen;

    fn parse(record: &str) -> Position {
        fen::parse(record).unwrap_or_else(|e| panic!("{record}: {e}"))
    }

    fn evaded(position: &Position) -> Vec<Move> {
        let mut list = MoveList::new();
        evasions(position, &CheckInfo::new(position), &mut list);
        list.as_slice().to_vec()
    }

    /// The moves of `moves` that pass `is_legal` in `position`.
    fn legal(position: &Position, moves: &[Move]) -> BTreeSet<Move> {
        let info = CheckInfo::new(position);
        moves
            .iter()
            .copied()
            .filter(|&m| is_legal(position, &info, m))
            .collect()
    }

    fn generated(position: &Position) -> Vec<Move> {
        let mut list = MoveList::new();
        generate(position, &mut list);
        list.as_slice().to_vec()
    }

    /// The in-check positions, each with its exact legal move set from python-chess 1.11.2, an
    /// independent implementation, generated 2026-11-27.
    const CASES: &[(&str, &str, &str)] = &[
        (
            "double_check",
            "4r1k1/8/8/8/8/3n4/8/3QK3 w - - 0 1",
            "e1d2 e1f1",
        ),
        // A rook check along rank 4, blocked by a single push (d3d4) and by double pushes
        // (c2c4, e2e4). A push that lands off the check line (e2e3) is not an evasion.
        (
            "pawn_blocks_single_and_double",
            "7k/8/8/8/K6r/3P4/2P1P3/8 w - - 0 1",
            "a4a3 a4a5 a4b3 a4b5 c2c4 d3d4 e2e4",
        ),
        // A rook check along the back rank, blocked by promoting to any piece.
        (
            "promotion_blocks",
            "K6r/3P4/8/8/8/8/8/6k1 w - - 0 1",
            "a8a7 a8b7 d7d8b d7d8n d7d8q d7d8r",
        ),
        // A knight check: no block exists, but promoting with a capture takes the checker.
        (
            "promotion_captures_checker",
            "2n4k/1P2K3/8/8/8/8/8/8 w - - 0 1",
            "b7c8b b7c8n b7c8q b7c8r e7d7 e7d8 e7e6 e7e8 e7f6 e7f7 e7f8",
        ),
        // Both castling rights held and both paths clear, but the king is in check.
        (
            "knight_check_with_castling_rights",
            "4k3/8/8/8/8/3n4/8/R3K2R w KQ - 0 1",
            "e1d1 e1d2 e1e2 e1f1",
        ),
        // The knight could block on e4, but the bishop on a5 pins it.
        (
            "pinned_piece_cannot_block",
            "4r1k1/8/8/b7/8/8/3N4/4K3 w - - 0 1",
            "e1d1 e1f1 e1f2",
        ),
        // En passant takes the pawn that gives check, though d6 is not in the check mask.
        (
            "ep_captures_checker",
            "8/8/8/3pP3/4K3/8/8/k7 w - d6 0 1",
            "e4d3 e4d4 e4d5 e4e3 e4f3 e4f4 e4f5 e5d6",
        ),
        // En passant neither takes the checking queen nor blocks its diagonal.
        (
            "ep_under_slider_check",
            "k6q/8/8/6pP/3K4/8/8/8 w - g6 0 1",
            "d4c4 d4c5 d4d3 d4d5 d4e3 d4e4",
        ),
        // En passant that blocks: d6 lies on the rook's line to h6. No double push could have
        // given this check (python-chess flags it as an impossible check), but the FEN parser
        // accepts the board, so the generator must get it right. e5e6 blocks too.
        (
            "ep_blocks_check",
            "8/8/r6K/3pP3/8/8/8/k7 w - d6 0 1",
            "e5d6 e5e6 h6g5 h6g7 h6h5 h6h7",
        ),
        // The king takes an unprotected checker.
        (
            "king_captures_checker",
            "4k3/8/8/8/8/8/3q4/4K3 w - - 0 1",
            "e1d2 e1f1",
        ),
        ("checkmate", "R5k1/5ppp/8/8/8/8/8/6K1 b - - 0 1", ""),
    ];

    #[test]
    fn the_cases_have_exactly_the_independent_oracles_legal_moves() {
        for &(name, record, expected) in CASES {
            let position = parse(record);
            let expected: BTreeSet<String> =
                expected.split_whitespace().map(str::to_owned).collect();
            let actual: BTreeSet<String> = legal(&position, &evaded(&position))
                .iter()
                .map(Move::to_string)
                .collect();
            assert_eq!(actual, expected, "{name}: {record}");

            // The same case with the colours swapped, so the other side's code paths answer.
            let mirror = position.mirror();
            let flipped: BTreeSet<Move> = legal(&position, &evaded(&position))
                .into_iter()
                .map(mirrored)
                .collect();
            assert_eq!(flipped, legal(&mirror, &evaded(&mirror)), "{name} mirrored");
        }
    }

    /// The colour-flipped image of a move.
    fn mirrored(m: Move) -> Move {
        Move::new(m.from().flip_rank(), m.to().flip_rank(), m.flag())
    }

    #[test]
    fn castling_is_never_an_evasion() {
        for &(name, record, _) in CASES {
            let position = parse(record);
            assert!(
                evaded(&position)
                    .iter()
                    .all(|m| !matches!(m.flag(), MoveFlag::KingCastle | MoveFlag::QueenCastle)),
                "{name}"
            );
        }
    }

    /// In-check positions: the cases above, and every in-check position reached by random
    /// legal games from them and from the standard suite.
    fn legal_positions_in_check() -> Vec<Position> {
        let mut roots: Vec<&str> = CASES.iter().map(|&(_, record, _)| record).collect();
        roots.extend([
            fen::STARTING_POSITION,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
            "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1",
        ]);
        let positions: Vec<Position> =
            legal_playout_positions(&roots, 8, 40, 0x9e37_79b9_7f4a_7c15)
                .into_iter()
                .filter(|p| CheckInfo::new(p).in_check())
                .collect();
        assert!(positions.len() >= 200, "only {} in check", positions.len());
        positions
    }

    /// In-check boards reached by random **pseudo-legal** play, which can leave a king in check
    /// and so reach boards no game does. A generator must be right on any board.
    fn pseudo_legal_positions_in_check() -> Vec<Position> {
        let roots = [
            fen::STARTING_POSITION,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1",
        ];
        let mut positions = Vec::new();
        let mut state = 0x2545_f491_4f6c_dd1du64;
        for root in roots {
            for _ in 0..12 {
                let mut position = parse(root);
                for _ in 0..24 {
                    let moves = pseudo_legal_moves(&position);
                    if moves.is_empty() {
                        break;
                    }
                    state = xorshift(state);
                    let chosen = moves[usize::try_from(state % moves.len() as u64).unwrap()];
                    let _undo = make_move(&mut position, chosen);
                    if CheckInfo::new(&position).in_check() {
                        positions.push(position.clone()); // CLONE-OK: rec 3.6 — test scaffolding
                    }
                }
            }
        }
        assert!(positions.len() >= 20, "only {} in check", positions.len());
        positions
    }

    /// `generate`'s output cut down by the contract's rule, computed move by move from
    /// `CheckInfo` alone, sharing nothing with the generator's masked shifts.
    fn expected_subsequence(position: &Position) -> Vec<Move> {
        let info = CheckInfo::new(position);
        let mask = info.check_mask();
        generated(position)
            .into_iter()
            .filter(|&m| {
                if m.from() == info.king() {
                    !matches!(m.flag(), MoveFlag::KingCastle | MoveFlag::QueenCastle)
                } else if m.flag() == MoveFlag::EnPassant {
                    mask.contains(m.to()) || mask.contains(en_passant_victim(m.from(), m.to()))
                } else {
                    mask.contains(m.to())
                }
            })
            .collect()
    }

    #[test]
    fn evasions_are_generates_moves_cut_down_by_the_rule_in_order() {
        let positions = legal_positions_in_check()
            .into_iter()
            .chain(pseudo_legal_positions_in_check());
        for position in positions {
            assert_eq!(
                evaded(&position),
                expected_subsequence(&position),
                "{}",
                fen::serialize(&position)
            );
        }
    }

    #[test]
    fn filtered_evasions_equal_filtered_generation_as_a_set() {
        // INVARIANT 12, D-20's required differential, as Voyager checks it against itself.
        let positions = legal_positions_in_check()
            .into_iter()
            .chain(pseudo_legal_positions_in_check());
        for position in positions {
            assert_eq!(
                legal(&position, &evaded(&position)),
                legal(&position, &generated(&position)),
                "{}",
                fen::serialize(&position)
            );
        }
    }

    #[test]
    fn both_backends_generate_the_same_sequence() {
        let (mut magic, mut ray) = (MoveList::new(), MoveList::new());
        for position in legal_positions_in_check() {
            evasions_with::<Magic>(
                &position,
                &CheckInfo::new_with::<Magic>(&position),
                &mut magic,
            );
            evasions_with::<RayWalk>(
                &position,
                &CheckInfo::new_with::<RayWalk>(&position),
                &mut ray,
            );
            assert_eq!(
                magic.as_slice(),
                ray.as_slice(),
                "{}",
                fen::serialize(&position)
            );
            // The full generator over the same backends, for the subsequence test's premise.
            let mut full = MoveList::new();
            generate_with::<RayWalk>(&position, &mut full);
            assert_eq!(full.as_slice(), generated(&position).as_slice());
        }
    }

    #[test]
    fn evasions_are_colour_symmetric() {
        for position in legal_positions_in_check() {
            let flipped: BTreeSet<Move> = evaded(&position).into_iter().map(mirrored).collect();
            let of_mirror: BTreeSet<Move> = evaded(&position.mirror()).into_iter().collect();
            assert_eq!(flipped, of_mirror, "{}", fen::serialize(&position));
        }
    }
}
