//! Make and unmake, and the linear per-ply [`Undo`] token.
//!
//! D-9 settles the shape: one mutated [`Position`], with the irreversible state carried in a
//! token the recursion holds on its own stack frame. There is no `Vec<StateInfo>` and no frame
//! array — "the recursion's own stack frame *is* the stack" — so nothing here allocates and
//! nothing is shared between threads (D-24).
//!
//! # Why this lives in `movegen` and not in `board`
//!
//! [`Move`] is a `movegen` type (D-13) and INVARIANT 3 forbids `board` from depending on
//! `movegen`, so `Position::make_move` cannot be written. The project has already resolved
//! this exact question once — `is_pseudo_legal` is a free function
//! `movegen::is_pseudo_legal(&Position, Move)` for the same reason — and D-5 independently
//! describes make/unmake reaching into the position from outside `board::position`, through
//! the `pub(crate)` mutators, which is what these functions do.
//!
//! D-11's note that "make/unmake does not wait on the attack generator" is a statement about
//! **build order**, and it still holds: nothing here calls `movegen::attacks`, and the
//! en-passant hashing rule is decided by the pawn-shift test in `board::position`.
//!
//! # The ordering rule
//!
//! INVARIANT 9 makes the key's en-passant contribution a function of the target, the side to
//! move *and* the board. So both functions obey one discipline — the en-passant square is
//! cleared first and set last, around every board or side-to-move change:
//!
//! ```text
//! make:    clear ep -> move pieces -> update castling -> flip stm -> set ep
//! unmake:  clear ep -> flip stm -> restore castling -> restore pieces -> set ep
//! ```
//!
//! Because every step is an XOR toggle and the sequences are exact mirrors, unmake rebuilds
//! all three keys on its own. That is what makes [`Undo`]'s copies of them useful as an
//! **oracle** rather than as a restore path: `unmake_move` asserts its reconstruction against
//! them, which turns "the inverse bugs make/unmake invites are silent" (D-9) into a loud
//! failure at the first mismatched ply.

use crate::board::castling::UPDATE_MASK;
use crate::board::{
    CastlingRights, Color, File, Key, MaterialKey, PawnKey, Piece, PieceKind, Position, Rank,
    Square,
};

use super::{Move, MoveFlag};

/// The rook's origin and destination files when castling, as indices into `File::ALL`.
///
/// D-3 excluded Chess960, so these are constants. The king's own move is spelled e1→g1 or
/// e1→c1 (D-13, INVARIANT 34); the rook's move is the half of castling the move encoding does
/// not carry, which is why it has to be reconstructed from the flag here.
const KING_SIDE_ROOK: (u8, u8) = (7, 5);
/// The queen-side equivalent.
const QUEEN_SIDE_ROOK: (u8, u8) = (0, 3);

/// What `unmake_move` needs and cannot recompute.
///
/// Derives **neither `Clone` nor `Copy`**, which is what makes unmaking twice with one token a
/// compile error rather than a silent corruption:
///
/// ```compile_fail
/// use voyager::board::Position;
/// use voyager::movegen::{Move, MoveFlag, make_move, unmake_move};
/// use voyager::board::Square;
///
/// let mut position = Position::startpos();
/// let m = Move::new(Square::E2, Square::E4, MoveFlag::DoublePawnPush);
/// let undo = make_move(&mut position, m);
/// unmake_move(&mut position, m, undo);
/// unmake_move(&mut position, m, undo); // `undo` was moved
/// ```
///
/// D-9 and rec 1.3 also claim that *dropping* a token without applying it is unrepresentable.
/// It is not — Rust has no linear types, and once bound to a variable an `Undo` can be dropped
/// like anything else. What is enforceable is `#[must_use]` on [`make_move`], which catches
/// ignoring the return value at the call site. That is half the claim, and this comment is
/// here so the other half is not mistaken for a guarantee.
#[derive(Debug)]
pub struct Undo {
    /// The castling rights before the move.
    castling: CastlingRights,
    /// The en-passant target before the move.
    en_passant: Option<Square>,
    /// The halfmove clock before the move.
    halfmove_clock: u16,
    /// The main key before the move.
    key: Key,
    /// The pawn key before the move.
    pawn_key: PawnKey,
    /// The material key before the move.
    material_key: MaterialKey,
    /// The piece the move took off the board, if any.
    captured: Option<Piece>,
}

// rec 3.4: the per-ply cost of the recursion is a number worth pinning rather than estimating.
const _: () = assert!(size_of::<Undo>() <= 32);

/// The square a rook stands on and moves to for `flag`, on `rank`.
fn castling_rook_squares(flag: MoveFlag, rank: Rank) -> (Square, Square) {
    let (origin, destination) = match flag {
        MoveFlag::QueenCastle => QUEEN_SIDE_ROOK,
        _ => KING_SIDE_ROOK,
    };
    (
        Square::from_coords(File::ALL[usize::from(origin)], rank),
        Square::from_coords(File::ALL[usize::from(destination)], rank),
    )
}

/// The square the captured pawn stands on for an en-passant capture.
///
/// Not the destination: the taken pawn is on the destination's file but the mover's rank.
fn en_passant_victim(from: Square, to: Square) -> Square {
    Square::from_coords(to.file(), from.rank())
}

/// Plays `m`, returning the token that takes it back.
///
/// # Preconditions
///
/// `m` must be pseudo-legal for `position`. Movegen is infallible (rec 3.1) — a `Result` here
/// would put a branch in the hottest loop in the engine to express a caller bug — so misuse is
/// a `debug_assert!` and, in release, unspecified board state rather than a panic. D-12 already
/// guarantees the caller has generated the move it is playing.
#[must_use]
pub fn make_move(position: &mut Position, m: Move) -> Undo {
    let mover = position.side_to_move();
    let (from, to, flag) = (m.from(), m.to(), m.flag());

    let castling = position.castling();
    let en_passant = position.en_passant();
    let halfmove_clock = position.halfmove_clock();
    let key = position.key();
    let pawn_key = position.pawn_key();
    let material_key = position.material_key();

    let piece = position.piece_at(from);
    debug_assert!(
        piece.is_some_and(|piece| piece.color == mover),
        "make_move requires a pseudo-legal move: no {mover:?} piece on {from:?}"
    );
    let Some(piece) = piece else {
        return Undo {
            castling,
            en_passant,
            halfmove_clock,
            key,
            pawn_key,
            material_key,
            captured: None,
        };
    };

    // Cleared first, so every board and side-to-move change below happens with no en-passant
    // contribution in the key. See the module docs.
    position.set_en_passant(None);

    let captured = if flag.is_capture() {
        let victim_square = if flag == MoveFlag::EnPassant {
            en_passant_victim(from, to)
        } else {
            to
        };
        position.remove(victim_square)
    } else {
        None
    };
    debug_assert_eq!(
        captured.is_some(),
        flag.is_capture(),
        "a capture flag with nothing to capture on {to:?}"
    );

    position.remove(from);
    position.put(
        to,
        match flag.promotion() {
            Some(kind) => Piece::new(mover, kind),
            None => piece,
        },
    );

    if matches!(flag, MoveFlag::KingCastle | MoveFlag::QueenCastle) {
        let (rook_from, rook_to) = castling_rook_squares(flag, from.rank());
        if let Some(rook) = position.remove(rook_from) {
            position.put(rook_to, rook);
        }
    }

    // One AND covering king moves, rook moves and rook captures — `from` catches the first two,
    // `to` the third. See `board::castling`.
    position.set_castling(
        castling & UPDATE_MASK[usize::from(from.index())] & UPDATE_MASK[usize::from(to.index())],
    );

    let reset = piece.kind == PieceKind::Pawn || flag.is_capture();
    position.set_clocks(
        if reset { 0 } else { halfmove_clock + 1 },
        position.fullmove_number() + u16::from(mover == Color::Black),
    );

    position.set_side_to_move(mover.opposite());

    // Set last, so it is hashed against the board and side to move it actually belongs to.
    if flag == MoveFlag::DoublePawnPush {
        position.set_en_passant(Some(Square::from_u6(u8::midpoint(
            from.index(),
            to.index(),
        ))));
    }

    #[cfg(debug_assertions)]
    position.assert_consistent();

    Undo {
        castling,
        en_passant,
        halfmove_clock,
        key,
        pawn_key,
        material_key,
        captured,
    }
}

/// Takes `m` back, consuming the token [`make_move`] returned for it.
///
/// # Preconditions
///
/// `m` and `undo` must be the move and token of the position's most recent [`make_move`]. The
/// token being neither `Copy` nor `Clone` is what makes reusing one impossible; pairing it with
/// the wrong move is a caller bug, caught by the key assertions below in debug builds.
#[allow(
    clippy::needless_pass_by_value,
    reason = "consuming the token is the point: D-9 forbids `Undo` being `Copy`"
)]
pub fn unmake_move(position: &mut Position, m: Move, undo: Undo) {
    let (from, to, flag) = (m.from(), m.to(), m.flag());

    // The mirror of make's sequence, so every XOR cancels. Cleared first, set last.
    position.set_en_passant(None);

    let mover = position.side_to_move().opposite();
    position.set_side_to_move(mover);
    position.set_castling(undo.castling);

    if matches!(flag, MoveFlag::KingCastle | MoveFlag::QueenCastle) {
        let (rook_from, rook_to) = castling_rook_squares(flag, from.rank());
        if let Some(rook) = position.remove(rook_to) {
            position.put(rook_from, rook);
        }
    }

    let placed = position.piece_at(to);
    debug_assert!(
        placed.is_some_and(|piece| piece.color == mover),
        "unmake_move: no {mover:?} piece on {to:?}"
    );
    position.remove(to);
    if let Some(placed) = placed {
        position.put(
            from,
            if flag.is_promotion() {
                Piece::new(mover, PieceKind::Pawn)
            } else {
                placed
            },
        );
    }

    if let Some(captured) = undo.captured {
        let victim_square = if flag == MoveFlag::EnPassant {
            en_passant_victim(from, to)
        } else {
            to
        };
        position.put(victim_square, captured);
    }

    position.set_clocks(
        undo.halfmove_clock,
        position.fullmove_number() - u16::from(mover == Color::Black),
    );
    position.set_en_passant(undo.en_passant);

    // The token's copies of the keys are an oracle, not a restore path: the toggle sequence
    // above already rebuilt them, and comparing the two is a direct test of the inverse at
    // every single ply of every perft that ever runs in a debug build.
    debug_assert_eq!(position.key(), undo.key, "the main key did not invert");
    debug_assert_eq!(
        position.pawn_key(),
        undo.pawn_key,
        "the pawn key did not invert"
    );
    debug_assert_eq!(
        position.material_key(),
        undo.material_key,
        "the material key did not invert"
    );

    #[cfg(debug_assertions)]
    position.assert_consistent();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Bitboard, Rank};
    use crate::movegen::{Magic, SlidingAttacks, king_attacks, knight_attacks, pawn_attacks};
    use crate::notation::fen;

    /// Kiwipete, which has every castling right, a capture for the knight and a free double
    /// push all at once — the reason it is the standard perft position.
    const KIWIPETE: &str = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";
    /// The same board with Black to move, for the black-side castlings.
    const KIWIPETE_BLACK: &str =
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R b KQkq - 0 1";
    /// White to move with a live en-passant capture on f6.
    const EN_PASSANT: &str = "rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3";
    /// A pawn one square from promoting, with and without something to take.
    const PROMOTION: &str = "4k3/P7/8/8/8/8/8/4K3 w - - 0 1";
    /// The same, with a knight on b8 to promote into.
    const PROMOTION_CAPTURE: &str = "1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1";

    fn parse(record: &str) -> Position {
        fen::parse(record).expect("a valid record")
    }

    /// Plays `m`, takes it back, and asserts nothing moved — every field, both keys, both
    /// clocks, the counts, all of it, because `Position` derives `PartialEq` over all of them.
    fn assert_round_trips(record: &str, m: Move) {
        let mut position = parse(record);
        let before = position.clone(); // CLONE-OK: rec 3.6 — `#[cfg(test)]` scaffolding, never the hot path
        let undo = make_move(&mut position, m);
        assert_ne!(position, before, "{m} did not change anything");
        unmake_move(&mut position, m, undo);
        assert_eq!(position, before, "{m} did not invert");
    }

    #[test]
    fn every_move_type_round_trips() {
        let cases: &[(&str, Square, Square, MoveFlag)] = &[
            (KIWIPETE, Square::A2, Square::A3, MoveFlag::Quiet),
            (KIWIPETE, Square::E5, Square::G6, MoveFlag::Capture),
            (KIWIPETE, Square::A2, Square::A4, MoveFlag::DoublePawnPush),
            (KIWIPETE, Square::E1, Square::G1, MoveFlag::KingCastle),
            (KIWIPETE, Square::E1, Square::C1, MoveFlag::QueenCastle),
            (KIWIPETE_BLACK, Square::E8, Square::G8, MoveFlag::KingCastle),
            (
                KIWIPETE_BLACK,
                Square::E8,
                Square::C8,
                MoveFlag::QueenCastle,
            ),
            (EN_PASSANT, Square::E5, Square::F6, MoveFlag::EnPassant),
            (PROMOTION, Square::A7, Square::A8, MoveFlag::KnightPromotion),
            (PROMOTION, Square::A7, Square::A8, MoveFlag::BishopPromotion),
            (PROMOTION, Square::A7, Square::A8, MoveFlag::RookPromotion),
            (PROMOTION, Square::A7, Square::A8, MoveFlag::QueenPromotion),
            (
                PROMOTION_CAPTURE,
                Square::A7,
                Square::B8,
                MoveFlag::KnightPromotionCapture,
            ),
            (
                PROMOTION_CAPTURE,
                Square::A7,
                Square::B8,
                MoveFlag::BishopPromotionCapture,
            ),
            (
                PROMOTION_CAPTURE,
                Square::A7,
                Square::B8,
                MoveFlag::RookPromotionCapture,
            ),
            (
                PROMOTION_CAPTURE,
                Square::A7,
                Square::B8,
                MoveFlag::QueenPromotionCapture,
            ),
        ];

        for &(record, from, to, flag) in cases {
            assert_round_trips(record, Move::new(from, to, flag));
        }
    }

    #[test]
    fn castling_moves_the_rook_and_clears_both_rights() {
        let mut position = parse(KIWIPETE);
        let m = Move::new(Square::E1, Square::G1, MoveFlag::KingCastle);
        let undo = make_move(&mut position, m);

        assert_eq!(
            position.piece_at(Square::G1).map(|p| p.kind),
            Some(PieceKind::King)
        );
        assert_eq!(
            position.piece_at(Square::F1).map(|p| p.kind),
            Some(PieceKind::Rook)
        );
        assert!(position.piece_at(Square::E1).is_none());
        assert!(position.piece_at(Square::H1).is_none());
        assert!(!position.castling().contains(CastlingRights::WHITE_KING));
        assert!(!position.castling().contains(CastlingRights::WHITE_QUEEN));
        assert!(position.castling().contains(CastlingRights::BLACK_KING));

        unmake_move(&mut position, m, undo);
        assert_eq!(position, parse(KIWIPETE));
    }

    #[test]
    fn a_rook_capture_clears_the_owners_castling_right() {
        // The case a branch-per-rule implementation forgets: Black's bishop takes on h1, and
        // it is White that loses a right.
        let record = "r3k2r/8/8/8/8/8/8/R3K2b b KQkq - 0 1";
        let mut position = fen::parse_with(
            record,
            fen::Options {
                stage_b: false,
                ..fen::Options::default()
            },
        )
        .expect("a syntactically valid record");
        let before = position.clone(); // CLONE-OK: rec 3.6 — `#[cfg(test)]` scaffolding, never the hot path

        let m = Move::new(Square::H1, Square::A8, MoveFlag::Capture);
        let undo = make_move(&mut position, m);
        assert!(!position.castling().contains(CastlingRights::BLACK_QUEEN));
        assert!(position.castling().contains(CastlingRights::BLACK_KING));

        unmake_move(&mut position, m, undo);
        assert_eq!(position, before);
    }

    #[test]
    fn a_double_push_sets_the_target_and_hashes_it_only_when_it_is_takeable() {
        // INVARIANT 9, reached through make/unmake rather than through the parser. The target
        // is recorded either way (`docs/fen.md` §5.3 classic); only the key distinguishes.
        let takeable = "rnbqkbnr/pppppppp/8/8/4p3/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        let quiet = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        let push = Move::new(Square::D2, Square::D4, MoveFlag::DoublePawnPush);

        for (record, hashed) in [(takeable, true), (quiet, false)] {
            let mut position = fen::parse_with(
                record,
                fen::Options {
                    stage_b: false,
                    ..fen::Options::default()
                },
            )
            .expect("a syntactically valid record");
            let undo = make_move(&mut position, push);
            assert_eq!(position.en_passant(), Some(Square::D3), "{record}");

            // The same position reached with no target recorded at all.
            let mut without = position.clone(); // CLONE-OK: rec 3.6 — `#[cfg(test)]` scaffolding, never the hot path
            without.set_en_passant(None);
            assert_eq!(position.key() != without.key(), hashed, "{record}");

            unmake_move(&mut position, push, undo);
        }
    }

    #[test]
    fn a_promotion_moves_the_material_counts_and_the_phase() {
        let mut position = parse(PROMOTION_CAPTURE);
        let before_phase = position.phase();
        assert_eq!(position.count(Color::White, PieceKind::Pawn), 1);
        assert_eq!(position.count(Color::Black, PieceKind::Knight), 1);

        let m = Move::new(Square::A7, Square::B8, MoveFlag::QueenPromotionCapture);
        let undo = make_move(&mut position, m);

        assert_eq!(position.count(Color::White, PieceKind::Pawn), 0);
        assert_eq!(position.count(Color::White, PieceKind::Queen), 1);
        assert_eq!(position.count(Color::Black, PieceKind::Knight), 0);
        // A knight (1) left and a queen (4) arrived.
        assert_eq!(position.phase(), before_phase - 1 + 4);

        unmake_move(&mut position, m, undo);
        assert_eq!(position, parse(PROMOTION_CAPTURE));
        assert_eq!(position.phase(), before_phase);
    }

    #[test]
    fn the_clocks_advance_and_reset_the_way_the_rules_say() {
        let mut position = Position::startpos();
        assert_eq!(position.fullmove_number(), 1);

        // A knight move: the halfmove clock ticks, the fullmove number does not.
        let white = Move::new(Square::G1, Square::F3, MoveFlag::Quiet);
        let undo_white = make_move(&mut position, white);
        assert_eq!(position.halfmove_clock(), 1);
        assert_eq!(position.fullmove_number(), 1);

        // Black replies with a knight move: now the fullmove number advances.
        let black = Move::new(Square::G8, Square::F6, MoveFlag::Quiet);
        let undo_black = make_move(&mut position, black);
        assert_eq!(position.halfmove_clock(), 2);
        assert_eq!(position.fullmove_number(), 2);

        // A pawn move resets the halfmove clock.
        let pawn = Move::new(Square::E2, Square::E3, MoveFlag::Quiet);
        let undo_pawn = make_move(&mut position, pawn);
        assert_eq!(position.halfmove_clock(), 0);

        unmake_move(&mut position, pawn, undo_pawn);
        unmake_move(&mut position, black, undo_black);
        unmake_move(&mut position, white, undo_white);
        assert_eq!(position, Position::startpos());
    }

    /// D-11 asks for this by name: "A test asserts it agrees with the pawn attacks once those
    /// land."
    ///
    /// The predicate itself is private to `board::position`, so it is tested through the only
    /// thing that observes it — whether recording an en-passant target changes the key.
    #[test]
    fn the_pawn_shift_test_agrees_with_pawn_attacks() {
        for us in Color::ALL {
            // White captures onto rank 6, Black onto rank 3; the double-pushed pawn sits on
            // the target's file one rank nearer the capturer.
            let (target_rank, pawn_rank): (u8, usize) = match us {
                Color::White => (5, 4),
                Color::Black => (2, 3),
            };

            for target in Square::ALL
                .into_iter()
                .filter(|s| s.rank().index() == target_rank)
            {
                let victim = Square::from_coords(target.file(), Rank::ALL[pawn_rank]);

                for origin in Square::ALL {
                    if origin == victim || origin == target {
                        continue;
                    }
                    // A pawn cannot stand on a back rank, and the board must stay one a
                    // position could hold.
                    if matches!(origin.rank().index(), 0 | 7) {
                        continue;
                    }

                    let mut position = Position::empty();
                    position.put(Square::E1, Piece::new(Color::White, PieceKind::King));
                    position.put(Square::E8, Piece::new(Color::Black, PieceKind::King));
                    position.put(victim, Piece::new(us.opposite(), PieceKind::Pawn));
                    position.put(origin, Piece::new(us, PieceKind::Pawn));
                    position.set_side_to_move(us);

                    let without = position.key();
                    position.set_en_passant(Some(target));
                    let hashed = position.key() != without;

                    assert_eq!(
                        hashed,
                        pawn_attacks(us, origin).contains(target),
                        "{us:?} pawn on {origin:?}, target {target:?}"
                    );
                }
            }
        }
    }

    // ---------------------------------------------------------------------------------------
    // The randomized playout. `movegen::generate` does not exist until S1.8, so the driver
    // below is a `#[cfg(test)]` shim that emits pseudo-legal candidates. That is deliberate and
    // sufficient: this test proves the **inverse** right, not the rules — S1.8's perft is what
    // proves the rules — and an inverse does not care whether the move left a king en prise.
    // Castling is omitted here and covered exhaustively by the table above.
    // ---------------------------------------------------------------------------------------

    /// One step of the same xorshift the engine's tables use, so the playouts are reproducible
    /// without a `rand` dependency.
    fn xorshift(state: u64) -> u64 {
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

    fn pseudo_legal_moves(position: &Position) -> Vec<Move> {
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
                PieceKind::Bishop => Magic::bishop_attacks(from, occupied),
                PieceKind::Rook => Magic::rook_attacks(from, occupied),
                PieceKind::Queen => Magic::queen_attacks(from, occupied),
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

        moves
    }

    /// Plays a random line, then unwinds it, asserting equality at every ply on the way back.
    fn playout(seed: u64, depth: usize) {
        let mut state = seed;
        let mut position = Position::startpos();
        let mut played: Vec<(Move, Undo)> = Vec::with_capacity(depth);
        let mut snapshots: Vec<Position> = Vec::with_capacity(depth);

        for _ in 0..depth {
            let moves = pseudo_legal_moves(&position);
            if moves.is_empty() {
                break;
            }
            state = xorshift(state);
            let chosen = moves[usize::try_from(state % moves.len() as u64).unwrap_or(0)];
            snapshots.push(position.clone()); // CLONE-OK: rec 3.6 — test scaffolding
            played.push((chosen, make_move(&mut position, chosen)));
        }

        while let Some((m, undo)) = played.pop() {
            unmake_move(&mut position, m, undo);
            let expected = snapshots.pop().expect("one snapshot per ply");
            assert_eq!(position, expected, "unwinding {m}");
        }
    }

    #[test]
    fn deterministic_playouts_round_trip() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..PLAYOUTS {
            seed = xorshift(seed);
            playout(seed, PLAYOUT_DEPTH);
        }
    }

    /// How many lines the playout test walks.
    const PLAYOUTS: usize = 10_000;
    /// How deep each one goes.
    const PLAYOUT_DEPTH: usize = 20;
}
