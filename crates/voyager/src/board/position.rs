//! A full chess position: piece placement plus the state FEN's other five fields carry.

use super::{Bitboard, Color, Piece, PieceKind, Square};

/// Offset of the colorless piece-kind bitboards within [`Position::piece_bb`].
const KIND_BASE: usize = 2;

/// The a1..h1 rank.
const RANK_1: Bitboard = Bitboard::from_bits(0x0000_0000_0000_00ff);
/// The a8..h8 rank.
const RANK_8: Bitboard = Bitboard::from_bits(0xff00_0000_0000_0000);

/// Builds the king-attack table used by the kings-adjacent rule.
const fn king_attack_table() -> [Bitboard; 64] {
    let mut table = [Bitboard::EMPTY; 64];
    let mut index = 0usize;
    while index < 64 {
        let file = index % 8;
        let rank = index / 8;
        let mut attacks = 0u64;
        // Offsets run 0..3 and are biased by one, so the arithmetic stays unsigned.
        let mut df = 0usize;
        while df < 3 {
            let mut dr = 0usize;
            while dr < 3 {
                if df != 1 || dr != 1 {
                    let f = file + df;
                    let r = rank + dr;
                    if f >= 1 && f <= 8 && r >= 1 && r <= 8 {
                        attacks |= 1u64 << ((r - 1) * 8 + (f - 1));
                    }
                }
                dr += 1;
            }
            df += 1;
        }
        table[index] = Bitboard::from_bits(attacks);
        index += 1;
    }
    table
}

/// King attacks from every square, indexed by square index.
const KING_ATTACKS: [Bitboard; 64] = king_attack_table();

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
    /// Not yet reported: deciding it needs attack generation, which does not exist
    /// yet. TODO(D-40): once `movegen` lands, `notation::fen` applies this rule
    /// directly under [`Options::stage_b`](crate::notation::fen::Options::stage_b).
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
/// Rule S4 (the side not to move must not be in check) is absent by design: it needs
/// attack generation, which lives outside this crate.
impl Position {
    /// Checks every position-legality rule this crate can decide.
    ///
    /// Rules are checked in specification order, and the first failure is reported.
    ///
    /// # Errors
    ///
    /// Returns the first [`LegalityRule`] the position violates.
    pub(crate) fn check_legality(&self) -> Result<(), LegalityRule> {
        self.check_king_count()?;
        self.check_pawns_off_back_ranks()?;
        self.check_piece_counts()?;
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
        // (right, king square, rook square, color)
        const REQUIREMENTS: [(CastlingRights, u8, u8, Color); 4] = [
            (CastlingRights::WHITE_KING, 4, 7, Color::White),
            (CastlingRights::WHITE_QUEEN, 4, 0, Color::White),
            (CastlingRights::BLACK_KING, 60, 63, Color::Black),
            (CastlingRights::BLACK_QUEEN, 60, 56, Color::Black),
        ];

        for (right, king_square, rook_square, color) in REQUIREMENTS {
            if !self.castling.contains(right) {
                continue;
            }
            let king = self.piece_at(Square::ALL[usize::from(king_square)]);
            let rook = self.piece_at(Square::ALL[usize::from(rook_square)]);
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

        if self.piece_at(target).is_some()
            || self.piece_at(Square::ALL[usize::from(origin)]).is_some()
            || self.piece_at(Square::ALL[usize::from(pawn_square)])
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
    fn check_kings_not_adjacent(&self) -> Result<(), LegalityRule> {
        let white = self.pieces(Color::White, PieceKind::King);
        let black = self.pieces(Color::Black, PieceKind::King);
        let Some(white_square) = first_square(white) else {
            return Ok(());
        };
        if (KING_ATTACKS[usize::from(white_square.index())] & black).is_empty() {
            Ok(())
        } else {
            Err(LegalityRule::KingsAdjacent)
        }
    }
}

/// The lowest-indexed square in `board`, if any.
fn first_square(board: Bitboard) -> Option<Square> {
    if board.is_empty() {
        return None;
    }
    u8::try_from(board.bits().trailing_zeros())
        .ok()
        .and_then(Square::new)
}
