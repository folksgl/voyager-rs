//! Legality tests over generated and untrusted moves (D-12, D-19).
//!
//! [`is_legal`] is D-12's lazy filter: given a pseudo-legal move and the node's
//! [`CheckInfo`], it decides whether the move leaves the mover's king safe, without making
//! the move. Three cases, cheapest and commonest last:
//!
//! 1. **The king moves.** Its destination must not be attacked once the king has left its
//!    square — the king is lifted out of the occupancy, or it would shelter behind itself on a
//!    checking ray and step straight back along it. Castling additionally needs the king out
//!    of check and its transit square unattacked; the current occupancy is right for those,
//!    because the only slider whose ray to f1, g1, d1 or c1 could run through e1 would be
//!    checking the king already.
//! 2. **En passant.** Simulated rather than predicted: both pawns leave their squares, the
//!    capturer lands, and the king must not be attacked on that board. D-12 singles this case
//!    out — "the one case no pin mask predicts", because the capture takes two pieces off one
//!    rank and can open a horizontal line onto the king — and the simulation also covers a
//!    diagonal pin, capturing the pawn that gives check, and capturing while a discovered
//!    slider check stands.
//! 3. **Everything else.** The destination must answer any check (the check mask), and a
//!    pinned piece must stay on the line through its king. A pinned piece can never answer a
//!    check, since its pin line meets the check line only at the king, and the conjunction
//!    says so with no special case. This is two bit tests, and it is nearly every move.
//!
//! [`is_pseudo_legal`] validates a move from an untrusted source, the transposition table
//! (D-19, INVARIANT 15). Its contract is [`generate`](super::generate)'s: a move is
//! pseudo-legal exactly when `generate` would produce it. It answers that per move, without
//! generating, through the same attack sets, pawn shifts and castling table. Its tests compare
//! it with `generate` over every one of the 65,536 encodings `Move::from_bits` can return.

use crate::board::{Bitboard, Color, PieceKind, Position, Square};

use super::attacks::{attackers_to, is_attacked_through};
use super::generate::{BlackPawns, PawnGeometry, WhitePawns, available_castlings};
use super::rays::line;
use super::{
    CheckInfo, Gen, Move, MoveFlag, SlidingAttacks, en_passant_victim, king_attacks,
    knight_attacks, make_move, pawn_attacks, unmake_move,
};

/// Whether the pseudo-legal move `m` leaves the mover's own king safe (D-12's lazy filter).
///
/// `m` must come from [`generate`](super::generate) for this `position` (or pass
/// [`is_pseudo_legal`]), and `check_info` must have been computed for this same position —
/// debug builds catch a stale one.
///
/// ```
/// use voyager::movegen::{CheckInfo, MoveList, generate, is_legal};
/// use voyager::notation::fen;
///
/// // The white rook on e2 is pinned by the rook on e8: it may move along the e-file only.
/// let position = fen::parse("4r1k1/8/8/8/8/8/4R3/4K3 w - - 0 1").unwrap();
/// let info = CheckInfo::new(&position);
/// let mut list = MoveList::new();
/// generate(&position, &mut list);
/// let legal: Vec<String> = list
///     .as_slice()
///     .iter()
///     .filter(|&&m| is_legal(&position, &info, m))
///     .map(|m| m.to_string())
///     .collect();
/// assert!(legal.contains(&"e2e8".to_owned()));
/// assert!(!legal.contains(&"e2d2".to_owned()));
/// ```
#[must_use]
pub fn is_legal(position: &Position, check_info: &CheckInfo, m: Move) -> bool {
    is_legal_with::<Gen>(position, check_info, m)
}

/// [`is_legal`] over a chosen sliding-attack backend (D-7).
#[must_use]
pub(crate) fn is_legal_with<S: SlidingAttacks>(
    position: &Position,
    check_info: &CheckInfo,
    m: Move,
) -> bool {
    debug_assert!(
        check_info.describes(position),
        "is_legal was handed the CheckInfo of a different position"
    );
    let (from, to) = (m.from(), m.to());
    let king = check_info.king();

    if from == king {
        let them = position.side_to_move().opposite();
        let occupied = position.occupied();
        return match m.flag() {
            MoveFlag::KingCastle | MoveFlag::QueenCastle => {
                !check_info.in_check()
                    && !is_attacked_through::<S>(position, transit(from, to), them, occupied)
                    && !is_attacked_through::<S>(position, to, them, occupied)
            }
            _ => !is_attacked_through::<S>(
                position,
                to,
                them,
                occupied - Bitboard::from_square(king),
            ),
        };
    }

    if m.flag() == MoveFlag::EnPassant {
        let victim = Bitboard::from_square(en_passant_victim(from, to));
        let occupancy = (position.occupied() - Bitboard::from_square(from) - victim)
            | Bitboard::from_square(to);
        let theirs = position.by_color(position.side_to_move().opposite()) - victim;
        return (attackers_to::<S>(position, king, occupancy) & theirs).is_empty();
    }

    check_info.check_mask().contains(to)
        && (!check_info.pinned().contains(from) || line(king, from).contains(to))
}

/// The square a castling king crosses: halfway between its origin and its destination.
fn transit(from: Square, to: Square) -> Square {
    Square::from_u6(u8::midpoint(from.index(), to.index()))
}

/// Whether `m` is legal, decided the slow way: make it, and see whether the mover's king can
/// be captured. Castling additionally needs the king out of check beforehand and its transit
/// square unattacked.
///
/// This is D-12's rejected "pseudo-legal with an eager check after make", kept as an
/// **oracle** for [`is_legal`]: it shares none of the check-mask, pin or en-passant logic,
/// only `make_move` and the attack test, both verified independently. D-40's authoritative
/// perft compares the two at every pseudo-legal move of every node it visits. `position` is
/// restored before returning.
pub(crate) fn is_legal_by_making<S: SlidingAttacks>(position: &mut Position, m: Move) -> bool {
    let us = position.side_to_move();
    let them = us.opposite();
    if matches!(m.flag(), MoveFlag::KingCastle | MoveFlag::QueenCastle) {
        let occupied = position.occupied();
        if is_attacked_through::<S>(position, m.from(), them, occupied)
            || is_attacked_through::<S>(position, transit(m.from(), m.to()), them, occupied)
        {
            return false;
        }
    }
    let undo = make_move(position, m);
    let king = position.king_square(us);
    let safe = !is_attacked_through::<S>(position, king, them, position.occupied());
    unmake_move(position, m, undo);
    safe
}

/// Whether `m`, a move from an untrusted source such as the transposition table, is
/// pseudo-legal in `position` (D-19, INVARIANT 15).
///
/// True exactly when [`generate`](super::generate) would produce `m` here. Any `u16` may
/// come back from a table entry, and a key collision can hand over a move from another
/// position entirely, so every TT move passes this test, then [`is_legal`], before it is
/// played. King safety is not checked here; `is_legal` decides that.
///
/// This is a free function rather than a `Position` method because `Move` belongs to
/// `movegen`. A `board` method taking one would invert the layering.
///
/// ```
/// use voyager::board::{Position, Square};
/// use voyager::movegen::{Move, MoveFlag, is_pseudo_legal};
///
/// let start = Position::startpos();
/// let double_push = Move::new(Square::E2, Square::E4, MoveFlag::DoublePawnPush);
/// assert!(is_pseudo_legal(&start, double_push));
/// // The same squares with the wrong flag are not a move `generate` makes.
/// assert!(!is_pseudo_legal(&start, Move::new(Square::E2, Square::E4, MoveFlag::Quiet)));
/// assert!(!is_pseudo_legal(&start, Move::NONE));
/// ```
#[must_use]
pub fn is_pseudo_legal(position: &Position, m: Move) -> bool {
    is_pseudo_legal_with::<Gen>(position, m)
}

/// [`is_pseudo_legal`] over a chosen sliding-attack backend (D-7).
#[must_use]
pub(crate) fn is_pseudo_legal_with<S: SlidingAttacks>(position: &Position, m: Move) -> bool {
    let us = position.side_to_move();
    let (from, to, flag) = (m.from(), m.to(), m.flag());
    let Some(piece) = position.piece_at(from) else {
        return false;
    };
    if piece.color != us {
        return false;
    }
    let occupied = position.occupied();
    let empty = !occupied;
    let capturable = position.by_color(us.opposite()) - position.by_kind(PieceKind::King);

    let attacks = match piece.kind {
        PieceKind::Pawn => {
            return match us {
                Color::White => pawn_pseudo_legal::<WhitePawns>(position, us, m, empty, capturable),
                Color::Black => pawn_pseudo_legal::<BlackPawns>(position, us, m, empty, capturable),
            };
        }
        PieceKind::Knight => knight_attacks(from),
        PieceKind::Bishop => S::bishop_attacks(from, occupied),
        PieceKind::Rook => S::rook_attacks(from, occupied),
        PieceKind::Queen => S::queen_attacks(from, occupied),
        PieceKind::King => {
            if matches!(flag, MoveFlag::KingCastle | MoveFlag::QueenCastle) {
                return available_castlings(position, us, occupied)
                    .any(|castling| castling.as_move() == m);
            }
            king_attacks(from)
        }
    };
    match flag {
        MoveFlag::Capture => (attacks & capturable).contains(to),
        MoveFlag::Quiet => (attacks & empty).contains(to),
        _ => false,
    }
}

/// [`is_pseudo_legal`] for a pawn of `us`, through the same shifts `generate` uses.
fn pawn_pseudo_legal<P: PawnGeometry>(
    position: &Position,
    us: Color,
    m: Move,
    empty: Bitboard,
    capturable: Bitboard,
) -> bool {
    let (from, to) = (m.from(), m.to());
    let target = Bitboard::from_square(to);
    let promotes = !(target & P::PROMOTION_RANK).is_empty();
    let captures = (pawn_attacks(us, from) & capturable).contains(to);
    let single = P::push(Bitboard::from_square(from)) & empty;
    let pushes = single == target;
    match m.flag() {
        MoveFlag::Quiet => pushes && !promotes,
        MoveFlag::Capture => captures && !promotes,
        MoveFlag::KnightPromotion
        | MoveFlag::BishopPromotion
        | MoveFlag::RookPromotion
        | MoveFlag::QueenPromotion => pushes && promotes,
        MoveFlag::KnightPromotionCapture
        | MoveFlag::BishopPromotionCapture
        | MoveFlag::RookPromotionCapture
        | MoveFlag::QueenPromotionCapture => captures && promotes,
        MoveFlag::DoublePawnPush => P::push(single & P::DOUBLE_PUSH_STAGING) & empty == target,
        MoveFlag::EnPassant => {
            position.en_passant() == Some(to) && pawn_attacks(us, from).contains(to)
        }
        MoveFlag::KingCastle
        | MoveFlag::QueenCastle
        | MoveFlag::Reserved6
        | MoveFlag::Reserved7 => false,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::board::Piece;
    use crate::movegen::test_support::{legal_playout_positions, pseudo_legal_moves, xorshift};
    use crate::movegen::{Magic, MoveList, RayWalk, evasions, generate};
    use crate::notation::fen;

    fn parse(record: &str) -> Position {
        fen::parse(record).unwrap_or_else(|e| panic!("{record}: {e}"))
    }

    fn legal_moves(position: &Position) -> BTreeSet<Move> {
        let info = CheckInfo::new(position);
        let mut list = MoveList::new();
        generate(position, &mut list);
        list.as_slice()
            .iter()
            .copied()
            .filter(|&m| is_legal(position, &info, m))
            .collect()
    }

    fn spelled(moves: &BTreeSet<Move>) -> BTreeSet<String> {
        moves.iter().map(Move::to_string).collect()
    }

    /// The edge cases, each with its exact legal move set from python-chess 1.11.2 — an
    /// independent implementation — generated 2026-11-26.
    const EDGE_CASES: &[(&str, &str, &str)] = &[
        // En passant: the horizontal two-pawn discovery, for each side.
        (
            "ep_horizontal_pin_white",
            "8/8/8/KPp4r/8/8/8/7k w - c6 0 1",
            "a5a4 a5a6 a5b6 b5b6",
        ),
        (
            "ep_horizontal_pin_black",
            "7K/8/8/8/R4pPk/8/8/8 b - g3 0 1",
            "f4f3 h4g3 h4g4 h4g5 h4h3",
        ),
        // A diagonally pinned pawn may take en passant along its pin line, and only along it.
        (
            "ep_along_diagonal_pin",
            "6bk/8/8/3PpP2/8/8/K7/8 w - e6 0 1",
            "a2a1 a2a3 a2b1 a2b2 a2b3 d5e6 f5e6 f5f6",
        ),
        (
            "ep_off_diagonal_pin",
            "7b/8/8/3pP3/8/8/8/K6k w - d6 0 1",
            "a1a2 a1b1 a1b2",
        ),
        // En passant that removes the checking pawn, and one that leaves a slider's check.
        (
            "ep_captures_checker",
            "8/8/8/3pP3/4K3/8/8/k7 w - d6 0 1",
            "e4d3 e4d4 e4d5 e4e3 e4f3 e4f4 e4f5 e5d6",
        ),
        (
            "ep_under_slider_check",
            "k6q/8/8/6pP/3K4/8/8/8 w - g6 0 1",
            "d4c4 d4c5 d4d3 d4d5 d4e3 d4e4",
        ),
        // Castling: both legal; through check; past an attacked b1; out of check; into check;
        // blocked.
        (
            "castle_both_legal",
            "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1",
            "a1a2 a1a3 a1a4 a1a5 a1a6 a1a7 a1a8 a1b1 a1c1 a1d1 e1c1 e1d1 e1d2 e1e2 e1f1 e1f2 e1g1 \
             h1f1 h1g1 h1h2 h1h3 h1h4 h1h5 h1h6 h1h7 h1h8",
        ),
        (
            "castle_f1_attacked",
            "4kr2/8/8/8/8/8/8/R3K2R w KQ - 0 1",
            "a1a2 a1a3 a1a4 a1a5 a1a6 a1a7 a1a8 a1b1 a1c1 a1d1 e1c1 e1d1 e1d2 e1e2 h1f1 h1g1 h1h2 \
             h1h3 h1h4 h1h5 h1h6 h1h7 h1h8",
        ),
        (
            "castle_b1_attacked",
            "1r2k3/8/8/8/8/8/8/R3K2R w KQ - 0 1",
            "a1a2 a1a3 a1a4 a1a5 a1a6 a1a7 a1a8 a1b1 a1c1 a1d1 e1c1 e1d1 e1d2 e1e2 e1f1 e1f2 e1g1 \
             h1f1 h1g1 h1h2 h1h3 h1h4 h1h5 h1h6 h1h7 h1h8",
        ),
        (
            "castle_in_check",
            "4r1k1/8/8/8/8/8/8/R3K2R w KQ - 0 1",
            "e1d1 e1d2 e1f1 e1f2",
        ),
        (
            "castle_g1_attacked",
            "4k1r1/8/8/8/8/8/8/R3K2R w KQ - 0 1",
            "a1a2 a1a3 a1a4 a1a5 a1a6 a1a7 a1a8 a1b1 a1c1 a1d1 e1c1 e1d1 e1d2 e1e2 e1f1 e1f2 h1f1 \
             h1g1 h1h2 h1h3 h1h4 h1h5 h1h6 h1h7 h1h8",
        ),
        (
            "castle_path_blocked",
            "r3k2r/8/8/8/8/8/8/RN2K2R w KQkq - 0 1",
            "a1a2 a1a3 a1a4 a1a5 a1a6 a1a7 a1a8 b1a3 b1c3 b1d2 e1d1 e1d2 e1e2 e1f1 e1f2 e1g1 h1f1 \
             h1g1 h1h2 h1h3 h1h4 h1h5 h1h6 h1h7 h1h8",
        ),
        // Promotions: quiet, capturing, under-promotions.
        (
            "promotions",
            "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1",
            "a8b6 a8c7 c8a7 c8b6 c8d6 c8e7 d7c6 d7c7 d7d6 d7e6 d7e7 d7e8 g2f1b g2f1n g2f1q g2f1r \
             g2g1b g2g1n g2g1q g2g1r g2h1b g2h1n g2h1q g2h1r",
        ),
        // Double check: the queen may not take the knight; only the king moves.
        (
            "double_check",
            "4r1k1/8/8/8/8/3n4/8/3QK3 w - - 0 1",
            "e1d2 e1f1",
        ),
        // A pinned rook moves along its pin line, up to and including the pinner.
        (
            "pinned_rook_on_file",
            "4r1k1/8/8/8/8/8/4R3/4K3 w - - 0 1",
            "e1d1 e1d2 e1f1 e1f2 e2e3 e2e4 e2e5 e2e6 e2e7 e2e8",
        ),
        // The king may not step back along the checking ray: e2e3 is missing.
        (
            "king_xray_retreat",
            "8/8/8/8/k7/8/4K3/4r3 w - - 0 1",
            "e2d2 e2d3 e2e1 e2f2 e2f3",
        ),
        // No legal moves: not in check, and in check.
        ("stalemate", "7k/5Q2/6K1/8/8/8/8/8 b - - 0 1", ""),
        ("checkmate", "R5k1/5ppp/8/8/8/8/8/6K1 b - - 0 1", ""),
    ];

    #[test]
    fn the_edge_cases_have_exactly_the_independent_oracles_legal_moves() {
        for &(name, record, expected) in EDGE_CASES {
            let position = parse(record);
            let expected: BTreeSet<String> =
                expected.split_whitespace().map(str::to_owned).collect();
            assert_eq!(
                spelled(&legal_moves(&position)),
                expected,
                "{name}: {record}"
            );
            // In check, the evasion generator must reach the same set (INVARIANT 12).
            let info = CheckInfo::new(&position);
            if info.in_check() {
                let mut list = MoveList::new();
                evasions(&position, &info, &mut list);
                let evading: BTreeSet<Move> = list
                    .as_slice()
                    .iter()
                    .copied()
                    .filter(|&m| is_legal(&position, &info, m))
                    .collect();
                assert_eq!(spelled(&evading), expected, "{name} evasions: {record}");
            }
        }
    }

    /// The colour-flipped image of a move.
    fn mirrored(m: Move) -> Move {
        Move::new(m.from().flip_rank(), m.to().flip_rank(), m.flag())
    }

    #[test]
    fn the_edge_cases_hold_for_the_other_colour_too() {
        // Each case again with the colours swapped through `Position::mirror()`, so the
        // black-side code paths answer the same questions.
        for &(name, record, _) in EDGE_CASES {
            let position = parse(record);
            let flipped: BTreeSet<Move> =
                legal_moves(&position).into_iter().map(mirrored).collect();
            assert_eq!(flipped, legal_moves(&position.mirror()), "{name} mirrored");
        }
    }

    /// Edge cases, the standard suite, and positions from random legal play out of them.
    fn sample_positions() -> Vec<Position> {
        let mut roots: Vec<&str> = EDGE_CASES.iter().map(|&(_, record, _)| record).collect();
        roots.extend([
            fen::STARTING_POSITION,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
        ]);
        legal_playout_positions(&roots, 2, 12, 0x2545_f491_4f6c_dd1d)
    }

    #[test]
    fn the_lazy_filter_agrees_with_making_every_move() {
        // D3: `is_legal` against the eager oracle, which makes each move and asks whether the
        // king can be taken. They share only `make_move` and the attack test.
        for mut position in sample_positions() {
            let info = CheckInfo::new(&position);
            let mut list = MoveList::new();
            generate(&position, &mut list);
            for &m in list.as_slice() {
                let lazy = is_legal(&position, &info, m);
                let eager = is_legal_by_making::<RayWalk>(&mut position, m);
                assert_eq!(lazy, eager, "{m} in {}", fen::serialize(&position));
            }
        }
    }

    #[test]
    fn both_backends_agree_on_legality() {
        // D2's legality half.
        for position in sample_positions() {
            let magic = CheckInfo::new_with::<Magic>(&position);
            let ray = CheckInfo::new_with::<RayWalk>(&position);
            let mut list = MoveList::new();
            generate(&position, &mut list);
            for &m in list.as_slice() {
                assert_eq!(
                    is_legal_with::<Magic>(&position, &magic, m),
                    is_legal_with::<RayWalk>(&position, &ray, m),
                    "{m} in {}",
                    fen::serialize(&position)
                );
            }
        }
    }

    /// Positions for the exhaustive `is_pseudo_legal` scan: legal play from the edge cases
    /// and the suite, random pseudo-legal play (which can leave a king in check, the boards a
    /// generator must still be right on), and a few hand cases.
    fn pseudo_legal_scan_positions() -> Vec<Position> {
        let mut roots: Vec<&str> = EDGE_CASES.iter().map(|&(_, record, _)| record).collect();
        roots.extend([
            fen::STARTING_POSITION,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            // An en passant target nothing can capture; Black's castlings; blocked paths.
            "4k3/8/8/8/3P4/8/8/4K3 b - d3 0 1",
            "r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 1",
            "rn2k1nr/8/8/8/8/8/8/R2QK1NR w KQkq - 0 1",
        ]);
        let mut positions = legal_playout_positions(&roots, 1, 8, 0x9e37_79b9_7f4a_7c15);

        let mut state = 0x2545_f491_4f6c_dd1du64;
        for root in &roots[roots.len() - 8..] {
            for _ in 0..2 {
                let mut position = parse(root);
                for _ in 0..10 {
                    let moves = pseudo_legal_moves(&position);
                    if moves.is_empty() {
                        break;
                    }
                    state = xorshift(state);
                    let chosen = moves[usize::try_from(state % moves.len() as u64).unwrap()];
                    let _undo = make_move(&mut position, chosen);
                    positions.push(position.clone()); // CLONE-OK: rec 3.6 — test scaffolding
                }
            }
        }
        positions
    }

    /// `generate`'s output as a membership table over all 65,536 encodings.
    fn generated_table(position: &Position) -> Vec<bool> {
        let mut table = vec![false; 1 << 16];
        let mut list = MoveList::new();
        generate(position, &mut list);
        for &m in list.as_slice() {
            table[usize::from(m.bits())] = true;
        }
        table
    }

    #[test]
    fn pseudo_legality_is_exactly_generation_over_every_encoding() {
        // INVARIANT 15's real meaning: a table entry can decode to any u16, so the predicate
        // must agree with `generate` on all of them, on both backends. The accepted set must
        // also equal the slow square-by-square generator's, which shares none of the setwise
        // helpers `generate` and `is_pseudo_legal` have in common.
        for position in pseudo_legal_scan_positions() {
            let generated = generated_table(&position);
            let mut accepted = BTreeSet::new();
            for bits in 0..=u16::MAX {
                let m = Move::from_bits(bits);
                let expected = generated[usize::from(bits)];
                let magic = is_pseudo_legal_with::<Magic>(&position, m);
                let ray = is_pseudo_legal_with::<RayWalk>(&position, m);
                assert!(
                    magic == expected && ray == expected,
                    "{m} (flag {:?}, bits {bits:#06x}): generated {expected}, magic {magic}, \
                     ray walk {ray}, in {}",
                    m.flag(),
                    fen::serialize(&position)
                );
                if expected {
                    accepted.insert(m);
                }
            }
            let slow: BTreeSet<Move> = pseudo_legal_moves(&position).into_iter().collect();
            assert_eq!(accepted, slow, "{}", fen::serialize(&position));
        }
    }

    #[test]
    fn a_move_from_another_position_is_accepted_only_if_generated_here() {
        // The key-collision case in miniature: a TT move stored by one position, probed by
        // another.
        let positions = pseudo_legal_scan_positions();
        for pair in positions.windows(2) {
            let (stored, probing) = (&pair[0], &pair[1]);
            let here = generated_table(probing);
            let mut list = MoveList::new();
            generate(stored, &mut list);
            for &m in list.as_slice() {
                assert_eq!(
                    is_pseudo_legal(probing, m),
                    here[usize::from(m.bits())],
                    "{m} from {} asked of {}",
                    fen::serialize(stored),
                    fen::serialize(probing)
                );
            }
        }
    }

    #[test]
    fn the_enemy_king_is_never_a_capture_target() {
        // FEN rule S4 rejects a position where the side to move can take the king, so this
        // board is built directly, as in `generate.rs`'s test of the same rule: every white
        // piece attacks the black king on e5. No encoding that lands on e5 may pass.
        let mut position = Position::empty();
        for (square, piece) in [
            (Square::A1, Piece::new(Color::White, PieceKind::King)),
            (Square::E5, Piece::new(Color::Black, PieceKind::King)),
            (Square::D4, Piece::new(Color::White, PieceKind::Pawn)),
            (Square::C4, Piece::new(Color::White, PieceKind::Knight)),
            (Square::B2, Piece::new(Color::White, PieceKind::Bishop)),
            (Square::E1, Piece::new(Color::White, PieceKind::Rook)),
            (Square::H5, Piece::new(Color::White, PieceKind::Queen)),
        ] {
            position.put(square, piece);
        }
        let accepted_onto_king: Vec<Move> = (0..=u16::MAX)
            .map(Move::from_bits)
            .filter(|m| m.to() == Square::E5 && is_pseudo_legal(&position, *m))
            .collect();
        assert!(accepted_onto_king.is_empty(), "{accepted_onto_king:?}");
        // The same pieces do have moves; the exclusion is what rejects these.
        assert!(is_pseudo_legal(
            &position,
            Move::new(Square::E1, Square::E4, MoveFlag::Quiet)
        ));
    }

    #[test]
    fn pseudo_legality_is_colour_symmetric() {
        // Black's pawn geometry is a separate monomorph; the mirror makes every position ask
        // it the same questions White's answered.
        for position in pseudo_legal_scan_positions() {
            let flipped = position.mirror();
            for bits in 0..=u16::MAX {
                let m = Move::from_bits(bits);
                assert_eq!(
                    is_pseudo_legal(&position, m),
                    is_pseudo_legal(&flipped, mirrored(m)),
                    "{m} in {} vs its mirror",
                    fen::serialize(&position)
                );
            }
        }
    }

    #[test]
    fn untrusted_moves_are_rejected_for_the_right_reasons() {
        let start = Position::startpos();
        let castles = parse("r3k2r/8/8/8/8/8/8/R3K2R w Kq - 0 1");
        let blocked = parse("r3k2r/8/8/8/8/8/8/RN2K2R w KQkq - 0 1");
        let cases: &[(&str, &Position, Move, bool)] = &[
            ("the null move", &start, Move::NONE, false),
            (
                "a double push",
                &start,
                Move::new(Square::E2, Square::E4, MoveFlag::DoublePawnPush),
                true,
            ),
            (
                "a reserved flag on a real from/to",
                &start,
                Move::new(Square::E2, Square::E3, MoveFlag::Reserved6),
                false,
            ),
            (
                "a double push flagged as a single push",
                &start,
                Move::new(Square::E2, Square::E4, MoveFlag::Quiet),
                false,
            ),
            (
                "a capture onto an empty square",
                &start,
                Move::new(Square::G1, Square::F3, MoveFlag::Capture),
                false,
            ),
            (
                "a quiet move onto our own piece",
                &start,
                Move::new(Square::B1, Square::D2, MoveFlag::Quiet),
                false,
            ),
            (
                "the other side's move",
                &start,
                Move::new(Square::E7, Square::E5, MoveFlag::DoublePawnPush),
                false,
            ),
            (
                "a held, clear castling",
                &castles,
                Move::new(Square::E1, Square::G1, MoveFlag::KingCastle),
                true,
            ),
            (
                "castling without the right",
                &castles,
                Move::new(Square::E1, Square::C1, MoveFlag::QueenCastle),
                false,
            ),
            (
                "castling through a piece",
                &blocked,
                Move::new(Square::E1, Square::C1, MoveFlag::QueenCastle),
                false,
            ),
            (
                "castling with a quiet flag",
                &castles,
                Move::new(Square::E1, Square::G1, MoveFlag::Quiet),
                false,
            ),
        ];
        for &(name, position, m, expected) in cases {
            assert_eq!(is_pseudo_legal(position, m), expected, "{name}: {m}");
        }
    }
}
