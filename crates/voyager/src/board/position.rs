//! A full chess position: piece placement plus the state FEN's other five fields carry.

use super::shift::{east, north, north_east, north_west, south, south_east, south_west, west};
use super::{Bitboard, Color, Piece, PieceKind, Square};

/// Offset of the colorless piece-kind bitboards within [`Position::piece_bb`].
const KIND_BASE: usize = 2;

// CONSTANTS.md records the mailbox as "2 bytes | Mailbox element, `Option<Piece>` via a
// `PieceKind` niche — 128 B, two cache lines". That is prose, and prose does not fail a
// build. If `Piece` ever grows a field the niche is lost, `Option<Piece>` doubles, and the
// mailbox silently becomes four cache lines instead of two — a change nothing else in the
// project would notice. These three lines make it a compile error instead.
const _: () = assert!(size_of::<Piece>() == 2);
const _: () = assert!(size_of::<Option<Piece>>() == 2);
const _: () = assert!(size_of::<[Option<Piece>; 64]>() == 128);

/// The a1..h1 rank.
const RANK_1: Bitboard = Bitboard::from_bits(0x0000_0000_0000_00ff);
/// The a8..h8 rank.
const RANK_8: Bitboard = Bitboard::from_bits(0xff00_0000_0000_0000);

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

/// A position-legality rule from the FEN specification's semantic stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LegalityRule {
    /// S1: exactly one king per side.
    KingCount,
    /// S2: no pawn on rank 1 or rank 8.
    PawnOnBackRank,
    /// S3: at most 8 pawns and 16 pieces per side.
    PieceCount,
    /// S4: the side not to move must not already be in check.
    ///
    /// Decided by `notation::fen` rather than here, because it needs attack generation
    /// and `board` may not read `movegen` (D-5). The variant lives in this enum because
    /// this is the vocabulary of Stage B, not because this module raises it.
    SideNotToMoveInCheck,
    /// S5: castling rights require the king and rook on their home squares.
    CastlingRights,
    /// S6: the en passant target must be consistent with the board.
    EnPassant,
    /// S7: a non-zero halfmove clock forbids an en passant target.
    HalfmoveClock,
    /// S8: the two kings must not stand on adjacent squares.
    KingsAdjacent,
}

/// A chess position, held as both piece-centric bitboards and a square-centric mailbox.
///
/// The redundant representation is deliberate: bitboards answer "where are the rooks",
/// the mailbox answers "what is on e4", and each is a poor substitute for the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Position {
    /// Occupancy by color at `0..2`, then by piece kind at `2..8`.
    piece_bb: [Bitboard; 8],
    /// What stands on each square, indexed by square index.
    mailbox: [Option<Piece>; 64],
    /// The side to move.
    side_to_move: Color,
    /// Which castlings remain potentially legal.
    castling: CastlingRights,
    /// The square a pawn passed over on the previous move, if any.
    en_passant: Option<Square>,
    /// Halfmoves since the last capture or pawn advance.
    halfmove_clock: u16,
    /// The full move number, starting at one.
    fullmove_number: u16,
}

impl Position {
    /// An empty board with White to move, no castling rights, and the clocks at their
    /// starting values.
    #[must_use]
    pub(crate) const fn empty() -> Self {
        Self {
            piece_bb: [Bitboard::EMPTY; 8],
            mailbox: [const { None }; 64],
            side_to_move: Color::White,
            castling: CastlingRights::NONE,
            en_passant: None,
            halfmove_clock: 0,
            fullmove_number: 1,
        }
    }

    /// The standard starting position.
    ///
    /// Built by placement rather than by parsing [`STARTING_POSITION`], so that the
    /// two are independent and the test asserting they agree is worth running. A
    /// perft suite, D-39's `bench` and every `position startpos` command start here,
    /// and none of them should pay for a FEN parse to do it.
    ///
    /// [`STARTING_POSITION`]: crate::notation::fen::STARTING_POSITION
    #[must_use]
    pub fn startpos() -> Self {
        /// The back rank, a-file to h-file.
        const BACK_RANK: [PieceKind; 8] = [
            PieceKind::Rook,
            PieceKind::Knight,
            PieceKind::Bishop,
            PieceKind::Queen,
            PieceKind::King,
            PieceKind::Bishop,
            PieceKind::Knight,
            PieceKind::Rook,
        ];

        let mut position = Self::empty();
        for (file, kind) in BACK_RANK.into_iter().enumerate() {
            // White's home rank is 0..8; Black's is the rank-flip of it, which is
            // exactly what `flip_rank` is for.
            let white = Square::from_u6(u8::try_from(file).unwrap_or(0));
            position.put(white, Piece::new(Color::White, kind));
            position.put(white.flip_rank(), Piece::new(Color::Black, kind));

            let white_pawn = Square::from_coords(white.file(), super::Rank::ALL[1]);
            position.put(white_pawn, Piece::new(Color::White, PieceKind::Pawn));
            position.put(
                white_pawn.flip_rank(),
                Piece::new(Color::Black, PieceKind::Pawn),
            );
        }

        position.castling = CastlingRights::from_bits(0b1111);
        position
    }

    /// Places `piece` on `square`, updating both representations.
    ///
    /// Any piece already on the square is replaced.
    pub(crate) fn put(&mut self, square: Square, piece: Piece) {
        let index = usize::from(square.index());
        if let Some(previous) = self.mailbox[index] {
            let mask = Bitboard::from_square(square);
            self.piece_bb[previous.color.index()] -= mask;
            self.piece_bb[KIND_BASE + previous.kind.index()] -= mask;
        }
        self.piece_bb[piece.color.index()] = self.piece_bb[piece.color.index()].set(square);
        self.piece_bb[KIND_BASE + piece.kind.index()] =
            self.piece_bb[KIND_BASE + piece.kind.index()].set(square);
        self.mailbox[index] = Some(piece);
    }

    /// The piece on `square`, if any.
    #[must_use]
    pub const fn piece_at(&self, square: Square) -> Option<Piece> {
        self.mailbox[square.index() as usize]
    }

    /// Every square occupied by `color`.
    #[must_use]
    pub const fn by_color(&self, color: Color) -> Bitboard {
        self.piece_bb[color.index()]
    }

    /// Every square occupied by `kind`, of either color.
    #[must_use]
    pub const fn by_kind(&self, kind: PieceKind) -> Bitboard {
        self.piece_bb[KIND_BASE + kind.index()]
    }

    /// Every square occupied by `color`'s pieces of `kind`.
    #[must_use]
    pub fn pieces(&self, color: Color, kind: PieceKind) -> Bitboard {
        self.by_color(color) & self.by_kind(kind)
    }

    /// The side to move.
    #[must_use]
    pub const fn side_to_move(&self) -> Color {
        self.side_to_move
    }

    /// Which castlings remain potentially legal.
    #[must_use]
    pub const fn castling(&self) -> CastlingRights {
        self.castling
    }

    /// The square a pawn passed over on the previous move, if any.
    #[must_use]
    pub const fn en_passant(&self) -> Option<Square> {
        self.en_passant
    }

    /// Halfmoves since the last capture or pawn advance.
    #[must_use]
    pub const fn halfmove_clock(&self) -> u16 {
        self.halfmove_clock
    }

    /// The full move number.
    #[must_use]
    pub const fn fullmove_number(&self) -> u16 {
        self.fullmove_number
    }

    /// Sets the side to move.
    pub(crate) const fn set_side_to_move(&mut self, color: Color) {
        self.side_to_move = color;
    }

    /// Sets the castling rights.
    pub(crate) const fn set_castling(&mut self, castling: CastlingRights) {
        self.castling = castling;
    }

    /// Sets the en passant target square.
    pub(crate) const fn set_en_passant(&mut self, square: Option<Square>) {
        self.en_passant = square;
    }

    /// Sets the halfmove clock and fullmove number.
    pub(crate) const fn set_clocks(&mut self, halfmove_clock: u16, fullmove_number: u16) {
        self.halfmove_clock = halfmove_clock;
        self.fullmove_number = fullmove_number;
    }
}

/// Stage B: semantic legality rules that are decidable from the position alone.
///
/// Rule S4 — the side not to move must not be in check — is **absent from this module by
/// design**: deciding it needs attack generation, and under D-5's layering `board` may not
/// read `movegen`. It is applied by `notation::fen`, which sits above both.
///
/// That is why the rules arrive here in two groups rather than one function. `docs/fen.md`
/// requires validation "in the order A1 → A8 → S1 → S8", reporting the first failure, and S4
/// falls between them — so the caller sequences S1–S3, then S4, then S5–S8. Collapsing these
/// two into one would silently report S5 for a record whose real problem is S4.
impl Position {
    /// S1–S3: the rules about which pieces stand on the board.
    ///
    /// # Errors
    ///
    /// Returns the first of S1, S2 or S3 the position violates.
    pub(crate) fn check_placement_rules(&self) -> Result<(), LegalityRule> {
        self.check_king_count()?;
        self.check_pawns_off_back_ranks()?;
        self.check_piece_counts()
    }

    /// S5–S8: the rules about the state fields and the kings' relative position.
    ///
    /// # Errors
    ///
    /// Returns the first of S5 through S8 the position violates.
    pub(crate) fn check_state_rules(&self) -> Result<(), LegalityRule> {
        self.check_castling_rights()?;
        self.check_en_passant()?;
        self.check_halfmove_clock()?;
        self.check_kings_not_adjacent()
    }

    /// S1: exactly one king per side.
    fn check_king_count(&self) -> Result<(), LegalityRule> {
        for color in Color::ALL {
            if self.pieces(color, PieceKind::King).count() != 1 {
                return Err(LegalityRule::KingCount);
            }
        }
        Ok(())
    }

    /// S2: no pawn on rank 1 or rank 8.
    fn check_pawns_off_back_ranks(&self) -> Result<(), LegalityRule> {
        if (self.by_kind(PieceKind::Pawn) & (RANK_1 | RANK_8)).is_empty() {
            Ok(())
        } else {
            Err(LegalityRule::PawnOnBackRank)
        }
    }

    /// S3: at most 8 pawns and 16 pieces per side.
    fn check_piece_counts(&self) -> Result<(), LegalityRule> {
        for color in Color::ALL {
            if self.by_color(color).count() > 16 || self.pieces(color, PieceKind::Pawn).count() > 8
            {
                return Err(LegalityRule::PieceCount);
            }
        }
        Ok(())
    }

    /// S5: each castling right requires its king and rook on their home squares.
    fn check_castling_rights(&self) -> Result<(), LegalityRule> {
        // (right, king square, rook square, color). D-3 excludes Chess960, so the home
        // squares are constants rather than per-position state.
        const REQUIREMENTS: [(CastlingRights, Square, Square, Color); 4] = [
            (
                CastlingRights::WHITE_KING,
                Square::E1,
                Square::H1,
                Color::White,
            ),
            (
                CastlingRights::WHITE_QUEEN,
                Square::E1,
                Square::A1,
                Color::White,
            ),
            (
                CastlingRights::BLACK_KING,
                Square::E8,
                Square::H8,
                Color::Black,
            ),
            (
                CastlingRights::BLACK_QUEEN,
                Square::E8,
                Square::A8,
                Color::Black,
            ),
        ];

        for (right, king_square, rook_square, color) in REQUIREMENTS {
            if !self.castling.contains(right) {
                continue;
            }
            let king = self.piece_at(king_square);
            let rook = self.piece_at(rook_square);
            if king != Some(Piece::new(color, PieceKind::King))
                || rook != Some(Piece::new(color, PieceKind::Rook))
            {
                return Err(LegalityRule::CastlingRights);
            }
        }
        Ok(())
    }

    /// S6: the en passant target, the pushing pawn's origin, and the pawn itself.
    fn check_en_passant(&self) -> Result<(), LegalityRule> {
        let Some(target) = self.en_passant else {
            return Ok(());
        };
        let index = target.index();

        // The target sits on rank 6 after Black's push and rank 3 after White's.
        let (origin, pawn_square, mover) = match target.rank().index() {
            5 => (index + 8, index - 8, Color::Black),
            2 => (index - 8, index + 8, Color::White),
            _ => return Err(LegalityRule::EnPassant),
        };

        // Both indices are derived from a square already known to be on rank 3 or 6,
        // so they land in 8..56. `from_u6` keeps that total without a panicking index
        // or an `expect` the crate's lint rules forbid outside tests (rec 1.2).
        if self.piece_at(target).is_some()
            || self.piece_at(Square::from_u6(origin)).is_some()
            || self.piece_at(Square::from_u6(pawn_square))
                != Some(Piece::new(mover, PieceKind::Pawn))
        {
            return Err(LegalityRule::EnPassant);
        }
        Ok(())
    }

    /// S7: an en passant target implies the previous move was a pawn advance.
    fn check_halfmove_clock(&self) -> Result<(), LegalityRule> {
        if self.halfmove_clock != 0 && self.en_passant.is_some() {
            return Err(LegalityRule::HalfmoveClock);
        }
        Ok(())
    }

    /// S8: the two kings must not stand on adjacent squares.
    ///
    /// The neighbourhood is computed from the named direction helpers rather than read from
    /// a king-attack table. `movegen::attacks` holds exactly such a table, and D-5's layering
    /// forbids reading it from here — `board` may not depend on `movegen` — so the choice was
    /// between a second copy of the same 64 words and eight shifts. This runs once per FEN
    /// record and never in search, so the shifts are free and the duplicate would not be.
    ///
    /// Written over the whole king set rather than one square, which also makes it correct
    /// for the malformed positions rule S1 rejects separately: two white kings adjacent to a
    /// black one are both caught, not just the lower-indexed one.
    fn check_kings_not_adjacent(&self) -> Result<(), LegalityRule> {
        let white = self.pieces(Color::White, PieceKind::King);
        let black = self.pieces(Color::Black, PieceKind::King);

        let orthogonal = north(white) | south(white) | east(white) | west(white);
        let diagonal =
            north_east(white) | north_west(white) | south_east(white) | south_west(white);

        if ((orthogonal | diagonal) & black).is_empty() {
            Ok(())
        } else {
            Err(LegalityRule::KingsAdjacent)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::fen;

    #[test]
    fn startpos_agrees_with_parsing_the_starting_fen() {
        // The two constructions are independent — one places pieces, the other runs
        // the DFA over 56 bytes of text — so this is a real cross-check rather than a
        // restatement. It also pins the fields FEN carries and placement does not:
        // side to move, castling rights, both clocks.
        assert_eq!(
            Position::startpos(),
            fen::parse(fen::STARTING_POSITION).expect("the starting FEN is valid")
        );
    }

    #[test]
    fn startpos_round_trips_through_fen() {
        assert_eq!(
            fen::serialize(&Position::startpos()),
            fen::STARTING_POSITION
        );
    }

    #[test]
    fn startpos_is_legal_under_every_rule_this_crate_can_decide() {
        let start = Position::startpos();
        assert_eq!(start.check_placement_rules(), Ok(()));
        assert_eq!(start.check_state_rules(), Ok(()));
    }

    #[test]
    fn startpos_places_thirty_two_pieces_symmetrically() {
        let position = Position::startpos();
        assert_eq!(position.by_color(Color::White).count(), 16);
        assert_eq!(position.by_color(Color::Black).count(), 16);

        // Every white piece has a black counterpart on the rank-flipped square. This
        // is what `flip_rank` is asserted to do in `square.rs`; here it is asserted to
        // have been *used* correctly, which is a different claim.
        for square in position.by_color(Color::White) {
            let white = position.piece_at(square).expect("occupied by construction");
            let black = position.piece_at(square.flip_rank());
            assert_eq!(
                black,
                Some(Piece::new(Color::Black, white.kind)),
                "{square:?}"
            );
        }
    }
}
