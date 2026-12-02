//! Bulk pseudo-legal move generation (D-12, D-14, D-15).
//!
//! # The pseudo-legal contract
//!
//! [`generate`] writes every move that obeys the pieces' movement rules, with the king's
//! safety left unchecked — D-12 verifies each move lazily with [`is_legal`](super::is_legal)
//! as it is used, so moves a cutoff never reaches are never verified. Precisely:
//!
//! - A move never captures one of the mover's own pieces, and never the enemy king. In a
//!   legal position the enemy king is never capturable anyway; leaving it out of the target
//!   set costs one `AND` per node and means `make_move` can never be handed a king capture,
//!   even from a hand-built board where the side to move could take one.
//! - A pawn reaching the last rank produces four moves, one per promotion piece.
//! - En passant is generated whenever a pawn of the side to move attacks the target square.
//!   The target is stored after every double push whether or not it is capturable
//!   (`docs/fen.md` §5.3), so this test *is* "a pseudo-legal en-passant capture exists" — the
//!   predicate INVARIANT 9 hashes the target under, and a test locks the two together.
//! - Castling is generated when the right is held and every square between king and rook is
//!   empty. The king and rook are on their home squares by FEN rule S5 and `UPDATE_MASK`. That
//!   the king is not in check and does not cross or land on an attacked square is a legality
//!   question, answered by `is_legal`.
//! - The two reserved flag codes are never produced.
//!
//! This contract is also [`is_pseudo_legal`](super::is_pseudo_legal)'s specification: a move
//! is pseudo-legal exactly when this function generates it. Its tests check that over all
//! 65,536 move encodings, so changing either function means changing the other.
//!
//! # Shape
//!
//! Every piece's target set is split into captures and quiet moves, emitted in that order,
//! with the flag decided by which half a move came from rather than by a per-move test. Those
//! are the primitive generation functions D-14's staged generation is built from:
//! [`generate_tacticals`] and [`generate_quiets`] are [`generate`]'s output split in two, each
//! part in its original order, because generation order breaks ordering ties. The same
//! functions narrowed to the check mask are [`evasions`](super::evasions) (D-20), which is why
//! `pawn_moves` takes a mask that bulk generation passes as `Bitboard::FULL`. Pawns are generated
//! setwise, a whole rank of them per shift, through D-8's named helpers; the colour is chosen
//! once, at compile time, by a zero-sized [`PawnGeometry`] implementation per side, in the
//! same statically dispatched style as D-7's sliding-attack backends.
//!
//! Generation is generic over that backend too (D-7): [`generate`] is the shipped `Magic`
//! path, and `generate_with::<RayWalk>` is the one D-40's authoritative perft runs, so no
//! magic table participates in it.

use crate::board::shift::{north, north_east, north_west, south, south_east, south_west};
use crate::board::{Bitboard, CastlingRights, Color, PieceKind, Position, Square};

use super::{
    Gen, Move, MoveFlag, MoveList, SlidingAttacks, king_attacks, knight_attacks, pawn_attacks,
};

/// Writes every pseudo-legal move for the side to move into `list`, replacing what was there.
///
/// Pseudo-legal means the move may leave the mover's own king in check, and castling may pass
/// through an attacked square; the module documentation states the contract exactly. Filter
/// each move through [`is_legal`](super::is_legal) before playing it (D-12).
///
/// ```
/// use voyager::board::Position;
/// use voyager::movegen::{MoveList, generate};
///
/// let mut list = MoveList::new();
/// generate(&Position::startpos(), &mut list);
/// assert_eq!(list.len(), 20);
/// ```
pub fn generate(position: &Position, list: &mut MoveList) {
    generate_with::<Gen>(position, list);
}

/// [`generate`] over a chosen sliding-attack backend (D-7).
pub(crate) fn generate_with<S: SlidingAttacks>(position: &Position, list: &mut MoveList) {
    list.clear();
    let us = position.side_to_move();
    let occupied = position.occupied();
    let empty = !occupied;
    let capturable = position.by_color(us.opposite()) - position.by_kind(PieceKind::King);
    // No mask: every target is allowed. `FULL & x` is `x`, so the output is the unmasked one.
    let mask = Bitboard::FULL;
    match us {
        Color::White => pawn_moves::<WhitePawns>(position, us, empty, capturable, mask, list),
        Color::Black => pawn_moves::<BlackPawns>(position, us, empty, capturable, mask, list),
    }
    piece_set_moves::<S>(position, us, capturable, empty, list);
    castling_moves(position, us, occupied, list);
}

/// Writes the pseudo-legal **tactical** moves into `list`, replacing what was there: every
/// capture, en passant included, and every promotion, quiet or capturing. They come out in the
/// order [`generate`] makes them, so this list is [`generate`]'s output filtered to tactical
/// moves, and an ordering that breaks ties by generation order sees the same ties. Quiescence
/// generates only these (D-20).
pub(crate) fn generate_tacticals(position: &Position, list: &mut MoveList) {
    generate_tacticals_with::<Gen>(position, list);
}

/// [`generate_tacticals`] over a chosen sliding-attack backend (D-7). Each generator emits its
/// tactical moves before its quiet ones, or keeps them on separate target sets, so dropping the
/// quiet ones leaves the order of the rest untouched.
fn generate_tacticals_with<S: SlidingAttacks>(position: &Position, list: &mut MoveList) {
    list.clear();
    let us = position.side_to_move();
    let empty = !position.occupied();
    let capturable = position.by_color(us.opposite()) - position.by_kind(PieceKind::King);
    let mask = Bitboard::FULL;
    match us {
        Color::White => pawn_tacticals::<WhitePawns>(position, us, empty, capturable, mask, list),
        Color::Black => pawn_tacticals::<BlackPawns>(position, us, empty, capturable, mask, list),
    }
    piece_set_moves::<S>(position, us, capturable, Bitboard::EMPTY, list);
}

/// Appends the pseudo-legal **quiet** moves to `list`, after what is there: neither a capture nor
/// a promotion, castling included. They come out in the order [`generate`] makes them, so they
/// are [`generate`]'s output filtered to quiet moves, the complement of [`generate_tacticals`].
/// The main search generates them only once its picker reaches them (D-14).
pub(crate) fn generate_quiets(position: &Position, list: &mut MoveList) {
    generate_quiets_with::<Gen>(position, list);
}

/// [`generate_quiets`] over a chosen sliding-attack backend (D-7).
fn generate_quiets_with<S: SlidingAttacks>(position: &Position, list: &mut MoveList) {
    let us = position.side_to_move();
    let occupied = position.occupied();
    let empty = !occupied;
    let mask = Bitboard::FULL;
    match us {
        Color::White => pawn_quiets::<WhitePawns>(position, us, empty, mask, list),
        Color::Black => pawn_quiets::<BlackPawns>(position, us, empty, mask, list),
    }
    piece_set_moves::<S>(position, us, Bitboard::EMPTY, empty, list);
    castling_moves(position, us, occupied, list);
}

/// Every knight, bishop, rook, queen and king move for `us` onto `capturable` (as captures) or
/// `empty` (as quiet moves), piece kind by kind, each piece's captures before its quiet moves.
fn piece_set_moves<S: SlidingAttacks>(
    position: &Position,
    us: Color,
    capturable: Bitboard,
    empty: Bitboard,
    list: &mut MoveList,
) {
    let occupied = position.occupied();
    for from in position.pieces(us, PieceKind::Knight) {
        piece_moves(from, knight_attacks(from), capturable, empty, list);
    }
    for from in position.pieces(us, PieceKind::Bishop) {
        piece_moves(
            from,
            S::bishop_attacks(from, occupied),
            capturable,
            empty,
            list,
        );
    }
    for from in position.pieces(us, PieceKind::Rook) {
        piece_moves(
            from,
            S::rook_attacks(from, occupied),
            capturable,
            empty,
            list,
        );
    }
    for from in position.pieces(us, PieceKind::Queen) {
        piece_moves(
            from,
            S::queen_attacks(from, occupied),
            capturable,
            empty,
            list,
        );
    }
    for from in position.pieces(us, PieceKind::King) {
        piece_moves(from, king_attacks(from), capturable, empty, list);
    }
}

/// One piece's moves: its captures, then its quiet moves.
///
/// The evasion generator passes `capturable` and `empty` already narrowed to the check mask.
pub(super) fn piece_moves(
    from: Square,
    attacks: Bitboard,
    capturable: Bitboard,
    empty: Bitboard,
    list: &mut MoveList,
) {
    for to in attacks & capturable {
        list.push(Move::new(from, to, MoveFlag::Capture));
    }
    for to in attacks & empty {
        list.push(Move::new(from, to, MoveFlag::Quiet));
    }
}

/// Rank 1, where Black promotes.
const RANK_1: Bitboard = Bitboard::from_bits(0x0000_0000_0000_00ff);
/// Rank 3, where a White pawn lands after a single push from its starting rank.
const RANK_3: Bitboard = Bitboard::from_bits(0x0000_0000_00ff_0000);
/// Rank 6, where a Black pawn lands after a single push from its starting rank.
const RANK_6: Bitboard = Bitboard::from_bits(0x0000_ff00_0000_0000);
/// Rank 8, where White promotes.
const RANK_8: Bitboard = Bitboard::from_bits(0xff00_0000_0000_0000);

/// Which way one side's pawns move, as a set of named shifts and their exact inverses.
///
/// The inverses are what keep square arithmetic out of this module: the origins of a set of
/// pawn moves are the target set shifted back, and because a shift preserves bit order the two
/// sets can be walked in lockstep (`Bitboard_Serialization.md`'s scan-with-reset loop, twice).
/// Every direction therefore stays a named helper from `board::shift`, which is INVARIANT 7's
/// intent, even though its grep could not see an index offset.
pub(super) trait PawnGeometry {
    /// One square forward.
    fn push(pawns: Bitboard) -> Bitboard;
    /// One square back: the inverse of [`PawnGeometry::push`].
    fn unpush(targets: Bitboard) -> Bitboard;
    /// A capture toward the h-file.
    fn capture_east(pawns: Bitboard) -> Bitboard;
    /// The inverse of [`PawnGeometry::capture_east`].
    fn uncapture_east(targets: Bitboard) -> Bitboard;
    /// A capture toward the a-file.
    fn capture_west(pawns: Bitboard) -> Bitboard;
    /// The inverse of [`PawnGeometry::capture_west`].
    fn uncapture_west(targets: Bitboard) -> Bitboard;
    /// Where a single push from the starting rank lands; a double push continues from here.
    const DOUBLE_PUSH_STAGING: Bitboard;
    /// The rank this side promotes on.
    const PROMOTION_RANK: Bitboard;
}

/// White's pawns, which move toward rank 8.
pub(super) struct WhitePawns;

impl PawnGeometry for WhitePawns {
    fn push(pawns: Bitboard) -> Bitboard {
        north(pawns)
    }
    fn unpush(targets: Bitboard) -> Bitboard {
        south(targets)
    }
    fn capture_east(pawns: Bitboard) -> Bitboard {
        north_east(pawns)
    }
    fn uncapture_east(targets: Bitboard) -> Bitboard {
        south_west(targets)
    }
    fn capture_west(pawns: Bitboard) -> Bitboard {
        north_west(pawns)
    }
    fn uncapture_west(targets: Bitboard) -> Bitboard {
        south_east(targets)
    }
    const DOUBLE_PUSH_STAGING: Bitboard = RANK_3;
    const PROMOTION_RANK: Bitboard = RANK_8;
}

/// Black's pawns, which move toward rank 1.
pub(super) struct BlackPawns;

impl PawnGeometry for BlackPawns {
    fn push(pawns: Bitboard) -> Bitboard {
        south(pawns)
    }
    fn unpush(targets: Bitboard) -> Bitboard {
        north(targets)
    }
    fn capture_east(pawns: Bitboard) -> Bitboard {
        south_east(pawns)
    }
    fn uncapture_east(targets: Bitboard) -> Bitboard {
        north_west(targets)
    }
    fn capture_west(pawns: Bitboard) -> Bitboard {
        south_west(pawns)
    }
    fn uncapture_west(targets: Bitboard) -> Bitboard {
        north_east(targets)
    }
    const DOUBLE_PUSH_STAGING: Bitboard = RANK_6;
    const PROMOTION_RANK: Bitboard = RANK_1;
}

/// The four promotions, in flag-code order, for a quiet push and for a capture.
const PROMOTIONS: [MoveFlag; 4] = [
    MoveFlag::KnightPromotion,
    MoveFlag::BishopPromotion,
    MoveFlag::RookPromotion,
    MoveFlag::QueenPromotion,
];
/// The capturing promotions, in the same order.
const PROMOTION_CAPTURES: [MoveFlag; 4] = [
    MoveFlag::KnightPromotionCapture,
    MoveFlag::BishopPromotionCapture,
    MoveFlag::RookPromotionCapture,
    MoveFlag::QueenPromotionCapture,
];

/// Every pawn move for `us` that lands in `mask`: captures (promotions first), en passant,
/// then pushes ([`pawn_tacticals`], then [`pawn_quiets`]).
///
/// Bulk generation passes `Bitboard::FULL`. The evasion generator passes the check mask, so a
/// capture must take the checker and a push must block. A double push only has to land in the
/// mask: the square it crosses just has to be empty. En passant is kept when the target square
/// is in the mask or the captured pawn is. The second case is taking a pawn that has just given
/// check with its double push.
pub(super) fn pawn_moves<P: PawnGeometry>(
    position: &Position,
    us: Color,
    empty: Bitboard,
    capturable: Bitboard,
    mask: Bitboard,
    list: &mut MoveList,
) {
    pawn_tacticals::<P>(position, us, empty, capturable, mask, list);
    pawn_quiets::<P>(position, us, empty, mask, list);
}

/// The tactical half of [`pawn_moves`]: captures (promotions first), en passant, then the quiet
/// promotions.
fn pawn_tacticals<P: PawnGeometry>(
    position: &Position,
    us: Color,
    empty: Bitboard,
    capturable: Bitboard,
    mask: Bitboard,
    list: &mut MoveList,
) {
    let pawns = position.pieces(us, PieceKind::Pawn);
    let promoting = P::PROMOTION_RANK;
    let capturable = capturable & mask;
    let toward_h = P::capture_east(pawns) & capturable;
    push_promotions(
        P::uncapture_east(toward_h & promoting),
        toward_h & promoting,
        PROMOTION_CAPTURES,
        list,
    );
    push_pairs(
        P::uncapture_east(toward_h - promoting),
        toward_h - promoting,
        MoveFlag::Capture,
        list,
    );
    let toward_a = P::capture_west(pawns) & capturable;
    push_promotions(
        P::uncapture_west(toward_a & promoting),
        toward_a & promoting,
        PROMOTION_CAPTURES,
        list,
    );
    push_pairs(
        P::uncapture_west(toward_a - promoting),
        toward_a - promoting,
        MoveFlag::Capture,
        list,
    );
    if let Some(target) = position.en_passant() {
        // The captured pawn stands one square behind the target, from our side's view.
        let target_set = Bitboard::from_square(target);
        if !((target_set | P::unpush(target_set)) & mask).is_empty() {
            // The squares a pawn of ours could capture onto `target` from are the squares an
            // enemy pawn standing on `target` would attack.
            for from in pawn_attacks(us.opposite(), target) & pawns {
                list.push(Move::new(from, target, MoveFlag::EnPassant));
            }
        }
    }
    let promoting_pushes = P::push(pawns) & empty & mask & promoting;
    push_promotions(
        P::unpush(promoting_pushes),
        promoting_pushes,
        PROMOTIONS,
        list,
    );
}

/// The quiet half of [`pawn_moves`]: single pushes that don't promote, then double pushes.
fn pawn_quiets<P: PawnGeometry>(
    position: &Position,
    us: Color,
    empty: Bitboard,
    mask: Bitboard,
    list: &mut MoveList,
) {
    let pawns = position.pieces(us, PieceKind::Pawn);
    // A double push continues from every open single-push square, whether or not that square is
    // in the mask.
    let open = P::push(pawns) & empty;
    let single = (open & mask) - P::PROMOTION_RANK;
    push_pairs(P::unpush(single), single, MoveFlag::Quiet, list);
    let double = P::push(open & P::DOUBLE_PUSH_STAGING) & empty & mask;
    push_pairs(
        P::unpush(P::unpush(double)),
        double,
        MoveFlag::DoublePawnPush,
        list,
    );
}

/// One move per origin and target, walking the two equal-sized sets in lockstep.
fn push_pairs(origins: Bitboard, targets: Bitboard, flag: MoveFlag, list: &mut MoveList) {
    debug_assert_eq!(origins.count(), targets.count(), "a shift lost a square");
    for (from, to) in origins.zip(targets) {
        list.push(Move::new(from, to, flag));
    }
}

/// Four moves per origin and target, one for each promotion flag in `flags`.
fn push_promotions(
    origins: Bitboard,
    targets: Bitboard,
    flags: [MoveFlag; 4],
    list: &mut MoveList,
) {
    debug_assert_eq!(origins.count(), targets.count(), "a shift lost a square");
    for (from, to) in origins.zip(targets) {
        for flag in flags {
            list.push(Move::new(from, to, flag));
        }
    }
}

/// One side's two castlings: the right, the king's squares, and the squares that must be empty.
pub(super) struct Castling {
    /// The right that permits it.
    right: CastlingRights,
    /// The king's origin.
    from: Square,
    /// The king's destination (D-13: castling is encoded as the king's move).
    to: Square,
    /// Every square between king and rook, all of which must be empty.
    path: Bitboard,
    /// The rook's home square, for the debug assertion that rule S5 holds.
    rook: Square,
    /// The move's flag.
    flag: MoveFlag,
}

impl Castling {
    /// The move this castling is, as generation emits it.
    pub(super) const fn as_move(&self) -> Move {
        Move::new(self.from, self.to, self.flag)
    }
}

/// The union of two sets, in a form a `const` initializer accepts.
const fn union(a: Bitboard, b: Bitboard) -> Bitboard {
    Bitboard::from_bits(a.bits() | b.bits())
}

/// The squares named, as a set.
const fn squares(list: &[Square]) -> Bitboard {
    let mut set = Bitboard::EMPTY;
    let mut index = 0;
    while index < list.len() {
        set = union(set, Bitboard::from_square(list[index]));
        index += 1;
    }
    set
}

/// White's castlings, king side first.
const WHITE_CASTLING: [Castling; 2] = [
    Castling {
        right: CastlingRights::WHITE_KING,
        from: Square::E1,
        to: Square::G1,
        path: squares(&[Square::F1, Square::G1]),
        rook: Square::H1,
        flag: MoveFlag::KingCastle,
    },
    Castling {
        right: CastlingRights::WHITE_QUEEN,
        from: Square::E1,
        to: Square::C1,
        path: squares(&[Square::B1, Square::C1, Square::D1]),
        rook: Square::A1,
        flag: MoveFlag::QueenCastle,
    },
];
/// Black's castlings, king side first.
const BLACK_CASTLING: [Castling; 2] = [
    Castling {
        right: CastlingRights::BLACK_KING,
        from: Square::E8,
        to: Square::G8,
        path: squares(&[Square::F8, Square::G8]),
        rook: Square::H8,
        flag: MoveFlag::KingCastle,
    },
    Castling {
        right: CastlingRights::BLACK_QUEEN,
        from: Square::E8,
        to: Square::C8,
        path: squares(&[Square::B8, Square::C8, Square::D8]),
        rook: Square::A8,
        flag: MoveFlag::QueenCastle,
    },
];

/// The castlings whose right is held and whose path is clear, for `us`.
///
/// Generation emits exactly these, and `is_pseudo_legal` accepts a castling move exactly when
/// it is one of them: one table answers both questions.
pub(super) fn available_castlings(
    position: &Position,
    us: Color,
    occupied: Bitboard,
) -> impl Iterator<Item = &'static Castling> {
    let rights = position.castling();
    let options = match us {
        Color::White => &WHITE_CASTLING,
        Color::Black => &BLACK_CASTLING,
    };
    options.iter().filter(move |castling| {
        let available = rights.contains(castling.right) && (occupied & castling.path).is_empty();
        debug_assert!(
            !available
                || (position.pieces(us, PieceKind::King).contains(castling.from)
                    && position.pieces(us, PieceKind::Rook).contains(castling.rook)),
            "a castling right is held without its king and rook at home (rule S5)"
        );
        available
    })
}

/// The castlings whose right is held and whose path is clear.
fn castling_moves(position: &Position, us: Color, occupied: Bitboard, list: &mut MoveList) {
    for castling in available_castlings(position, us, occupied) {
        list.push(castling.as_move());
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::board::Piece;
    use crate::movegen::test_support::{legal_playout_positions, pseudo_legal_moves, xorshift};
    use crate::movegen::{Magic, RayWalk, make_move};
    use crate::notation::fen;

    fn parse(record: &str) -> Position {
        fen::parse(record).unwrap_or_else(|e| panic!("{record}: {e}"))
    }

    fn generated(position: &Position) -> Vec<Move> {
        let mut list = MoveList::new();
        generate(position, &mut list);
        list.as_slice().to_vec()
    }

    fn as_set(moves: &[Move]) -> BTreeSet<Move> {
        moves.iter().copied().collect()
    }

    fn spelled(moves: &[Move]) -> BTreeSet<String> {
        moves.iter().map(Move::to_string).collect()
    }

    /// The pseudo-legal moves of `position` with flag `flag`, spelled.
    fn with_flag(position: &Position, flag: MoveFlag) -> BTreeSet<String> {
        generated(position)
            .into_iter()
            .filter(|m| m.flag() == flag)
            .map(|m| m.to_string())
            .collect()
    }

    fn names(spellings: &[&str]) -> BTreeSet<String> {
        spellings.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_rank_masks_are_the_ranks_they_name() {
        for (mask, rank) in [(RANK_1, 0), (RANK_3, 2), (RANK_6, 5), (RANK_8, 7)] {
            for square in Square::ALL {
                assert_eq!(
                    mask.contains(square),
                    square.rank().index() == rank,
                    "{square:?}"
                );
            }
        }
    }

    #[test]
    fn the_starting_position_has_twenty_moves() {
        let moves = generated(&Position::startpos());
        assert_eq!(moves.len(), 20);
        assert_eq!(
            moves
                .iter()
                .filter(|m| m.flag() == MoveFlag::DoublePawnPush)
                .count(),
            8
        );
        assert_eq!(
            moves.iter().filter(|m| m.flag() == MoveFlag::Quiet).count(),
            12
        );
    }

    #[test]
    fn pawns_push_once_twice_and_not_through_a_blocker() {
        // e2 may go one or two; d2 is blocked outright by d3; c2 can go one but not two (c4 is
        // occupied); h7 pushes for Black.
        let position = parse("4k3/7p/8/8/2n5/3n4/2PPP3/4K3 w - - 0 1");
        assert_eq!(
            with_flag(&position, MoveFlag::DoublePawnPush),
            names(&["e2e4"])
        );
        let quiet_pawn: BTreeSet<String> = generated(&position)
            .into_iter()
            .filter(|m| {
                m.flag() == MoveFlag::Quiet
                    && position
                        .piece_at(m.from())
                        .is_some_and(|p| p.kind == PieceKind::Pawn)
            })
            .map(|m| m.to_string())
            .collect();
        assert_eq!(quiet_pawn, names(&["c2c3", "e2e3"]));
        let black = parse("4k3/7p/8/8/8/8/8/4K3 b - - 0 1");
        assert_eq!(
            with_flag(&black, MoveFlag::DoublePawnPush),
            names(&["h7h5"])
        );
    }

    #[test]
    fn pawn_captures_never_wrap_around_the_board() {
        // a2 and h2 each capture inward only: the h-file and a-file pawns on b3 and g3 are
        // the only targets, and nothing wraps to the far file.
        let position = parse("4k3/8/8/8/8/1p4p1/P6P/4K3 w - - 0 1");
        assert_eq!(
            with_flag(&position, MoveFlag::Capture),
            names(&["a2b3", "h2g3"])
        );
    }

    #[test]
    fn a_king_is_never_a_capture_target() {
        // No legal position lets the side to move take the king — FEN rule S4 rejects one — so
        // this board is built directly: every white piece attacks the black king on e5, and
        // none of them may capture it. D-40's colour-flipped clones can produce such boards.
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
        assert!(generated(&position).iter().all(|m| m.to() != Square::E5));
        assert!(
            pseudo_legal_moves(&position)
                .iter()
                .all(|m| m.to() != Square::E5)
        );
    }

    #[test]
    fn promotions_come_in_fours_quiet_and_capturing() {
        let position = parse("1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1");
        let promotions: BTreeSet<Move> = generated(&position)
            .into_iter()
            .filter(|m| m.is_promotion())
            .collect();
        let expected: BTreeSet<Move> = PROMOTIONS
            .into_iter()
            .map(|flag| Move::new(Square::A7, Square::A8, flag))
            .chain(
                PROMOTION_CAPTURES
                    .into_iter()
                    .map(|flag| Move::new(Square::A7, Square::B8, flag)),
            )
            .collect();
        assert_eq!(promotions, expected);
        // Black promotes on rank 1.
        let black = parse("4k3/8/8/8/8/8/6p1/4K2R b - - 0 1");
        assert_eq!(
            generated(&black)
                .iter()
                .filter(|m| m.is_promotion())
                .count(),
            8
        );
    }

    #[test]
    fn en_passant_is_generated_when_a_pawn_attacks_the_target_and_only_then() {
        // Two pawns flank the pushed d-pawn: both may take.
        let both = parse("4k3/8/8/2PpP3/8/8/8/4K3 w - d6 0 1");
        assert_eq!(
            with_flag(&both, MoveFlag::EnPassant),
            names(&["c5d6", "e5d6"])
        );
        // The target is recorded but nothing attacks it.
        let none = parse("4k3/8/8/3p3P/8/8/8/4K3 w - d6 0 1");
        assert!(with_flag(&none, MoveFlag::EnPassant).is_empty());
        // Black's side.
        let black = parse("4k3/8/8/8/4Pp2/8/8/4K3 b - e3 0 1");
        assert_eq!(with_flag(&black, MoveFlag::EnPassant), names(&["f4e3"]));
    }

    #[test]
    fn castling_needs_the_right_and_an_empty_path_but_not_safety() {
        // Both paths clear, both rights held: both castlings, even though f1 is attacked —
        // whether the king passes through check is `is_legal`'s question.
        let attacked = parse("4kr2/8/8/8/8/8/8/R3K2R w KQ - 0 1");
        assert_eq!(
            spelled(
                &generated(&attacked)
                    .into_iter()
                    .filter(|m| matches!(m.flag(), MoveFlag::KingCastle | MoveFlag::QueenCastle))
                    .collect::<Vec<_>>()
            ),
            names(&["e1g1", "e1c1"])
        );
        // A knight on b1 blocks the queen side; only the king-side right is held for Black.
        let blocked = parse("r3k2r/8/8/8/8/8/8/RN2K2R w KQk - 0 1");
        assert_eq!(with_flag(&blocked, MoveFlag::KingCastle), names(&["e1g1"]));
        assert!(with_flag(&blocked, MoveFlag::QueenCastle).is_empty());
        let black = parse("r3k2r/8/8/8/8/8/8/RN2K2R b KQk - 0 1");
        assert_eq!(with_flag(&black, MoveFlag::KingCastle), names(&["e8g8"]));
        assert!(with_flag(&black, MoveFlag::QueenCastle).is_empty());
    }

    #[test]
    fn the_most_mobile_position_found_fits_the_list_with_room_to_spare() {
        // King and fifteen queens against a shielded king: the most pseudo-legal moves a
        // search over FEN-legal (S1-S8) positions found, 242 by python-chess. D-15's bound is
        // 256. There are no castling rights, so python-chess's count is Voyager's definition.
        let position = parse("2QQ1Knk/Q4Qpp/2Q4Q/4Q3/1Q4Q1/3Q4/Q4Q2/2QQ3Q w - - 0 1");
        assert_eq!(generated(&position).len(), 242);
    }

    /// Positions reached by random pseudo-legal play from the suite, plus the suite itself.
    ///
    /// Pseudo-legal play can leave a king in check (but never captures one), which is fine
    /// here: these tests compare generators, and a generator must be right on any board.
    fn sample_positions() -> Vec<Position> {
        let roots = [
            fen::STARTING_POSITION,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
            "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1",
            "4k3/8/8/2PpP3/8/8/8/4K3 w - d6 0 1",
        ];
        let mut positions = Vec::new();
        let mut state = 0x2545_f491_4f6c_dd1du64;
        for root in roots {
            for _ in 0..6 {
                let mut position = parse(root);
                positions.push(position.clone()); // CLONE-OK: rec 3.6 — test scaffolding
                for _ in 0..16 {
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

    #[test]
    fn generation_matches_the_naive_reference_as_a_set() {
        // D1: the shim in `test_support` is written square by square over the mailbox and
        // shares none of the setwise code. Same pseudo-legal contract, so the same set.
        for position in sample_positions() {
            let mut list = MoveList::new();
            generate(&position, &mut list);
            assert!(list.len() <= MoveList::CAPACITY);
            assert_eq!(
                as_set(list.as_slice()),
                as_set(&pseudo_legal_moves(&position)),
                "{}",
                fen::serialize(&position)
            );
            let unique = as_set(list.as_slice());
            assert_eq!(
                unique.len(),
                list.len(),
                "duplicates in {}",
                fen::serialize(&position)
            );
            assert!(
                list.as_slice()
                    .iter()
                    .all(|m| !matches!(m.flag(), MoveFlag::Reserved6 | MoveFlag::Reserved7)),
                "a reserved flag was generated"
            );
        }
    }

    #[test]
    fn both_backends_generate_the_same_sequence() {
        // D2: same algorithm, different attack tables, so the same moves in the same order.
        let (mut magic, mut ray) = (MoveList::new(), MoveList::new());
        for position in sample_positions() {
            generate_with::<Magic>(&position, &mut magic);
            generate_with::<RayWalk>(&position, &mut ray);
            assert_eq!(
                magic.as_slice(),
                ray.as_slice(),
                "{}",
                fen::serialize(&position)
            );
        }
    }

    #[test]
    fn the_tacticals_and_the_quiets_are_the_bulk_sequence_filtered_in_order() {
        // Generation order breaks ordering ties, so each part must be the bulk list filtered,
        // not merely the same set.
        let mut positions = sample_positions();
        positions.extend(legal_playout_positions(
            &[
                fen::STARTING_POSITION,
                "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
                "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1",
            ],
            8,
            40,
            0x9e37_79b9_7f4a_7c15,
        ));
        let (mut bulk, mut part) = (MoveList::new(), MoveList::new());
        for position in positions {
            let label = fen::serialize(&position);
            generate_with::<Magic>(&position, &mut bulk);
            let tacticals: Vec<Move> = bulk
                .as_slice()
                .iter()
                .filter(|m| m.is_capture() || m.is_promotion())
                .copied()
                .collect();
            generate_tacticals_with::<Magic>(&position, &mut part);
            assert_eq!(part.as_slice(), tacticals.as_slice(), "{label}");
            generate_tacticals_with::<RayWalk>(&position, &mut part);
            assert_eq!(part.as_slice(), tacticals.as_slice(), "ray walk: {label}");
            generate_tacticals(&position, &mut part);
            assert_eq!(part.as_slice(), tacticals.as_slice(), "{label}");

            // The quiets are appended: after the tacticals, the list is a partition of the bulk
            // list, each half in order.
            let quiets: Vec<Move> = bulk
                .as_slice()
                .iter()
                .filter(|m| !m.is_capture() && !m.is_promotion())
                .copied()
                .collect();
            generate_quiets_with::<Magic>(&position, &mut part);
            assert_eq!(
                &part.as_slice()[tacticals.len()..],
                quiets.as_slice(),
                "{label}"
            );
            part.clear();
            generate_quiets_with::<RayWalk>(&position, &mut part);
            assert_eq!(part.as_slice(), quiets.as_slice(), "ray walk: {label}");
            part.clear();
            generate_quiets(&position, &mut part);
            assert_eq!(part.as_slice(), quiets.as_slice(), "{label}");
        }
    }

    /// The colour-flipped image of a move.
    fn mirrored(m: Move) -> Move {
        Move::new(m.from().flip_rank(), m.to().flip_rank(), m.flag())
    }

    #[test]
    fn generation_is_colour_symmetric() {
        // D5: the moves of the mirrored position are the mirror images of the moves.
        for position in sample_positions() {
            let flipped: BTreeSet<Move> = generated(&position).into_iter().map(mirrored).collect();
            assert_eq!(
                flipped,
                as_set(&generated(&position.mirror())),
                "{}",
                fen::serialize(&position)
            );
        }
    }

    #[test]
    fn en_passant_is_generated_exactly_when_the_key_hashes_the_target() {
        // D6, closing INVARIANT 9's loop: the board hashes the en-passant file only when a
        // pseudo-legal en-passant capture exists, and "exists" now has a definition — this
        // generator emits one. Compare the key against the same position with the target
        // cleared.
        let records = [
            "4k3/8/8/2PpP3/8/8/8/4K3 w - d6 0 1",
            "4k3/8/8/3p3P/8/8/8/4K3 w - d6 0 1",
            "4k3/8/8/8/4Pp2/8/8/4K3 b - e3 0 1",
            "4k3/8/8/8/4P2p/8/8/4K3 b - e3 0 1",
            "8/8/8/KPp4r/8/8/8/7k w - c6 0 1",
        ];
        let mut positions: Vec<Position> = records.iter().map(|r| parse(r)).collect();
        positions.extend(sample_positions());
        for position in positions {
            let mut cleared = position.clone(); // CLONE-OK: rec 3.6 — test scaffolding
            cleared.set_en_passant(None);
            let hashed = cleared.key() != position.key();
            let generated_ep = generated(&position)
                .iter()
                .any(|m| m.flag() == MoveFlag::EnPassant);
            assert_eq!(hashed, generated_ep, "{}", fen::serialize(&position));
        }
    }
}
