//! Static exchange evaluation: D-20's swap-list algorithm, shared with D-21's ordering.
//!
//! [`see`] plays out every capture on a move's destination square, least valuable attacker
//! first, with each side free to stop when continuing would lose. It returns the material the
//! side to move comes out with. Quiescence filters on it (SEE ≥ 0, D-20); ordering only
//! **partitions** captures with it, so a capture that loses is still searched, last (D-21).
//!
//! It is a heuristic over the square, not a search:
//! - **Pins are ignored.** A pinned piece still recaptures. Legality is `is_legal`'s job, and
//!   D-21's ordering only needs a partition.
//! - Sliders hidden behind a capturer join as it leaves (x-rays), including behind a king, and
//!   so do sliders behind an en passant victim.
//! - A pawn that captures onto its last rank becomes a queen, whether it moves first or
//!   recaptures.
//! - A king recaptures only onto a square the other side no longer attacks, x-rays included.
//!   This is the one legality rule SEE keeps. Without it the two kings' values cancel, and the
//!   swap list plays out king-takes-king lines. The move being evaluated isn't checked: a
//!   pseudo-legal king move onto a defended square loses the king's whole value.
//! - Of two attackers of the same kind, the one on the lower square goes first, so which
//!   x-ray appears first can differ from the best order. This is the usual approximation.
//!
//! The values in [`SEE_VALUES`] are for exchanges only. The evaluation is the net (D-25).

use crate::board::{Bitboard, Color, PieceKind, Position, Square};

use super::Gen;
use super::attacks::{SlidingAttacks, attackers_to};
use super::make::en_passant_victim;
use super::moves::{Move, MoveFlag};
use super::ordering::captured_kind;

/// Exchange values in centipawns, indexed by [`PieceKind::index`]: pawn, knight, bishop, rook,
/// queen, king (CONSTANTS).
///
/// A king recaptures only onto a square the other side no longer attacks, so in a legal move's
/// exchange the king is never captured. Its value decides only a pseudo-legal king move onto
/// a defended square, which it makes hugely negative. These values
/// become D-36 `tune` parameters in stage 6. Quiescence's SEE filter and delta pruning read
/// them, so changing one moves `bench`.
pub const SEE_VALUES: [i32; 6] = [100, 300, 300, 500, 900, 20_000];

/// The squares a pawn promotes on: the first and eighth ranks. A pawn of each colour can only
/// reach one of them.
const PROMOTION_SQUARES: Bitboard = Bitboard::from_bits(0xff00_0000_0000_00ff);

/// The most captures one square can see: one per piece.
const MAX_EXCHANGE: usize = 32;

const fn value(kind: PieceKind) -> i32 {
    SEE_VALUES[kind.index()]
}

/// The static exchange value of `m` for the side to move, in centipawns.
///
/// Defined for any pseudo-legal move. A quiet move scores 0 if its destination is safe and
/// negative if it isn't. Castling scores 0. A promotion counts the promoted piece's gain over
/// the pawn.
///
/// ```
/// use voyager::board::Square;
/// use voyager::movegen::{Move, MoveFlag, see};
/// use voyager::notation::fen;
///
/// // A pawn that takes a pawn and is retaken comes out even.
/// let position = fen::parse("4k3/8/2p5/3p4/4P3/8/8/4K3 w - - 0 1")?;
/// assert_eq!(see(&position, Move::new(Square::E4, Square::D5, MoveFlag::Capture)), 0);
/// # Ok::<(), voyager::notation::fen::FenError>(())
/// ```
#[must_use]
pub fn see(position: &Position, m: Move) -> i32 {
    see_with::<Gen>(position, m)
}

/// [`see`] over the sliding-attack backend `S`.
fn see_with<S: SlidingAttacks>(position: &Position, m: Move) -> i32 {
    let flag = m.flag();
    if matches!(flag, MoveFlag::KingCastle | MoveFlag::QueenCastle) {
        return 0;
    }
    let (from, to) = (m.from(), m.to());
    let Some(mover) = position.piece_at(from) else {
        // Not pseudo-legal: there is nothing to exchange.
        return 0;
    };

    let mut gain = [0_i32; MAX_EXCHANGE];
    gain[0] = captured_kind(position, m).map_or(0, value);
    // The piece standing on `to` once the move is made, the next one to be captured.
    let mut on_square = mover.kind;
    if let Some(promotion) = flag.promotion() {
        gain[0] += value(promotion) - value(PieceKind::Pawn);
        on_square = promotion;
    }

    let mut occupancy = position.occupied() ^ Bitboard::from_square(from);
    if flag == MoveFlag::EnPassant {
        occupancy ^= Bitboard::from_square(en_passant_victim(from, to));
    }
    let diagonal = position.by_kind(PieceKind::Bishop) | position.by_kind(PieceKind::Queen);
    let orthogonal = position.by_kind(PieceKind::Rook) | position.by_kind(PieceKind::Queen);
    let mut attackers = attackers_to::<S>(position, to, occupancy) & occupancy;

    let mut side = mover.color.opposite();
    let mut depth = 0;
    while let Some((kind, square)) = least_valuable(position, attackers, side) {
        if depth + 1 == MAX_EXCHANGE {
            break;
        }
        occupancy ^= Bitboard::from_square(square);
        // The capturer leaves its line to `to`, so whatever stood behind it on that line joins.
        // Every attacker but a knight stands on such a line, a king on either kind.
        if matches!(
            kind,
            PieceKind::Pawn | PieceKind::Bishop | PieceKind::Queen | PieceKind::King
        ) {
            attackers |= S::bishop_attacks(to, occupancy) & diagonal;
        }
        if matches!(kind, PieceKind::Rook | PieceKind::Queen | PieceKind::King) {
            attackers |= S::rook_attacks(to, occupancy) & orthogonal;
        }
        attackers &= occupancy;
        // A king may capture only onto a square the other side no longer attacks.
        if kind == PieceKind::King && !(attackers & position.by_color(side.opposite())).is_empty() {
            break;
        }

        depth += 1;
        // What `side` is up if it captures here and nothing captures back.
        gain[depth] = value(on_square) - gain[depth - 1];
        on_square = kind;
        if kind == PieceKind::Pawn && PROMOTION_SQUARES.contains(to) {
            gain[depth] += value(PieceKind::Queen) - value(PieceKind::Pawn);
            on_square = PieceKind::Queen;
        }
        side = side.opposite();
    }

    // Each side captures only if that beats stopping.
    while depth > 0 {
        gain[depth - 1] = -(-gain[depth - 1]).max(gain[depth]);
        depth -= 1;
    }
    gain[0]
}

/// `side`'s least valuable piece among `attackers`, and its square.
fn least_valuable(
    position: &Position,
    attackers: Bitboard,
    side: Color,
) -> Option<(PieceKind, Square)> {
    let ours = attackers & position.by_color(side);
    PieceKind::ALL.into_iter().find_map(|kind| {
        let mut candidates = ours & position.by_kind(kind);
        candidates.pop_lsb().map(|square| (kind, square))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::POSITIONS;
    use crate::movegen::RayWalk;
    use crate::movegen::test_support::{legal_moves, legal_playout_positions, mirrored};
    use crate::notation::fen;

    /// The move written `uci` among `position`'s legal moves.
    fn find(position: &Position, uci: &str) -> Move {
        legal_moves(position)
            .into_iter()
            .find(|m| m.to_string() == uci)
            .unwrap_or_else(|| panic!("{uci} is not legal in {}", fen::serialize(position)))
    }

    /// The textbook recursive form: at each step, recompute the attackers from scratch on the
    /// ray-walk backend, take the least valuable one, and let each side stop when capturing
    /// doesn't pay. A king captures only onto a square nothing attacks any more. No
    /// incremental x-ray bookkeeping and no swap list.
    fn reference(position: &Position, m: Move) -> i32 {
        let flag = m.flag();
        if matches!(flag, MoveFlag::KingCastle | MoveFlag::QueenCastle) {
            return 0;
        }
        let (from, to) = (m.from(), m.to());
        let mover = position.piece_at(from).unwrap();
        let mut gained = captured_kind(position, m).map_or(0, value);
        let mut on_square = mover.kind;
        if let Some(promotion) = flag.promotion() {
            gained += value(promotion) - value(PieceKind::Pawn);
            on_square = promotion;
        }
        let mut occupancy = position.occupied().clear(from);
        if flag == MoveFlag::EnPassant {
            occupancy = occupancy.clear(en_passant_victim(from, to));
        }
        gained - exchange(position, to, occupancy, mover.color.opposite(), on_square)
    }

    /// What `side` gains by capturing `on_square` on `to`, at best, given `occupancy`.
    fn exchange(
        position: &Position,
        to: Square,
        occupancy: Bitboard,
        side: Color,
        on_square: PieceKind,
    ) -> i32 {
        let attackers =
            attackers_to::<RayWalk>(position, to, occupancy) & occupancy & position.by_color(side);
        let Some(kind) = PieceKind::ALL
            .into_iter()
            .find(|&k| !(attackers & position.by_kind(k)).is_empty())
        else {
            return 0;
        };
        let square = (attackers & position.by_kind(kind)).next().unwrap();
        let after = occupancy.clear(square);
        let defended = !(attackers_to::<RayWalk>(position, to, after)
            & after
            & position.by_color(side.opposite()))
        .is_empty();
        if kind == PieceKind::King && defended {
            return 0;
        }
        let (gained, now_on) = if kind == PieceKind::Pawn && PROMOTION_SQUARES.contains(to) {
            (
                value(on_square) + value(PieceKind::Queen) - value(PieceKind::Pawn),
                PieceKind::Queen,
            )
        } else {
            (value(on_square), kind)
        };
        let next = exchange(position, to, after, side.opposite(), now_on);
        (gained - next).max(0)
    }

    #[test]
    fn hand_worked_exchanges() {
        // Values: P 100, N 300, B 300, R 500, Q 900, K 20,000. g[i] is the swap list.
        let cases = [
            // Undefended rook: +500.
            ("4k3/8/8/3r4/8/5B2/8/4K3 w - - 0 1", "f3d5", 500),
            // PxP, cxd5: +100 - 100.
            ("4k3/8/2p5/3p4/4P3/8/8/4K3 w - - 0 1", "e4d5", 0),
            // NxP, cxd5: +100 - 300.
            ("4k3/8/2p5/3p4/8/4N3/8/4K3 w - - 0 1", "e3d5", -200),
            // Rook battery: Rxe5 Rxe5 Rxe5 through the vacated e2. g = [100, 400, 100] -> 100.
            // Without the x-ray it would be -400.
            ("4k3/4r3/8/4p3/8/8/4R3/4R1K1 w - - 0 1", "e2e5", 100),
            // Queen takes a pawn defended once, the bishop behind it recaptures through d4.
            // g = [100, 800, -700] -> -700 (-800 without the x-ray).
            ("4k3/8/5p2/4p3/3Q4/2B5/8/4K3 w - - 0 1", "d4e5", -700),
            // En passant takes the d5 pawn: +100, and nothing retakes on d6.
            ("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1", "e5d6", 100),
            // En passant clears d5, so the d1 rook sees d6 for the recapture.
            // g = [100, 0, 500] -> 100 (0 if the victim still blocked the file).
            ("3rk3/8/8/3pP3/8/8/8/3RK3 w - d6 0 1", "e5d6", 100),
            // axb8=Q, nothing retakes: rook 500 + queen-over-pawn 800.
            ("1r2k3/P7/8/8/8/8/8/4K3 w - - 0 1", "a7b8q", 1300),
            // axb8=Q Kxb8: g = [1300, -400] -> +400, a rook for a pawn.
            ("1rk5/P7/8/8/8/8/8/4K3 w - - 0 1", "a7b8q", 400),
            // a8=Q Kxa8 (the b7 king guards a8): g = [800, 100] -> -100, the pawn is lost.
            ("8/Pk6/8/8/8/8/8/4K3 w - - 0 1", "a7a8q", -100),
            // King takes an undefended pawn.
            ("4k3/8/8/8/8/8/3p4/4K3 w - - 0 1", "e1d2", 100),
            // Qxe7 Kxe7: nothing else covers e7, so the king retakes. g = [100, 800] -> -800.
            ("4k3/4p3/8/8/8/8/8/4QK2 w - - 0 1", "e1e7", -800),
            // Qxe7: the king can't retake because the b4 bishop still covers e7.
            ("4k3/4p3/8/8/1B6/8/8/4QK2 w - - 0 1", "e1e7", 100),
            // A quiet knight move onto a pawn-covered square: dxe5 wins it.
            ("4k3/8/3p4/8/8/5N2/8/4K3 w - - 0 1", "f3e5", -300),
            // Rf2 is safe: the f1 king covers it, so the g3 king can't take, and the h4 queen
            // stands behind that king. Found by the reference differential: without the king
            // rule, the swap list played Kxf2 Kxf2 Qxf2 and called it -500.
            (
                "6r1/8/Np1Pp3/p1pbp3/P1P1P2q/1PQ2Bk1/3bR3/5K2 w - - 0 51",
                "e2f2",
                0,
            ),
            // Qxb8 Rxb8 axb8=Q: the recapturing pawn promotes. g = [300, 600, 700] -> +300;
            // without the promotion it would be -100.
            ("rn5k/P7/8/8/8/8/8/1Q4K1 w - - 0 1", "b1b8", 300),
            // Black's en passant clears d4, so the d8 rook sees d3: g = [100, 0, 500] -> 100.
            ("3rk3/8/8/8/3Pp3/8/8/3RK3 b - d3 0 1", "e4d3", 100),
            // Black promotes on the first rank, axb1=Q Kxb1: g = [1300, -400] -> +400.
            ("4k3/8/8/8/8/8/p7/1RK5 b - - 0 1", "a2b1q", 400),
            // Castling exchanges nothing.
            ("4k3/8/8/8/8/8/8/4K2R w K - 0 1", "e1g1", 0),
        ];
        for (record, uci, expected) in cases {
            let position = fen::parse(record).unwrap();
            let m = find(&position, uci);
            assert_eq!(see(&position, m), expected, "{record} {uci}");
            assert_eq!(
                reference(&position, m),
                expected,
                "reference: {record} {uci}"
            );
        }
    }

    #[test]
    fn a_pseudo_legal_king_move_onto_a_defended_square_loses_the_king() {
        // Kxd2 is pseudo-legal but illegal: the c3 pawn covers d2. SEE doesn't check the
        // first move, so the pawn takes the king.
        let position = fen::parse("4k3/8/8/8/8/2p5/3p4/4K3 w - - 0 1").unwrap();
        let king_takes = Move::new(Square::E1, Square::D2, MoveFlag::Capture);
        assert_eq!(
            see(&position, king_takes),
            100 - SEE_VALUES[PieceKind::King.index()]
        );
    }

    #[test]
    fn swap_list_agrees_with_the_recursive_reference_and_its_bounds() {
        let positions = legal_playout_positions(&POSITIONS, 2, 30, 0x5EE_5EE);
        let mut captures = 0;
        for position in &positions {
            let mirror = position.mirror();
            for m in legal_moves(position) {
                let value_of_move = see(position, m);
                let label = format!("{} {m}", fen::serialize(position));
                assert_eq!(value_of_move, reference(position, m), "{label}");
                assert_eq!(value_of_move, see(&mirror, mirrored(m)), "mirror: {label}");
                // A pawn recapturing onto the last rank promotes, which breaks the lower bound.
                if m.is_capture() && !m.is_promotion() && !PROMOTION_SQUARES.contains(m.to()) {
                    captures += 1;
                    let victim = value(captured_kind(position, m).unwrap());
                    let attacker = value(position.piece_at(m.from()).unwrap().kind);
                    assert!(
                        (victim - attacker..=victim).contains(&value_of_move),
                        "bounds: {label} = {value_of_move}"
                    );
                }
            }
        }
        assert!(captures > 10_000, "only {captures} captures checked");
    }
}
