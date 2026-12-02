//! Test-only move sources: a naive pseudo-legal reference generator, and random legal play.
//!
//! [`pseudo_legal_moves`] was the stand-in for `movegen::generate` before S1.8, and it is
//! kept, deliberately, as the **independent oracle** S1.8's differential D1 compares the real
//! generator against. It walks the mailbox square by square, computes pawn moves from
//! coordinates, and uses the ray-walk sliders — it shares none of the generator's setwise
//! code. It implements the same pseudo-legal contract (`movegen::generate`'s module docs),
//! castling included: the right is held, king and rook are home, the path is empty, and
//! whether the king passes through check is not tested. That is also all an inverse test or a
//! feature-change test needs, which is why make/unmake and the evaluation use it too.
//!
//! [`legal_playout_positions`] walks random **legal** lines with the real generator and
//! filter, for the tests that need varied but reachable positions.

use crate::board::{Bitboard, CastlingRights, Color, Piece, PieceKind, Position, Square};
use crate::movegen::attacks::attackers_to;
use crate::movegen::rays::between;
use crate::movegen::{
    CheckInfo, Magic, Move, MoveFlag, MoveList, RayWalk, SlidingAttacks, generate, is_legal,
    king_attacks, knight_attacks, make_move, pawn_attacks,
};
use crate::notation::fen;

/// One step of the same xorshift the engine's tables use, so the playouts are reproducible
/// without a `rand` dependency.
pub(crate) fn xorshift(state: u64) -> u64 {
    let mut x = state;
    x ^= x << 12;
    x ^= x >> 25;
    x ^= x << 27;
    x
}

fn push_pawn_move(moves: &mut Vec<Move>, from: Square, to: Square, capture: bool) {
    let promoting = matches!(to.rank().index(), 0 | 7);
    let flags: &[MoveFlag] = match (promoting, capture) {
        (false, false) => &[MoveFlag::Quiet],
        (false, true) => &[MoveFlag::Capture],
        (true, false) => &[
            MoveFlag::KnightPromotion,
            MoveFlag::BishopPromotion,
            MoveFlag::RookPromotion,
            MoveFlag::QueenPromotion,
        ],
        (true, true) => &[
            MoveFlag::KnightPromotionCapture,
            MoveFlag::BishopPromotionCapture,
            MoveFlag::RookPromotionCapture,
            MoveFlag::QueenPromotionCapture,
        ],
    };
    moves.extend(flags.iter().map(|&flag| Move::new(from, to, flag)));
}

fn pawn_moves(position: &Position, from: Square, moves: &mut Vec<Move>) {
    let us = position.side_to_move();
    let theirs = position.by_color(us.opposite());
    let kings = position.by_kind(PieceKind::King);
    let (step, home_rank) = match us {
        Color::White => (8i16, 1),
        Color::Black => (-8i16, 6),
    };

    let one = i16::from(from.index()) + step;
    if (0..64).contains(&one) {
        let one = Square::from_u6(u8::try_from(one).unwrap_or(0));
        if position.piece_at(one).is_none() {
            push_pawn_move(moves, from, one, false);
            let two = i16::from(from.index()) + 2 * step;
            if from.rank().index() == home_rank {
                let two = Square::from_u6(u8::try_from(two).unwrap_or(0));
                if position.piece_at(two).is_none() {
                    moves.push(Move::new(from, two, MoveFlag::DoublePawnPush));
                }
            }
        }
    }

    for to in pawn_attacks(us, from) - kings {
        if theirs.contains(to) {
            push_pawn_move(moves, from, to, true);
        } else if position.en_passant() == Some(to) {
            moves.push(Move::new(from, to, MoveFlag::EnPassant));
        }
    }
}

/// Every pseudo-legal move for the side to move, computed the slow and obvious way.
pub(crate) fn pseudo_legal_moves(position: &Position) -> Vec<Move> {
    let us = position.side_to_move();
    let ours = position.by_color(us);
    let theirs = position.by_color(us.opposite());
    let occupied = ours | theirs;
    let kings = position.by_kind(PieceKind::King);
    let mut moves = Vec::new();

    for from in ours {
        let Some(piece) = position.piece_at(from) else {
            continue;
        };
        if piece.kind == PieceKind::Pawn {
            pawn_moves(position, from, &mut moves);
            continue;
        }

        let targets = match piece.kind {
            PieceKind::Knight => knight_attacks(from),
            PieceKind::King => king_attacks(from),
            PieceKind::Bishop => RayWalk::bishop_attacks(from, occupied),
            PieceKind::Rook => RayWalk::rook_attacks(from, occupied),
            PieceKind::Queen => RayWalk::queen_attacks(from, occupied),
            PieceKind::Pawn => Bitboard::EMPTY,
        };

        for to in targets - ours - kings {
            let flag = if theirs.contains(to) {
                MoveFlag::Capture
            } else {
                MoveFlag::Quiet
            };
            moves.push(Move::new(from, to, flag));
        }
    }
    castling_moves(position, &mut moves);

    moves
}

/// Castling candidates: the right is held, the king and rook stand on their home squares, and
/// the squares between them are empty.
fn castling_moves(position: &Position, moves: &mut Vec<Move>) {
    let us = position.side_to_move();
    let (king_side, queen_side, rank) = match us {
        Color::White => (CastlingRights::WHITE_KING, CastlingRights::WHITE_QUEEN, 0u8),
        Color::Black => (CastlingRights::BLACK_KING, CastlingRights::BLACK_QUEEN, 7u8),
    };
    let square = |file: u8| Square::from_u6(rank * 8 + file);
    let king = Piece::new(us, PieceKind::King);
    let rook = Piece::new(us, PieceKind::Rook);
    if position.piece_at(square(4)) != Some(king) {
        return;
    }
    let empty = |files: &[u8]| {
        files
            .iter()
            .all(|&f| position.piece_at(square(f)).is_none())
    };
    let rights = position.castling();
    if rights.contains(king_side) && position.piece_at(square(7)) == Some(rook) && empty(&[5, 6]) {
        moves.push(Move::new(square(4), square(6), MoveFlag::KingCastle));
    }
    if rights.contains(queen_side)
        && position.piece_at(square(0)) == Some(rook)
        && empty(&[1, 2, 3])
    {
        moves.push(Move::new(square(4), square(2), MoveFlag::QueenCastle));
    }
}

/// The legal moves of `position`, through the real generator and filter.
pub(crate) fn legal_moves(position: &Position) -> Vec<Move> {
    let info = CheckInfo::new(position);
    let mut list = MoveList::new();
    generate(position, &mut list);
    list.as_slice()
        .iter()
        .copied()
        .filter(|&m| is_legal(position, &info, m))
        .collect()
}

/// `position`'s checkers and pinned pieces recomputed by brute force, sharing nothing with
/// `CheckInfo`'s sniper walk.
///
/// Checkers are every enemy attacker of the king (`attackers_to`). A piece of ours is pinned
/// when lifting it off the board lets an enemy slider attack the king that could not before:
/// the definition of an absolute pin, applied one piece at a time.
pub(crate) fn brute_force_masks(position: &Position) -> (Bitboard, Bitboard) {
    let us = position.side_to_move();
    let theirs = position.by_color(us.opposite());
    let king = position.king_square(us);
    let occupied = position.occupied();
    let sliders = position.by_kind(PieceKind::Bishop)
        | position.by_kind(PieceKind::Rook)
        | position.by_kind(PieceKind::Queen);

    let checkers = attackers_to::<RayWalk>(position, king, occupied) & theirs;
    let before = checkers & sliders;
    let mut pinned = Bitboard::EMPTY;
    for piece in position.by_color(us) - Bitboard::from_square(king) {
        let lifted = occupied - Bitboard::from_square(piece);
        let after = attackers_to::<RayWalk>(position, king, lifted) & theirs & sliders;
        if !(after - before).is_empty() {
            pinned = pinned.set(piece);
        }
    }
    (checkers, pinned)
}

/// Checks `position`'s `CheckInfo` against the brute force (D4) and across both backends (D2).
pub(crate) fn assert_check_info_agrees(position: &Position, label: &str) {
    let info = CheckInfo::new_with::<RayWalk>(position);
    assert_eq!(
        info,
        CheckInfo::new_with::<Magic>(position),
        "{label}: backends differ"
    );
    let (checkers, pinned) = brute_force_masks(position);
    assert_eq!(info.checkers(), checkers, "{label}: checkers");
    let in_check = !checkers.is_empty();
    assert_eq!(
        super::check::in_check_with::<RayWalk>(position),
        in_check,
        "{label}: in_check"
    );
    assert_eq!(
        super::check::in_check_with::<Magic>(position),
        in_check,
        "{label}: in_check"
    );
    assert_eq!(info.pinned(), pinned, "{label}: pinned");
    assert_eq!(info.king(), position.king_square(position.side_to_move()));
    let expected_mask = match checkers.count() {
        0 => Bitboard::FULL,
        1 => {
            let checker = checkers.into_iter().next().unwrap_or(info.king());
            checkers | between(info.king(), checker)
        }
        _ => Bitboard::EMPTY,
    };
    assert_eq!(info.check_mask(), expected_mask, "{label}: check mask");
}

/// The colour-flipped image of a move: its move in [`Position::mirror`]'s position.
pub(crate) fn mirrored(m: Move) -> Move {
    Move::new(m.from().flip_rank(), m.to().flip_rank(), m.flag())
}

/// Every position on `games` random legal lines of up to `plies` plies from each root, the
/// roots included. Reproducible: the lines are drawn from `seed` with [`xorshift`].
pub(crate) fn legal_playout_positions(
    roots: &[&str],
    games: usize,
    plies: usize,
    seed: u64,
) -> Vec<Position> {
    let mut state = seed;
    let mut positions = Vec::new();
    for root in roots {
        let start = fen::parse(root).unwrap_or_else(|e| panic!("{root}: {e}"));
        for _ in 0..games {
            let mut position = start.clone(); // CLONE-OK: rec 3.6 — test scaffolding
            positions.push(position.clone()); // CLONE-OK: rec 3.6 — test scaffolding
            for _ in 0..plies {
                let moves = legal_moves(&position);
                if moves.is_empty() {
                    break;
                }
                state = xorshift(state);
                let chosen = moves[usize::try_from(state % moves.len() as u64).unwrap_or(0)];
                let _undo = make_move(&mut position, chosen);
                positions.push(position.clone()); // CLONE-OK: rec 3.6 — test scaffolding
            }
        }
    }
    positions
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::movegen::generate::generate_with;
    use crate::movegen::legality::{is_legal_by_making, is_legal_with};

    /// Where the random games start: the standard suite, and the shapes the edge cases
    /// exercise — promotions, both castlings, en passant and its horizontal pin.
    const ROOTS: &[&str] = &[
        fen::STARTING_POSITION,
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
        "r2q1rk1/pP1p2pp/Q4n2/bbp1p3/Np6/1B3NBn/pPPP1PPP/R3K2R b KQ - 0 1",
        "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
        "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
        "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1",
        "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1",
        "4k3/8/8/2PpP3/8/8/8/4K3 w - d6 0 1",
        "8/8/8/KPp4r/8/8/8/7k w - c6 0 1",
    ];

    /// Every in-crate differential on one position (S1.8's plan, §3.3).
    fn check_everything(position: &mut Position) {
        let label = fen::serialize(position);

        // D2 (generation): both backends produce the same sequence.
        let (mut magic, mut ray) = (MoveList::new(), MoveList::new());
        generate_with::<Magic>(position, &mut magic);
        generate_with::<RayWalk>(position, &mut ray);
        assert!(magic.len() <= MoveList::CAPACITY, "{label}");
        assert_eq!(magic.as_slice(), ray.as_slice(), "D2 generation: {label}");

        // D1: the generator and the naive reference agree as sets.
        let generated: BTreeSet<Move> = magic.as_slice().iter().copied().collect();
        let reference: BTreeSet<Move> = pseudo_legal_moves(position).into_iter().collect();
        assert_eq!(generated, reference, "D1: {label}");

        // D4 and D2 (masks): the check and pin masks against brute force, on both backends.
        assert_check_info_agrees(position, &label);

        // D3 and D2 (legality): the lazy filter against making the move, on both backends.
        let info_magic = CheckInfo::new_with::<Magic>(position);
        let info_ray = CheckInfo::new_with::<RayWalk>(position);
        let mut legal = BTreeSet::new();
        for &m in magic.as_slice() {
            let lazy = is_legal_with::<Magic>(position, &info_magic, m);
            assert_eq!(
                lazy,
                is_legal_with::<RayWalk>(position, &info_ray, m),
                "D2 legality {m}: {label}"
            );
            assert_eq!(
                lazy,
                is_legal_by_making::<RayWalk>(position, m),
                "D3 {m}: {label}"
            );
            if lazy {
                legal.insert(m);
            }
        }

        // D5: the legal moves of the mirrored position are the mirrored legal moves.
        let flipped: BTreeSet<Move> = legal.iter().copied().map(mirrored).collect();
        let of_mirror: BTreeSet<Move> = legal_moves(&position.mirror()).into_iter().collect();
        assert_eq!(flipped, of_mirror, "D5: {label}");
    }

    /// Plays `games` random legal games of up to `plies` plies from every root, running every
    /// differential on every position reached. Returns how many positions were checked.
    fn fuzz(games: usize, plies: usize, seed: u64) -> usize {
        let mut state = seed;
        let mut checked = 0;
        for root in ROOTS {
            let start = fen::parse(root).unwrap_or_else(|e| panic!("{root}: {e}"));
            for _ in 0..games {
                let mut position = start.clone(); // CLONE-OK: rec 3.6 — test scaffolding
                for _ in 0..plies {
                    check_everything(&mut position);
                    checked += 1;
                    let moves = legal_moves(&position);
                    if moves.is_empty() {
                        break;
                    }
                    state = xorshift(state);
                    let chosen = moves[usize::try_from(state % moves.len() as u64).unwrap_or(0)];
                    let _undo = make_move(&mut position, chosen);
                }
            }
        }
        checked
    }

    #[test]
    fn every_differential_over_a_few_random_games() {
        assert!(fuzz(1, 24, 0x9E37_79B9_7F4A_7C15) > 100);
    }

    #[test]
    #[ignore = "T1: the large D1-D5 fuzz; run with `cargo test --profile perft -- --ignored`"]
    fn every_differential_over_many_random_games() {
        let checked = fuzz(400, 120, 0x2545_F491_4F6C_DD1D);
        assert!(checked > 100_000, "only {checked} positions checked");
    }
}
