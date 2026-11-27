//! Attack generation: leaper tables and the classical ray-walk sliders.
//!
//! # What this module is for
//!
//! The leaper tables — pawn, knight and king — are the whole story for those pieces: a
//! pawn's attacks do not depend on what else is on the board, so a 64-entry lookup is exact.
//! Sliders are different, and D-7 settles them with **two** implementations kept
//! permanently:
//!
//! - the **ray walk** here, written for obvious correctness rather than speed, and
//! - the **magic bitboards** of `movegen::magic` (S1.6), which is what ships.
//!
//! Keeping both is not redundancy. D-40's authoritative perft run is non-bulk, unhashed and
//! ray-walk-backed, so **no magic table participates in it** — which is what stops a
//! magic-table bug from being self-consistent with itself. A generator that could only be
//! checked against its own attack tables would agree with its own mistakes.
//!
//! Note what this does *not* solve: D-7 says plainly that the ray walk "validates attack
//! generation, not legality". D-12's lazy legality filter has its own self-consistency
//! problem, and D-40's differential against python-chess is the gate for that one. Two gates,
//! two different failures, neither a substitute for the other.
//!
//! # Static dispatch
//!
//! The two backends sit behind [`SlidingAttacks`], implemented by zero-sized types, and the
//! generator is generic over it (rec 2.5). Every method is an associated function taking no
//! `self`, so there is no value to dispatch on and no way for a `dyn` to creep in: the
//! choice is monomorphized, not indirected. The shipped path becomes a `type Gen = Magic`
//! alias at S1.6 so no type parameter reaches search code.
//!
//! ```
//! use voyager::board::{Bitboard, Square};
//! use voyager::movegen::{RayWalk, SlidingAttacks};
//!
//! // A rook alone on an empty board reaches its whole rank and file: 14 squares.
//! assert_eq!(RayWalk::rook_attacks(Square::A1, Bitboard::EMPTY).count(), 14);
//!
//! // A blocker is attacked, and everything beyond it is not.
//! let occupancy = Bitboard::from_square(Square::A4);
//! let attacks = RayWalk::rook_attacks(Square::A1, occupancy);
//! assert!(attacks.contains(Square::A4));
//! assert!(!attacks.contains(Square::A5));
//! ```
//!
//! # No feature gates here
//!
//! `#[cfg(feature = "pext")]` appears in `movegen::magic` and nowhere else (rec 2.4). That is
//! what keeps INVARIANT 2's "needs a magic-bitboard comparison before it ships" a one-module
//! diff rather than a crate-wide audit.

use crate::board::shift::{
    east, north, north_east, north_north, north_west, south, south_east, south_south, south_west,
    west,
};
use crate::board::{Bitboard, Color, PieceKind, Position, Square};

/// The union of two square sets.
///
/// `BitOr` is not a `const fn` — operator impls cannot be — so the const table builders
/// below cannot write `a | b`. This is that operator, spelled in a form const evaluation
/// accepts.
const fn union(a: Bitboard, b: Bitboard) -> Bitboard {
    Bitboard::from_bits(a.bits() | b.bits())
}

/// Where a pawn of `color` standing on the squares in `bb` could capture.
///
/// Captures only: the forward push is not an attack, which is why a pawn can be blocked from
/// moving while still attacking two squares.
const fn pawn_attacks_from(color: Color, bb: Bitboard) -> Bitboard {
    match color {
        Color::White => union(north_east(bb), north_west(bb)),
        Color::Black => union(south_east(bb), south_west(bb)),
    }
}

/// Where a knight standing on the squares in `bb` could move.
///
/// Each of the eight destinations is composed from the named single-step helpers rather than
/// written as an offset, so the file masks that stop a wrap are applied at every step. A
/// single unmasked seventeen-bit shift moves h1 to a3, which is not a knight move, and the
/// resulting perft is wrong only at depth 3 and beyond. (Spelled in words rather than as the
/// shift itself: INVARIANT 7's grep does not read comments, and staying that simple is what
/// makes it worth trusting.)
const fn knight_attacks_from(bb: Bitboard) -> Bitboard {
    let north_pair = union(north_north(east(bb)), north_north(west(bb)));
    let south_pair = union(south_south(east(bb)), south_south(west(bb)));
    let east_pair = union(east(east(north(bb))), east(east(south(bb))));
    let west_pair = union(west(west(north(bb))), west(west(south(bb))));
    union(union(north_pair, south_pair), union(east_pair, west_pair))
}

/// Where a king standing on the squares in `bb` could move.
const fn king_attacks_from(bb: Bitboard) -> Bitboard {
    let orthogonal = union(union(north(bb), south(bb)), union(east(bb), west(bb)));
    let diagonal = union(
        union(north_east(bb), north_west(bb)),
        union(south_east(bb), south_west(bb)),
    );
    union(orthogonal, diagonal)
}

/// Builds the pawn-attack table, indexed by colour then square.
const fn pawn_attack_table() -> [[Bitboard; 64]; 2] {
    let mut table = [[Bitboard::EMPTY; 64]; 2];
    // `Color::ALL` and `Square::ALL` rather than `from_index(i).unwrap()`: the same loop
    // shape with no `unwrap` to carve out of CLAUDE.md's rule (rec 3.8).
    let mut color = 0;
    while color < 2 {
        let mut square = 0;
        while square < 64 {
            let bb = Bitboard::from_square(Square::ALL[square]);
            table[Color::ALL[color].index()][square] = pawn_attacks_from(Color::ALL[color], bb);
            square += 1;
        }
        color += 1;
    }
    table
}

/// Builds the knight-attack table, indexed by square.
const fn knight_attack_table() -> [Bitboard; 64] {
    let mut table = [Bitboard::EMPTY; 64];
    let mut square = 0;
    while square < 64 {
        table[square] = knight_attacks_from(Bitboard::from_square(Square::ALL[square]));
        square += 1;
    }
    table
}

/// Builds the king-attack table, indexed by square.
const fn king_attack_table() -> [Bitboard; 64] {
    let mut table = [Bitboard::EMPTY; 64];
    let mut square = 0;
    while square < 64 {
        table[square] = king_attacks_from(Bitboard::from_square(Square::ALL[square]));
        square += 1;
    }
    table
}

/// Pawn attacks from every square, by colour.
const PAWN_ATTACKS: [[Bitboard; 64]; 2] = pawn_attack_table();
/// Knight attacks from every square.
const KNIGHT_ATTACKS: [Bitboard; 64] = knight_attack_table();
/// King attacks from every square.
const KING_ATTACKS: [Bitboard; 64] = king_attack_table();

/// The squares a pawn of `color` on `square` attacks.
///
/// Two squares from the middle of the board, one from the a- or h-file, and none from the
/// rank it would promote on.
#[must_use]
pub fn pawn_attacks(color: Color, square: Square) -> Bitboard {
    PAWN_ATTACKS[color.index()][usize::from(square.index())]
}

/// The squares a knight on `square` attacks.
#[must_use]
pub fn knight_attacks(square: Square) -> Bitboard {
    KNIGHT_ATTACKS[usize::from(square.index())]
}

/// The squares a king on `square` attacks.
///
/// Castling is not an attack and does not appear here.
#[must_use]
pub fn king_attacks(square: Square) -> Bitboard {
    KING_ATTACKS[usize::from(square.index())]
}

/// One of the eight ray directions, as a value a `const fn` can dispatch on.
///
/// The obvious spelling is an array of `fn(Bitboard) -> Bitboard`, and that is what this was
/// until S1.6. Const evaluation cannot call through a function pointer, and the magic tables
/// have to be built by `const fn` (D-7: no build script, no checked-in derived data) from a
/// ray walk. An enum and a `match` is the same dispatch written in a form const evaluation
/// accepts, and having one walk rather than two is what lets S1.6's exhaustive test compare
/// magics against the oracle instead of against a second copy of the oracle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    /// Toward rank 8.
    North,
    /// Toward rank 1.
    South,
    /// Toward the h-file.
    East,
    /// Toward the a-file.
    West,
    /// Toward h8.
    NorthEast,
    /// Toward a8.
    NorthWest,
    /// Toward h1.
    SouthEast,
    /// Toward a1.
    SouthWest,
}

/// Moves every square in `bb` one step in `direction`.
///
/// Shared with `movegen::rays`, whose between and line tables are walked with the same steps.
pub(super) const fn step(direction: Direction, bb: Bitboard) -> Bitboard {
    match direction {
        Direction::North => north(bb),
        Direction::South => south(bb),
        Direction::East => east(bb),
        Direction::West => west(bb),
        Direction::NorthEast => north_east(bb),
        Direction::NorthWest => north_west(bb),
        Direction::SouthEast => south_east(bb),
        Direction::SouthWest => south_west(bb),
    }
}

/// The rook's four directions.
const ROOK_DIRECTIONS: [Direction; 4] = [
    Direction::North,
    Direction::South,
    Direction::East,
    Direction::West,
];
/// The bishop's four directions.
const BISHOP_DIRECTIONS: [Direction; 4] = [
    Direction::NorthEast,
    Direction::NorthWest,
    Direction::SouthEast,
    Direction::SouthWest,
];

/// Walks one ray from `square`, stopping at the board edge or the first occupied square.
///
/// The blocker itself is included: a rook attacks the piece that blocks it, which is what
/// makes the result usable both as "where may this piece move" and as "is this square
/// defended". The square *beyond* the blocker is not.
///
/// The loop terminates because every step either moves the single bit one square closer to
/// an edge — at most seven times — or shifts it off the board and yields the empty set.
const fn ray(square: Square, occupancy: Bitboard, direction: Direction) -> Bitboard {
    let mut attacks = Bitboard::EMPTY;
    let mut current = Bitboard::from_square(square);

    loop {
        current = step(direction, current);
        if current.is_empty() {
            return attacks;
        }
        attacks = union(attacks, current);
        if current.bits() & occupancy.bits() != 0 {
            return attacks;
        }
    }
}

/// Walks every direction in `directions` from `square`.
const fn walk(square: Square, occupancy: Bitboard, directions: [Direction; 4]) -> Bitboard {
    let mut attacks = Bitboard::EMPTY;
    let mut index = 0;
    while index < 4 {
        attacks = union(attacks, ray(square, occupancy, directions[index]));
        index += 1;
    }
    attacks
}

/// The squares a rook on `square` attacks through `occupancy`, by walking the rays.
///
/// The `const fn` form of [`RayWalk::rook_attacks`], which is what `movegen::magic` fills its
/// tables from at compile time.
pub(crate) const fn rook_ray_attacks(square: Square, occupancy: Bitboard) -> Bitboard {
    walk(square, occupancy, ROOK_DIRECTIONS)
}

/// The squares a bishop on `square` attacks through `occupancy`, by walking the rays.
pub(crate) const fn bishop_ray_attacks(square: Square, occupancy: Bitboard) -> Bitboard {
    walk(square, occupancy, BISHOP_DIRECTIONS)
}

/// How sliding attacks are computed.
///
/// Implemented by zero-sized types and dispatched statically (rec 2.5). Every method is an
/// associated function: there is no `self`, so there is no value a `dyn` could be taken of,
/// and the backend is a type parameter the compiler monomorphizes away.
///
/// `occupancy` is every piece on the board regardless of colour. Filtering out one's own
/// pieces is the caller's job, because "is this square defended" wants the unfiltered answer
/// and "where may this piece move" does not.
pub trait SlidingAttacks {
    /// The squares a rook on `square` attacks through `occupancy`.
    fn rook_attacks(square: Square, occupancy: Bitboard) -> Bitboard;

    /// The squares a bishop on `square` attacks through `occupancy`.
    fn bishop_attacks(square: Square, occupancy: Bitboard) -> Bitboard;

    /// The squares a queen on `square` attacks through `occupancy`.
    ///
    /// A queen is a rook and a bishop on the same square, so this is provided rather than
    /// implemented per backend — there is no way for the two to disagree about it. The tests
    /// check it against an independent eight-direction walker rather than against this
    /// definition, which would prove nothing.
    #[must_use]
    fn queen_attacks(square: Square, occupancy: Bitboard) -> Bitboard {
        Self::rook_attacks(square, occupancy) | Self::bishop_attacks(square, occupancy)
    }
}

/// The classical ray-walk backend: D-7's permanently-kept oracle.
///
/// Slow and obviously correct. This is deliberate — it is the thing S1.6's magic tables are
/// verified against, exhaustively, so a clever ray walk would defeat its own purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RayWalk;

impl SlidingAttacks for RayWalk {
    fn rook_attacks(square: Square, occupancy: Bitboard) -> Bitboard {
        rook_ray_attacks(square, occupancy)
    }

    fn bishop_attacks(square: Square, occupancy: Bitboard) -> Bitboard {
        bishop_ray_attacks(square, occupancy)
    }
}

/// Whether any piece of colour `by` attacks `square`.
///
/// The square need not be occupied, and if it is, its occupant does not matter — this asks
/// "could a piece of that colour move here", which is the question both FEN's rule S4 and
/// S1.8's check detection ask. `by`'s own pieces block its sliders exactly as the enemy's do,
/// because a piece cannot be seen through whichever side it belongs to.
///
/// Checks run cheapest first and return on the first hit: three table lookups, then the two
/// slider walks, each skipped outright when the side has no piece of that kind left. Ordering
/// matters here because this runs once per FEN record parsed and, from S1.8, once per node.
///
/// ```
/// use voyager::board::{Color, Position, Square};
/// use voyager::movegen::{RayWalk, is_attacked_by};
///
/// let start = Position::startpos();
/// // White's knights and pawns cover a3 before a move is played; a6 is Black's.
/// assert!(is_attacked_by::<RayWalk>(&start, Square::A3, Color::White));
/// assert!(!is_attacked_by::<RayWalk>(&start, Square::A3, Color::Black));
/// // Nothing reaches the middle of the board yet.
/// assert!(!is_attacked_by::<RayWalk>(&start, Square::E4, Color::White));
/// ```
#[must_use]
pub fn is_attacked_by<S: SlidingAttacks>(position: &Position, square: Square, by: Color) -> bool {
    is_attacked_through::<S>(position, square, by, position.occupied())
}

/// Whether any piece of colour `by` attacks `square` when the board's occupancy is
/// `occupancy` rather than the position's own.
///
/// The occupancy only steers the sliders' rays; which pieces count as attackers is still read
/// from the position. That split is what king-move legality needs (S1.8): the king is lifted
/// out of the occupancy so it cannot shelter behind its own square on a checking ray, while
/// every enemy piece still counts. [`is_attacked_by`] is this with the position's occupancy.
#[must_use]
pub(crate) fn is_attacked_through<S: SlidingAttacks>(
    position: &Position,
    square: Square,
    by: Color,
    occupancy: Bitboard,
) -> bool {
    let them = position.by_color(by);

    // A pawn of colour `by` attacks `square` from exactly the squares a pawn of the *other*
    // colour standing on `square` would attack. Reversing the colour rather than the geometry
    // is what lets one table answer both directions.
    if !(pawn_attacks(by.opposite(), square) & position.pieces(by, PieceKind::Pawn)).is_empty() {
        return true;
    }
    if !(knight_attacks(square) & them & position.by_kind(PieceKind::Knight)).is_empty() {
        return true;
    }
    if !(king_attacks(square) & them & position.by_kind(PieceKind::King)).is_empty() {
        return true;
    }

    let queens = position.by_kind(PieceKind::Queen);

    let orthogonal = (position.by_kind(PieceKind::Rook) | queens) & them;
    if !orthogonal.is_empty() && !(S::rook_attacks(square, occupancy) & orthogonal).is_empty() {
        return true;
    }

    let diagonal = (position.by_kind(PieceKind::Bishop) | queens) & them;
    !diagonal.is_empty() && !(S::bishop_attacks(square, occupancy) & diagonal).is_empty()
}

/// Every piece, of either colour, that attacks `square` when the board's occupancy is
/// `occupancy`.
///
/// As with [`is_attacked_through`], the occupancy steers only the sliders' rays and the
/// attackers themselves are read from the position, so a caller simulating a move masks the
/// result: S1.8's en-passant legality test removes the captured pawn from the attackers and
/// both pawns from the occupancy, and asks whether anything of the enemy's is left aimed at
/// the king. Pawns are found by the same reversed-colour trick [`is_attacked_by`] uses.
#[must_use]
pub(crate) fn attackers_to<S: SlidingAttacks>(
    position: &Position,
    square: Square,
    occupancy: Bitboard,
) -> Bitboard {
    let pawns = (pawn_attacks(Color::Black, square)
        & position.pieces(Color::White, PieceKind::Pawn))
        | (pawn_attacks(Color::White, square) & position.pieces(Color::Black, PieceKind::Pawn));
    let knights = knight_attacks(square) & position.by_kind(PieceKind::Knight);
    let kings = king_attacks(square) & position.by_kind(PieceKind::King);

    let queens = position.by_kind(PieceKind::Queen);
    let orthogonal =
        S::rook_attacks(square, occupancy) & (position.by_kind(PieceKind::Rook) | queens);
    let diagonal =
        S::bishop_attacks(square, occupancy) & (position.by_kind(PieceKind::Bishop) | queens);

    pawns | knights | kings | orthogonal | diagonal
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{File, Piece, Rank};

    /// The square at `(file, rank)` if both are on the board.
    fn at(file: i16, rank: i16) -> Option<Square> {
        let file = u8::try_from(file).ok().and_then(File::new)?;
        let rank = u8::try_from(rank).ok().and_then(Rank::new)?;
        Some(Square::from_coords(file, rank))
    }

    /// A bitboard of the named squares.
    fn set(squares: &[Square]) -> Bitboard {
        squares.iter().fold(Bitboard::EMPTY, |acc, &sq| acc.set(sq))
    }

    /// A leaper's attacks, derived from coordinate offsets.
    ///
    /// The independent half of rec 3.3's re-derivation: the tables are built by composing
    /// masked bitboard shifts, and this walks file and rank arithmetic instead. A sign error
    /// or a missing file mask shows up as a disagreement rather than as two implementations
    /// making the same mistake.
    fn naive_leaper(square: Square, offsets: &[(i16, i16)]) -> Bitboard {
        let file = i16::from(square.file().index());
        let rank = i16::from(square.rank().index());
        offsets
            .iter()
            .filter_map(|&(df, dr)| at(file + df, rank + dr))
            .fold(Bitboard::EMPTY, Bitboard::set)
    }

    /// A slider's attacks, derived from coordinate offsets.
    fn naive_slider(square: Square, occupancy: Bitboard, deltas: &[(i16, i16)]) -> Bitboard {
        let mut attacks = Bitboard::EMPTY;
        for &(df, dr) in deltas {
            let mut file = i16::from(square.file().index());
            let mut rank = i16::from(square.rank().index());
            loop {
                file += df;
                rank += dr;
                let Some(reached) = at(file, rank) else { break };
                attacks = attacks.set(reached);
                if occupancy.contains(reached) {
                    break;
                }
            }
        }
        attacks
    }

    const KNIGHT_OFFSETS: [(i16, i16); 8] = [
        (1, 2),
        (-1, 2),
        (1, -2),
        (-1, -2),
        (2, 1),
        (2, -1),
        (-2, 1),
        (-2, -1),
    ];
    const KING_OFFSETS: [(i16, i16); 8] = [
        (0, 1),
        (0, -1),
        (1, 0),
        (-1, 0),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ];
    const ROOK_DELTAS: [(i16, i16); 4] = [(0, 1), (0, -1), (1, 0), (-1, 0)];
    const BISHOP_DELTAS: [(i16, i16); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
    const QUEEN_DELTAS: [(i16, i16); 8] = [
        (0, 1),
        (0, -1),
        (1, 0),
        (-1, 0),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ];

    /// A deterministic stream of occupancies, plus the two edge cases worth pinning.
    ///
    /// Empty and full are included explicitly: a full board is the only input where every
    /// ray stops after one step, and an empty one the only input where none of them stops
    /// early, so between them they exercise both ends of `ray`'s loop.
    fn occupancies(count: usize) -> Vec<Bitboard> {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut boards = vec![Bitboard::EMPTY, Bitboard::FULL];
        for _ in 0..count {
            state ^= state << 12;
            state ^= state >> 25;
            state ^= state << 27;
            boards.push(Bitboard::from_bits(state));
        }
        boards
    }

    #[test]
    fn the_leaper_tables_match_an_independent_runtime_derivation() {
        for square in Square::ALL {
            assert_eq!(
                knight_attacks(square),
                naive_leaper(square, &KNIGHT_OFFSETS),
                "knight on {square:?}"
            );
            assert_eq!(
                king_attacks(square),
                naive_leaper(square, &KING_OFFSETS),
                "king on {square:?}"
            );
            assert_eq!(
                pawn_attacks(Color::White, square),
                naive_leaper(square, &[(-1, 1), (1, 1)]),
                "white pawn on {square:?}"
            );
            assert_eq!(
                pawn_attacks(Color::Black, square),
                naive_leaper(square, &[(-1, -1), (1, -1)]),
                "black pawn on {square:?}"
            );
        }
    }

    #[test]
    fn leaper_attacks_on_hand_checked_squares() {
        // Read off a board rather than computed, so this disagrees with both
        // implementations if they share a mistake.
        assert_eq!(knight_attacks(Square::A1), set(&[Square::B3, Square::C2]));
        assert_eq!(knight_attacks(Square::H8), set(&[Square::F7, Square::G6]));
        assert_eq!(
            knight_attacks(Square::D4),
            set(&[
                Square::C6,
                Square::E6,
                Square::B5,
                Square::F5,
                Square::B3,
                Square::F3,
                Square::C2,
                Square::E2,
            ])
        );

        assert_eq!(
            king_attacks(Square::A1),
            set(&[Square::A2, Square::B1, Square::B2])
        );
        assert_eq!(
            king_attacks(Square::E4),
            set(&[
                Square::D5,
                Square::E5,
                Square::F5,
                Square::D4,
                Square::F4,
                Square::D3,
                Square::E3,
                Square::F3,
            ])
        );

        assert_eq!(pawn_attacks(Color::White, Square::A2), set(&[Square::B3]));
        assert_eq!(pawn_attacks(Color::White, Square::H2), set(&[Square::G3]));
        assert_eq!(
            pawn_attacks(Color::White, Square::E4),
            set(&[Square::D5, Square::F5])
        );
        assert_eq!(
            pawn_attacks(Color::Black, Square::E4),
            set(&[Square::D3, Square::F3])
        );
        // A pawn on the last rank attacks nothing, which is the correct answer for a
        // position that cannot occur — not a special case the table has to know about.
        assert!(pawn_attacks(Color::White, Square::E8).is_empty());
        assert!(pawn_attacks(Color::Black, Square::E1).is_empty());
    }

    #[test]
    fn leaper_counts_are_symmetric_across_the_board() {
        // A knight on a1 and a knight on h8 must have the same move count; so must every
        // other mirrored pair. Catches a mask applied to one edge but not the other.
        for square in Square::ALL {
            let mirrored = square.flip_rank();
            assert_eq!(
                knight_attacks(square).count(),
                knight_attacks(mirrored).count(),
                "{square:?} vs {mirrored:?}"
            );
            assert_eq!(
                king_attacks(square).count(),
                king_attacks(mirrored).count(),
                "{square:?} vs {mirrored:?}"
            );
            assert_eq!(
                pawn_attacks(Color::White, square).count(),
                pawn_attacks(Color::Black, mirrored).count(),
                "{square:?} vs {mirrored:?}"
            );
        }
    }

    #[test]
    fn sliders_agree_with_an_independent_walker_over_many_occupancies() {
        // The load-bearing correctness test for S1.4, and the reason S1.6 has something to
        // verify against. 64 squares x 4,098 occupancies, three piece kinds.
        let boards = occupancies(4_096);
        for square in Square::ALL {
            for &occupancy in &boards {
                assert_eq!(
                    RayWalk::rook_attacks(square, occupancy),
                    naive_slider(square, occupancy, &ROOK_DELTAS),
                    "rook on {square:?} through {:#018x}",
                    occupancy.bits()
                );
                assert_eq!(
                    RayWalk::bishop_attacks(square, occupancy),
                    naive_slider(square, occupancy, &BISHOP_DELTAS),
                    "bishop on {square:?} through {:#018x}",
                    occupancy.bits()
                );
                assert_eq!(
                    RayWalk::queen_attacks(square, occupancy),
                    naive_slider(square, occupancy, &QUEEN_DELTAS),
                    "queen on {square:?} through {:#018x}",
                    occupancy.bits()
                );
            }
        }
    }

    #[test]
    fn a_blocker_is_attacked_and_the_square_beyond_it_is_not() {
        // Stated on a concrete board rather than as a property, because the off-by-one here
        // has two directions and a property test can be written to accept either.
        let occupancy = set(&[Square::A4, Square::D1]);
        let attacks = RayWalk::rook_attacks(Square::A1, occupancy);

        assert!(attacks.contains(Square::A2));
        assert!(attacks.contains(Square::A3));
        assert!(attacks.contains(Square::A4), "the blocker is attacked");
        assert!(!attacks.contains(Square::A5), "and nothing beyond it");
        assert!(attacks.contains(Square::B1));
        assert!(attacks.contains(Square::C1));
        assert!(attacks.contains(Square::D1), "the blocker is attacked");
        assert!(!attacks.contains(Square::E1), "and nothing beyond it");

        // The same for a bishop, where the wrap bug would show up instead as an attack on
        // the far side of the board.
        let occupancy = Bitboard::from_square(Square::C3);
        let attacks = RayWalk::bishop_attacks(Square::A1, occupancy);
        assert_eq!(attacks, set(&[Square::B2, Square::C3]));
    }

    #[test]
    fn a_slider_on_an_empty_board_reaches_the_edges() {
        for square in Square::ALL {
            let rook = RayWalk::rook_attacks(square, Bitboard::EMPTY);
            assert_eq!(rook.count(), 14, "rook on {square:?}");
            assert!(!rook.contains(square), "a rook does not attack itself");

            let bishop = RayWalk::bishop_attacks(square, Bitboard::EMPTY);
            assert!(!bishop.contains(square));
        }

        // A bishop's reach depends on the ring it stands in: 7 from a corner, 13 from the
        // four central squares.
        assert_eq!(
            RayWalk::bishop_attacks(Square::A1, Bitboard::EMPTY).count(),
            7
        );
        assert_eq!(
            RayWalk::bishop_attacks(Square::D4, Bitboard::EMPTY).count(),
            13
        );
    }

    #[test]
    fn a_fully_occupied_board_stops_every_ray_after_one_step() {
        // The other end of `ray`'s loop: every first step lands on a blocker, so the result
        // is exactly the king-step neighbourhood restricted to that piece's directions.
        for square in Square::ALL {
            let rook = RayWalk::rook_attacks(square, Bitboard::FULL);
            let bishop = RayWalk::bishop_attacks(square, Bitboard::FULL);
            assert_eq!(rook | bishop, king_attacks(square), "{square:?}");
        }
    }

    #[test]
    fn attacks_are_reciprocal_along_a_clear_ray() {
        // If a rook on `a` attacks `b` through some occupancy, then a rook on `b` attacks
        // `a` through the same occupancy — the ray between them is clear in both readings.
        // A one-sided edge mask would break this without breaking any count.
        for occupancy in occupancies(64) {
            for a in Square::ALL {
                for b in RayWalk::rook_attacks(a, occupancy) {
                    assert!(
                        RayWalk::rook_attacks(b, occupancy).contains(a),
                        "rook {a:?} -> {b:?} through {:#018x}",
                        occupancy.bits()
                    );
                }
                for b in RayWalk::bishop_attacks(a, occupancy) {
                    assert!(
                        RayWalk::bishop_attacks(b, occupancy).contains(a),
                        "bishop {a:?} -> {b:?} through {:#018x}",
                        occupancy.bits()
                    );
                }
            }
        }
    }

    #[test]
    fn a_queen_is_a_rook_and_a_bishop_on_the_same_square() {
        for occupancy in occupancies(256) {
            for square in Square::ALL {
                assert_eq!(
                    RayWalk::queen_attacks(square, occupancy),
                    RayWalk::rook_attacks(square, occupancy)
                        | RayWalk::bishop_attacks(square, occupancy),
                    "{square:?}"
                );
            }
        }
    }

    /// The square named by the low six bits of `word`.
    fn square_of(word: u64) -> Square {
        Square::from_u6(u8::try_from(word & 63).unwrap())
    }

    /// A position holding exactly the pieces listed.
    fn position(pieces: &[(Color, PieceKind, Square)]) -> Position {
        let mut position = Position::empty();
        for &(color, kind, square) in pieces {
            position.put(square, Piece::new(color, kind));
        }
        position
    }

    /// Every square attacked by `by`, computed one piece at a time.
    ///
    /// The independent half of the [`is_attacked_by`] tests, and independent in the way that
    /// matters: this walks *forward* from each attacker to the squares it reaches, while
    /// `is_attacked_by` works *backward* from the target square using the superpiece trick.
    /// A reversed pawn direction is the classic bug there, and it is invisible to any test
    /// that computes both sides the same way.
    fn attacked_by_each_piece(position: &Position, by: Color) -> Bitboard {
        let occupancy = position.by_color(Color::White) | position.by_color(Color::Black);
        let mut attacked = Bitboard::EMPTY;

        for square in position.by_color(by) {
            let piece = position.piece_at(square).expect("occupied by construction");
            attacked |= match piece.kind {
                PieceKind::Pawn => pawn_attacks(by, square),
                PieceKind::Knight => knight_attacks(square),
                PieceKind::King => king_attacks(square),
                PieceKind::Bishop => RayWalk::bishop_attacks(square, occupancy),
                PieceKind::Rook => RayWalk::rook_attacks(square, occupancy),
                PieceKind::Queen => RayWalk::queen_attacks(square, occupancy),
            };
        }
        attacked
    }

    #[test]
    fn is_attacked_by_agrees_with_walking_forward_from_every_attacker() {
        let kinds = [
            PieceKind::Pawn,
            PieceKind::Knight,
            PieceKind::Bishop,
            PieceKind::Rook,
            PieceKind::Queen,
        ];
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut draw = move || {
            state ^= state << 12;
            state ^= state >> 25;
            state ^= state << 27;
            state
        };

        let mut boards = vec![Position::startpos()];
        for _ in 0..200 {
            // Two kings and a scatter of ten other pieces. Legality is beside the point —
            // `is_attacked_by` answers a geometric question and must not care.
            let mut pieces = vec![
                (Color::White, PieceKind::King, square_of(draw())),
                (Color::Black, PieceKind::King, square_of(draw())),
            ];
            for _ in 0..10 {
                let word = draw();
                let color = Color::ALL[usize::try_from(word % 2).unwrap()];
                let kind = kinds[usize::try_from((word / 2) % 5).unwrap()];
                pieces.push((color, kind, square_of(word / 16)));
            }
            boards.push(position(&pieces));
        }

        for board in &boards {
            for by in Color::ALL {
                let expected = attacked_by_each_piece(board, by);
                for square in Square::ALL {
                    assert_eq!(
                        is_attacked_by::<RayWalk>(board, square, by),
                        expected.contains(square),
                        "{by:?} attacking {square:?}"
                    );
                }
            }
        }
    }

    /// The pieces whose forward attack sets, over `occupancy`, contain `square`.
    fn attackers_by_walking_forward(
        position: &Position,
        square: Square,
        occupancy: Bitboard,
    ) -> Bitboard {
        let mut attackers = Bitboard::EMPTY;
        for from in position.by_color(Color::White) | position.by_color(Color::Black) {
            let piece = position.piece_at(from).expect("occupied by construction");
            let reach = match piece.kind {
                PieceKind::Pawn => pawn_attacks(piece.color, from),
                PieceKind::Knight => knight_attacks(from),
                PieceKind::King => king_attacks(from),
                PieceKind::Bishop => RayWalk::bishop_attacks(from, occupancy),
                PieceKind::Rook => RayWalk::rook_attacks(from, occupancy),
                PieceKind::Queen => RayWalk::queen_attacks(from, occupancy),
            };
            if reach.contains(square) {
                attackers = attackers.set(from);
            }
        }
        attackers
    }

    #[test]
    fn attackers_to_agrees_with_walking_forward_from_every_piece() {
        // D8 (S1.8): `attackers_to` works backward from the target with the reversed-colour
        // pawn trick and the superpiece rays; this walks forward from each piece. Run over the
        // position's own occupancy and over occupancies with a square lifted out — the way
        // king-move and en-passant legality use it — and on both backends.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let records = [
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
            "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1",
        ];
        let mut boards = vec![Position::startpos()];
        boards.extend(
            records
                .iter()
                .map(|r| crate::notation::fen::parse(r).unwrap()),
        );
        for board in &boards {
            let occupied = board.occupied();
            let mut occupancies = vec![occupied];
            for _ in 0..8 {
                state ^= state << 12;
                state ^= state >> 25;
                state ^= state << 27;
                occupancies.push(occupied - Bitboard::from_square(square_of(state)));
            }
            for &occupancy in &occupancies {
                for square in Square::ALL {
                    let expected = attackers_by_walking_forward(board, square, occupancy);
                    assert_eq!(
                        attackers_to::<RayWalk>(board, square, occupancy),
                        expected,
                        "{square:?}"
                    );
                    assert_eq!(
                        attackers_to::<crate::movegen::Magic>(board, square, occupancy),
                        expected,
                        "{square:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_opening_position_is_attacked_exactly_where_it_should_be() {
        // Hand-checked rather than derived. Before a move is played White covers every
        // square of ranks 2 and 3 and nothing on rank 4 or beyond; Black mirrors it. If the
        // pawn colours were transposed this would report Black attacking rank 3, which is
        // exactly the failure FEN rule S4 would then inherit.
        let start = Position::startpos();
        for square in Square::ALL {
            let rank = square.rank().index();

            if (1..=2).contains(&rank) {
                assert!(
                    is_attacked_by::<RayWalk>(&start, square, Color::White),
                    "white should attack {square:?}"
                );
            }
            if rank >= 3 {
                assert!(
                    !is_attacked_by::<RayWalk>(&start, square, Color::White),
                    "white should not reach {square:?}"
                );
            }

            if (5..=6).contains(&rank) {
                assert!(
                    is_attacked_by::<RayWalk>(&start, square, Color::Black),
                    "black should attack {square:?}"
                );
            }
            if rank <= 4 {
                assert!(
                    !is_attacked_by::<RayWalk>(&start, square, Color::Black),
                    "black should not reach {square:?}"
                );
            }
        }

        // The home rank is deliberately not covered by the loop above, because it is mixed:
        // e1 is defended by the queen, while the corners are defended by nothing at all. A
        // blanket claim about rank 1 would have been wrong, and asserting the corners is
        // what keeps this test honest about that.
        for (square, defended) in [
            (Square::A1, false),
            (Square::H1, false),
            (Square::B1, true),
            (Square::E1, true),
        ] {
            assert_eq!(
                is_attacked_by::<RayWalk>(&start, square, Color::White),
                defended,
                "white on {square:?}"
            );
            assert_eq!(
                is_attacked_by::<RayWalk>(&start, square.flip_rank(), Color::Black),
                defended,
                "black on {:?}",
                square.flip_rank()
            );
        }
    }

    #[test]
    fn an_attacked_square_does_not_have_to_be_empty_or_hostile() {
        // `is_attacked_by` asks a question about geometry, not about capture. A square is
        // attacked whether it is empty, holds an enemy, or holds one of the attacker's own
        // pieces — the last is what "defended" means, and S1.8's king-safety test needs it.
        let board = position(&[
            (Color::White, PieceKind::Rook, Square::A1),
            (Color::White, PieceKind::Pawn, Square::A4),
            (Color::Black, PieceKind::King, Square::H8),
        ]);
        assert!(
            is_attacked_by::<RayWalk>(&board, Square::A4, Color::White),
            "a rook defends its own pawn"
        );
        assert!(
            !is_attacked_by::<RayWalk>(&board, Square::A5, Color::White),
            "and does not see past it"
        );
    }

    #[test]
    fn only_occupied_squares_change_a_sliders_answer() {
        // Adding a piece to a square a rook already cannot see must not change anything.
        // This is what says the ray walk reads the occupancy along its own rays and not,
        // say, its popcount.
        for square in Square::ALL {
            let baseline = RayWalk::rook_attacks(square, Bitboard::EMPTY);
            for blind in Bitboard::FULL - baseline - Bitboard::from_square(square) {
                assert_eq!(
                    RayWalk::rook_attacks(square, Bitboard::from_square(blind)),
                    baseline,
                    "rook on {square:?} should not see {blind:?}"
                );
            }
        }
    }
}
