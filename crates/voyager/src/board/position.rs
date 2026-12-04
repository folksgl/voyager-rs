//! A full chess position: piece placement plus the state FEN's other five fields carry.

use super::shift::{east, north, north_east, north_west, south, south_east, south_west, west};
use super::{
    Bitboard, CastlingRights, Color, Key, MaterialKey, NonPawnKey, PawnKey, Piece, PieceKind,
    Square,
};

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

/// The main key of a board with no pieces, White to move, no rights and no en-passant target.
///
/// Not [`Key::EMPTY`]: the castling table holds one independent word per four-bit mask, mask
/// zero included, so "no rights" is a word rather than the absence of one. That is what makes
/// a rights change two XORs instead of up to four (see `zobrist.rs`), and it is why the empty
/// board has to name its starting key rather than assume it.
const EMPTY_KEY: Key = Key::EMPTY.toggle_castling(CastlingRights::NONE);

/// The four piece kinds that contribute to the game phase, and what each is worth.
///
/// CONSTANTS.md pins the formula as `min(24, N + B + 2R + 4Q)` over both sides, and D-10
/// requires it be *derived* from the incremental counts on every call rather than stored —
/// "storing it separately buys nothing and adds an inverse to get wrong".
const PHASE_WEIGHTS: [(PieceKind, u32); 4] = [
    (PieceKind::Knight, 1),
    (PieceKind::Bishop, 1),
    (PieceKind::Rook, 2),
    (PieceKind::Queen, 4),
];

/// The phase of a position with every piece still on the board.
const MAX_PHASE: u32 = 24;

/// A rule that a legal chess position satisfies, named for the way a position breaks it.
///
/// These are `docs/fen.md`'s legality rules S1–S8, the checks that separate a well-formed FEN
/// record from a position a game can reach. Each variant's doc gives its spec ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LegalityRule {
    /// S1: a side has no king, or more than one.
    WrongKingCount,
    /// S2: a pawn stands on rank 1 or rank 8.
    PawnOnBackRank,
    /// S3: a side has more than 8 pawns or more than 16 pieces.
    TooManyPieces,
    /// S4: the side not to move is in check, so the previous move was illegal.
    ///
    /// Decided by `notation::fen` rather than here, because it needs attack generation
    /// and `board` may not read `movegen` (D-5). The variant lives in this enum because
    /// this enum is the vocabulary of the legality rules, not because this module raises it.
    SideNotToMoveInCheck,
    /// S5: a castling right is recorded but its king or rook is not on its home square.
    CastlingPiecesNotHome,
    /// S6: the en passant target is not where a double push just left one: the target or the
    /// square behind it is occupied, or the pushed pawn is missing.
    EnPassantInconsistent,
    /// S6 under [`EnPassantConvention::OnlyWhenCapturable`]: no pawn of the side to move can
    /// capture onto the en passant target.
    ///
    /// [`EnPassantConvention::OnlyWhenCapturable`]: crate::notation::fen::EnPassantConvention::OnlyWhenCapturable
    EnPassantNotCapturable,
    /// S7: an en passant target is recorded with a non-zero halfmove clock, though the double
    /// push that set it would have reset the clock.
    EnPassantWithNonzeroHalfmove,
    /// S8: the two kings stand on adjacent squares.
    KingsAdjacent,
}

impl core::fmt::Display for LegalityRule {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::WrongKingCount => "each side must have exactly one king",
            Self::PawnOnBackRank => "a pawn stands on rank 1 or rank 8",
            Self::TooManyPieces => "a side has more than 8 pawns or more than 16 pieces",
            Self::SideNotToMoveInCheck => "the side not to move is in check",
            Self::CastlingPiecesNotHome => {
                "a castling right is recorded without its king and rook on their home squares"
            }
            Self::EnPassantInconsistent => {
                "the en passant target does not follow a double pawn push"
            }
            Self::EnPassantNotCapturable => "no pawn can capture onto the en passant target",
            Self::EnPassantWithNonzeroHalfmove => {
                "an en passant target requires a halfmove clock of 0"
            }
            Self::KingsAdjacent => "the kings stand on adjacent squares",
        })
    }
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
    /// The main position key, maintained incrementally (D-10, D-11).
    key: Key,
    /// The pawn-structure key, maintained incrementally.
    pawn_key: PawnKey,
    /// The material key, maintained incrementally.
    material_key: MaterialKey,
    /// Each colour's non-pawn key, maintained incrementally.
    non_pawn_keys: [NonPawnKey; 2],
    /// How many of each kind each side has, indexed by colour then kind.
    material_counts: [[u8; 6]; 2],
}

/// What [`Position::restore`] puts back: everything but the pieces.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Restored {
    pub(crate) side_to_move: Color,
    pub(crate) castling: CastlingRights,
    pub(crate) en_passant: Option<Square>,
    pub(crate) halfmove_clock: u16,
    pub(crate) fullmove_number: u16,
    pub(crate) key: Key,
    pub(crate) pawn_key: PawnKey,
    pub(crate) material_key: MaterialKey,
    pub(crate) non_pawn_keys: [NonPawnKey; 2],
}

impl Position {
    /// An empty board with White to move, no castling rights, and the move counters at their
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
            key: EMPTY_KEY,
            pawn_key: PawnKey::EMPTY,
            material_key: MaterialKey::EMPTY_BOARD,
            non_pawn_keys: [NonPawnKey::EMPTY; 2],
            material_counts: [[0; 6]; 2],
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

        position.set_castling(CastlingRights::ALL);
        position
    }

    /// Places `piece` on `square`, updating both representations and every derived field.
    ///
    /// Any piece already on the square is removed first, so this is total rather than
    /// conditional on the square being free.
    ///
    /// The Zobrist and material updates live here rather than in make/unmake, and that is the
    /// design decision the rest of S1.7 rests on: every construction path in the crate —
    /// [`Position::startpos`], the FEN parser, the EPD parser — reaches a position through
    /// `put`, so every key and the material counts come out right with no second code
    /// path and no "remember to refresh" step for a future caller to forget.
    pub(crate) fn put(&mut self, square: Square, piece: Piece) {
        self.put_with::<true>(square, piece);
    }

    /// [`Position::put`], leaving the keys alone: for unmake, which restores them whole
    /// with [`Position::restore`].
    pub(crate) fn put_unhashed(&mut self, square: Square, piece: Piece) {
        self.put_with::<false>(square, piece);
    }

    /// [`Position::put`], updating the keys only if `HASH`.
    fn put_with<const HASH: bool>(&mut self, square: Square, piece: Piece) {
        self.remove_with::<HASH>(square);

        self.piece_bb[piece.color.index()] = self.piece_bb[piece.color.index()].set(square);
        self.piece_bb[KIND_BASE + piece.kind.index()] =
            self.piece_bb[KIND_BASE + piece.kind.index()].set(square);
        self.mailbox[usize::from(square.index())] = Some(piece);

        let count = self.material_counts[piece.color.index()][piece.kind.index()];
        if HASH {
            self.key = self.key.toggle_piece(piece, square);
            self.toggle_structure(piece, square);
            self.material_key = self
                .material_key
                .toggle_count(piece, count)
                .toggle_count(piece, count + 1);
        }
        self.material_counts[piece.color.index()][piece.kind.index()] = count + 1;
    }

    /// Moves `piece` from `from` to the empty square `to`: make and unmake's path for a piece
    /// that neither captures nor changes kind. Equivalent to [`Position::remove`] then
    /// [`Position::put`], without touching the material key or counts, which a move leaves as
    /// they were: one XOR of both squares into each of the piece's two bitboards, two mailbox
    /// writes and the key toggles.
    pub(crate) fn move_piece(&mut self, from: Square, to: Square, piece: Piece) {
        self.move_piece_with::<true>(from, to, piece);
    }

    /// [`Position::move_piece`], leaving the keys alone: for unmake ([`Position::restore`]).
    pub(crate) fn move_piece_unhashed(&mut self, from: Square, to: Square, piece: Piece) {
        self.move_piece_with::<false>(from, to, piece);
    }

    /// [`Position::move_piece`], updating the keys only if `HASH`.
    fn move_piece_with<const HASH: bool>(&mut self, from: Square, to: Square, piece: Piece) {
        debug_assert_eq!(self.piece_at(from), Some(piece), "no {piece:?} on {from:?}");
        debug_assert!(self.piece_at(to).is_none(), "{to:?} is occupied");
        let mask = Bitboard::from_square(from) | Bitboard::from_square(to);
        self.piece_bb[piece.color.index()] ^= mask;
        self.piece_bb[KIND_BASE + piece.kind.index()] ^= mask;
        self.mailbox[usize::from(from.index())] = None;
        self.mailbox[usize::from(to.index())] = Some(piece);
        if !HASH {
            return;
        }
        self.key = self.key.toggle_piece(piece, from).toggle_piece(piece, to);
        self.toggle_structure(piece, from);
        self.toggle_structure(piece, to);
    }

    /// Adds or removes `piece` on `square` in the pawn key or its colour's non-pawn key.
    fn toggle_structure(&mut self, piece: Piece, square: Square) {
        if piece.kind == PieceKind::Pawn {
            self.pawn_key = self.pawn_key.toggle_pawn(piece.color, square);
        } else {
            let key = &mut self.non_pawn_keys[piece.color.index()];
            *key = key.toggle_piece(piece, square);
        }
    }

    /// Lifts whatever stands on `square` off the board, returning it.
    ///
    /// The exact inverse of [`Position::put`] on every field, which is what makes the whole
    /// make/unmake sequence an XOR involution — see `movegen::make`.
    pub(crate) fn remove(&mut self, square: Square) -> Option<Piece> {
        self.remove_with::<true>(square)
    }

    /// [`Position::remove`], leaving the keys alone: for unmake ([`Position::restore`]).
    pub(crate) fn remove_unhashed(&mut self, square: Square) -> Option<Piece> {
        self.remove_with::<false>(square)
    }

    /// [`Position::remove`], updating the keys only if `HASH`.
    fn remove_with<const HASH: bool>(&mut self, square: Square) -> Option<Piece> {
        let index = usize::from(square.index());
        let piece = self.mailbox[index]?;

        let mask = Bitboard::from_square(square);
        self.piece_bb[piece.color.index()] -= mask;
        self.piece_bb[KIND_BASE + piece.kind.index()] -= mask;
        self.mailbox[index] = None;

        let count = self.material_counts[piece.color.index()][piece.kind.index()];
        // The count cannot be zero while the mailbox holds the piece, and `assert_consistent`
        // is what proves that rather than this line. `saturating_sub` keeps a corrupted count
        // from turning into a panic inside make/unmake, which rec 3.1 puts off limits.
        debug_assert!(count > 0, "material count disagrees with the mailbox");
        let next = count.saturating_sub(1);
        if HASH {
            self.key = self.key.toggle_piece(piece, square);
            self.toggle_structure(piece, square);
            self.material_key = self
                .material_key
                .toggle_count(piece, count)
                .toggle_count(piece, next);
        }
        self.material_counts[piece.color.index()][piece.kind.index()] = next;

        Some(piece)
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

    /// Every occupied square, of either colour.
    #[must_use]
    pub const fn occupied(&self) -> Bitboard {
        Bitboard::from_bits(self.by_color(Color::White).bits() | self.by_color(Color::Black).bits())
    }

    /// The square `color`'s king stands on.
    ///
    /// Every position the crate builds has exactly one king a side — FEN rule S1 at the parser,
    /// then legal play — so this is total rather than fallible: on a board with no king of that
    /// colour, which nothing outside a test constructs, it answers a1 instead of panicking, and
    /// debug builds assert the count.
    #[must_use]
    pub fn king_square(&self, color: Color) -> Square {
        let mut kings = self.pieces(color, PieceKind::King);
        debug_assert_eq!(kings.count(), 1, "{color:?} must have exactly one king");
        kings.pop_lsb().unwrap_or(Square::A1)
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

    /// The main position key (D-11), maintained incrementally.
    #[must_use]
    pub const fn key(&self) -> Key {
        self.key
    }

    /// The pawn-structure key.
    #[must_use]
    pub const fn pawn_key(&self) -> PawnKey {
        self.pawn_key
    }

    /// The material key.
    #[must_use]
    pub const fn material_key(&self) -> MaterialKey {
        self.material_key
    }

    /// Each colour's non-pawn key, indexed by colour.
    pub(crate) const fn non_pawn_keys(&self) -> [NonPawnKey; 2] {
        self.non_pawn_keys
    }

    /// How many pieces of `kind` `color` has.
    #[must_use]
    pub const fn count(&self, color: Color, kind: PieceKind) -> u8 {
        self.material_counts[color.index()][kind.index()]
    }

    /// The game phase, `min(24, N + B + 2R + 4Q)` over both sides.
    ///
    /// Derived on every call from the incremental counts and never stored — D-10 rejects a
    /// stored phase field outright, because it "buys nothing and adds an inverse to get
    /// wrong". Four multiply-adds is the whole cost.
    #[must_use]
    pub fn phase(&self) -> u32 {
        let mut phase = 0;
        for color in Color::ALL {
            for (kind, weight) in PHASE_WEIGHTS {
                phase += weight * u32::from(self.count(color, kind));
            }
        }
        phase.min(MAX_PHASE)
    }

    /// The colour-flipped position: ranks flipped, colours swapped, castling rights swapped
    /// between the sides, the en passant square flipped with them, and the other side to move.
    ///
    /// D-28's symmetry test rests on this. Scores are side-to-move relative, so a symmetric
    /// evaluation gives `eval(pos) == eval(pos.mirror())` exactly. Castling and en passant are
    /// the two fields a placement-only mirror gets wrong (INVARIANT 26), which is why they are
    /// built here rather than left to the caller.
    #[must_use]
    pub fn mirror(&self) -> Self {
        let mut mirrored = Self::empty();
        for (index, slot) in self.mailbox.iter().enumerate() {
            if let Some(piece) = slot {
                let square = Square::from_u6(u8::try_from(index).unwrap_or(0)).flip_rank();
                mirrored.put(square, Piece::new(piece.color.opposite(), piece.kind));
            }
        }
        // WHITE_KING/WHITE_QUEEN are the high pair of bits and BLACK_KING/BLACK_QUEEN the low
        // pair, in the same order, so swapping the pairs swaps the sides.
        let bits = self.castling.bits();
        mirrored.set_castling(CastlingRights::from_bits(
            (bits >> 2) | ((bits & 0b11) << 2),
        ));
        mirrored.set_side_to_move(self.side_to_move.opposite());
        mirrored.set_move_counters(self.halfmove_clock, self.fullmove_number);
        // Set last: the en-passant key contribution depends on the board and the side to move.
        mirrored.set_en_passant(self.en_passant.map(Square::flip_rank));
        mirrored
    }

    /// Sets the side to move, updating the key.
    ///
    /// See [`Position::set_en_passant`] for why this may not be called while an en-passant
    /// target is set.
    pub(crate) fn set_side_to_move(&mut self, color: Color) {
        debug_assert!(
            self.en_passant.is_none(),
            "the side to move may not change while an en-passant target is set"
        );
        if self.side_to_move != color {
            self.side_to_move = color;
            self.key = self.key.toggle_side_to_move();
        }
    }

    /// Sets the castling rights, updating the key.
    ///
    /// Two XORs whatever the change, because the table holds one word per four-bit mask.
    pub(crate) fn set_castling(&mut self, castling: CastlingRights) {
        // Most moves keep the rights, and toggling the same rights out and in is a no-op.
        if castling == self.castling {
            return;
        }
        self.key = self
            .key
            .toggle_castling(self.castling)
            .toggle_castling(castling);
        self.castling = castling;
    }

    /// Sets the en passant target square, updating the key if — and only if — the target is
    /// one a pseudo-legal capture can actually reach.
    ///
    /// # The ordering rule
    ///
    /// INVARIANT 9 makes the key's en-passant contribution a function of the *target, the side
    /// to move and the board* rather than of the target alone, so this method toggles the old
    /// contribution out and the new one in under whatever board it is called against. That is
    /// correct exactly as long as the board and the side to move never change while a target
    /// is set — so the discipline, stated once and asserted in the two methods it constrains,
    /// is: **the en-passant square is cleared first and set last, around every board or
    /// side-to-move change.** `movegen::make` is written to that order, and the FEN and EPD
    /// parsers already read the field last.
    ///
    /// The target itself is stored unconditionally, following `docs/fen.md` §5.3's original
    /// convention (recorded after every double push, capturable or not) — that is what
    /// round-trips through FEN serialization. INVARIANT 9 governs the *hashing*, not the
    /// storage, which is precisely why the two are allowed to differ.
    pub(crate) fn set_en_passant(&mut self, square: Option<Square>) {
        // Clearing a target that isn't set, as make does first on most moves, changes nothing.
        if square.is_none() && self.en_passant.is_none() {
            return;
        }
        if let Some(file) = self.hashed_en_passant_file() {
            self.key = self.key.toggle_en_passant_file(file);
        }
        self.en_passant = square;
        if let Some(file) = self.hashed_en_passant_file() {
            self.key = self.key.toggle_en_passant_file(file);
        }
    }

    /// The file the main key hashes for the current en-passant target, if it hashes one.
    ///
    /// INVARIANT 9: the file is hashed **only when a pseudo-legal en-passant capture actually
    /// exists**, because hashing it unconditionally gives otherwise-identical positions
    /// different keys and silently loses every transposition between them.
    ///
    /// Decided by a pawn-shift test over [`shift`](super::shift) and not by a call into
    /// `movegen::attacks`: D-11 records that distinction as a blocker boundary, so that
    /// make/unmake does not wait on the attack generator. A test in `movegen::make` asserts
    /// the two agree, which D-11 also asks for by name.
    fn hashed_en_passant_file(&self) -> Option<super::File> {
        let target = Bitboard::from_square(self.en_passant?);
        // The capturing pawn stands one rank *behind* the target from the mover's point of
        // view: a White capture onto rank 6 comes from rank 5, so shift the target south.
        let origins = match self.side_to_move {
            Color::White => south_east(target) | south_west(target),
            Color::Black => north_east(target) | north_west(target),
        };
        if (origins & self.pieces(self.side_to_move, PieceKind::Pawn)).is_empty() {
            None
        } else {
            self.en_passant.map(Square::file)
        }
    }

    /// Sets the move counters: the halfmove clock and the fullmove number.
    pub(crate) const fn set_move_counters(&mut self, halfmove_clock: u16, fullmove_number: u16) {
        self.halfmove_clock = halfmove_clock;
        self.fullmove_number = fullmove_number;
    }

    /// Sets the state a move can't take back by moving pieces, keys included, as unmake found
    /// it in its token: no key is recomputed or toggled. The pieces must already stand where
    /// they did, moved by the `_unhashed` primitives, or the keys describe another board, which
    /// `assert_consistent` catches in debug builds (D-9, amended 2026-12-02).
    pub(crate) const fn restore(&mut self, state: Restored) {
        self.side_to_move = state.side_to_move;
        self.castling = state.castling;
        self.en_passant = state.en_passant;
        self.halfmove_clock = state.halfmove_clock;
        self.fullmove_number = state.fullmove_number;
        self.key = state.key;
        self.pawn_key = state.pawn_key;
        self.material_key = state.material_key;
        self.non_pawn_keys = state.non_pawn_keys;
    }
}

/// The legality rules (`docs/fen.md` S1–S8) that are decidable from the position alone.
///
/// Rule S4 — the side not to move must not be in check — is **absent from this module by
/// design**: deciding it needs attack generation, and under D-5's layering `board` may not
/// read `movegen`. It is applied by `notation::fen`, which sits above both.
///
/// That is why the rules arrive here in two groups rather than one function. `docs/fen.md`
/// requires the rules checked in order, reporting the first failure, and S4 falls between them,
/// so the caller sequences S1–S3, then S4, then S5–S8. Collapsing these two into one would
/// silently report S5 for a record whose real problem is S4.
impl Position {
    /// S1–S3: the rules about which pieces stand on the board: one king a side, no pawn on a
    /// back rank, and no more pieces than a game can have.
    ///
    /// # Errors
    ///
    /// Returns the first of S1, S2 or S3 the position violates.
    pub(crate) fn check_piece_rules(&self) -> Result<(), LegalityRule> {
        self.check_king_count()?;
        self.check_pawns_off_back_ranks()?;
        self.check_piece_counts()
    }

    /// S5–S8: the castling rights, the en passant target and the halfmove clock agree with the
    /// board, and the kings are not adjacent.
    ///
    /// `en_passant_must_be_capturable` selects `docs/fen.md` §5.3's second convention, under
    /// which S6 also requires that a pawn be able to make the capture. It is part of S6, so it
    /// is decided before S7 and S8 and §12's first-failure order holds.
    ///
    /// # Errors
    ///
    /// Returns the first of S5 through S8 the position violates.
    pub(crate) fn check_castling_en_passant_and_king_rules(
        &self,
        en_passant_must_be_capturable: bool,
    ) -> Result<(), LegalityRule> {
        self.check_castling_rights()?;
        self.check_en_passant(en_passant_must_be_capturable)?;
        self.check_halfmove_clock_with_en_passant()?;
        self.check_kings_not_adjacent()
    }

    /// S1: exactly one king per side.
    fn check_king_count(&self) -> Result<(), LegalityRule> {
        for color in Color::ALL {
            if self.pieces(color, PieceKind::King).count() != 1 {
                return Err(LegalityRule::WrongKingCount);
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
                return Err(LegalityRule::TooManyPieces);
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
                return Err(LegalityRule::CastlingPiecesNotHome);
            }
        }
        Ok(())
    }

    /// S6: the en passant target, the pushing pawn's origin, and the pawn itself. With
    /// `must_be_capturable`, also a pawn of the side to move that can capture onto the target.
    fn check_en_passant(&self, must_be_capturable: bool) -> Result<(), LegalityRule> {
        let Some(target) = self.en_passant else {
            return Ok(());
        };
        let index = target.index();

        // The target sits on rank 6 after Black's push and rank 3 after White's.
        let (origin, pawn_square, mover) = match target.rank().index() {
            5 => (index + 8, index - 8, Color::Black),
            2 => (index - 8, index + 8, Color::White),
            _ => return Err(LegalityRule::EnPassantInconsistent),
        };

        // Both indices are derived from a square already known to be on rank 3 or 6,
        // so they land in 8..56. `from_u6` keeps that total without a panicking index
        // or an `expect` the crate's lint rules forbid outside tests (rec 1.2).
        if self.piece_at(target).is_some()
            || self.piece_at(Square::from_u6(origin)).is_some()
            || self.piece_at(Square::from_u6(pawn_square))
                != Some(Piece::new(mover, PieceKind::Pawn))
        {
            return Err(LegalityRule::EnPassantInconsistent);
        }
        // "A capture is available" is exactly the predicate the key hashes the file under
        // (INVARIANT 9), so this convention reuses it rather than restating it.
        if must_be_capturable && self.hashed_en_passant_file().is_none() {
            return Err(LegalityRule::EnPassantNotCapturable);
        }
        Ok(())
    }

    /// S7: an en passant target implies the previous move was a pawn advance, which resets
    /// the halfmove clock.
    fn check_halfmove_clock_with_en_passant(&self) -> Result<(), LegalityRule> {
        if self.halfmove_clock != 0 && self.en_passant.is_some() {
            return Err(LegalityRule::EnPassantWithNonzeroHalfmove);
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

/// D-10's obligation: every incrementally maintained field can be recomputed from scratch.
impl Position {
    /// Every derived field, recomputed from the mailbox alone.
    ///
    /// The mailbox is the source of truth here rather than the bitboards, so this is genuinely
    /// independent of the path make/unmake takes: that path is a sequence of XOR toggles, this
    /// is a walk. `assert_consistent` compares the two.
    #[cfg(debug_assertions)]
    fn derived_state(&self) -> (Key, PawnKey, [NonPawnKey; 2], MaterialKey, [[u8; 6]; 2]) {
        let mut key = Key::EMPTY;
        let mut pawn_key = PawnKey::EMPTY;
        let mut non_pawn_keys = [NonPawnKey::EMPTY; 2];
        let mut counts = [[0u8; 6]; 2];

        for square in Square::ALL {
            let Some(piece) = self.piece_at(square) else {
                continue;
            };
            key = key.toggle_piece(piece, square);
            if piece.kind == PieceKind::Pawn {
                pawn_key = pawn_key.toggle_pawn(piece.color, square);
            } else {
                let key = &mut non_pawn_keys[piece.color.index()];
                *key = key.toggle_piece(piece, square);
            }
            counts[piece.color.index()][piece.kind.index()] += 1;
        }

        if self.side_to_move == Color::Black {
            key = key.toggle_side_to_move();
        }
        key = key.toggle_castling(self.castling);
        if let Some(file) = self.hashed_en_passant_file() {
            key = key.toggle_en_passant_file(file);
        }

        let material_key = MaterialKey::from_counts(counts);
        (key, pawn_key, non_pawn_keys, material_key, counts)
    }

    /// Checks every redundant and incremental field against a from-scratch recompute.
    ///
    /// INVARIANT 8 requires this of every incrementally maintained field, and rec 3.2 requires
    /// it be **one** function rather than asserts scattered through make/unmake: one place to
    /// extend when D-10's piece-square accumulator or D-25's NNUE accumulator arrives, and one
    /// thing for S1.10's authoritative perft mode to switch on.
    ///
    /// # What it deliberately does not check
    ///
    /// Reachability and sanity. Tests build boards no game reaches — a king the side to move
    /// could capture, material no promotion explains — and generate from them. A position that
    /// could not arise in a game is not an inconsistent one.
    #[cfg(debug_assertions)]
    pub(crate) fn assert_consistent(&self) {
        for square in Square::ALL {
            let mailbox = self.piece_at(square);
            let boards = Color::ALL.into_iter().find_map(|color| {
                if !self.by_color(color).contains(square) {
                    return None;
                }
                PieceKind::ALL
                    .into_iter()
                    .find(|&kind| self.by_kind(kind).contains(square))
                    .map(|kind| Piece::new(color, kind))
            });
            assert_eq!(
                mailbox, boards,
                "bitboards and mailbox disagree on {square:?}"
            );
        }

        assert!(
            (self.by_color(Color::White) & self.by_color(Color::Black)).is_empty(),
            "a square is occupied by both colours"
        );

        let (key, pawn_key, non_pawn_keys, material_key, counts) = self.derived_state();
        assert_eq!(self.key, key, "the main key is stale");
        assert_eq!(self.pawn_key, pawn_key, "the pawn key is stale");
        assert_eq!(self.non_pawn_keys, non_pawn_keys, "a non-pawn key is stale");
        assert_eq!(self.material_key, material_key, "the material key is stale");
        assert_eq!(
            self.material_counts, counts,
            "the material counts are stale"
        );
    }

    /// Desynchronizes the mailbox from the bitboards, to prove `assert_consistent` is not
    /// vacuous.
    #[cfg(test)]
    pub(crate) fn corrupt_mailbox(&mut self, square: Square) {
        self.mailbox[usize::from(square.index())] = None;
    }

    /// Corrupts the main key, for the same reason.
    #[cfg(test)]
    pub(crate) fn corrupt_key(&mut self) {
        self.key = self.key.toggle_side_to_move();
    }

    /// Corrupts a material count, for the same reason.
    #[cfg(test)]
    pub(crate) fn corrupt_material_count(&mut self, color: Color, kind: PieceKind) {
        self.material_counts[color.index()][kind.index()] += 1;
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
        // side to move, castling rights, both move counters.
        assert_eq!(
            Position::startpos(),
            fen::parse(fen::STARTING_POSITION).expect("the starting FEN is valid")
        );
    }

    #[test]
    fn the_king_squares_and_occupancy_are_read_from_the_board() {
        let start = Position::startpos();
        assert_eq!(start.king_square(Color::White), Square::E1);
        assert_eq!(start.king_square(Color::Black), Square::E8);
        // Ranks 1, 2, 7 and 8.
        assert_eq!(start.occupied(), Bitboard::from_bits(0xffff_0000_0000_ffff));

        let endgame = fen::parse("8/8/3k4/8/8/8/1K6/8 w - - 0 1").expect("valid record");
        assert_eq!(endgame.king_square(Color::White), Square::B2);
        assert_eq!(endgame.king_square(Color::Black), Square::D6);
        assert_eq!(
            endgame.occupied(),
            Bitboard::from_square(Square::B2) | Bitboard::from_square(Square::D6)
        );
    }

    #[test]
    fn mirror_matches_an_independent_reference() {
        // Expected records from python-chess's `Board.mirror()`, an implementation that shares
        // nothing with this one. The cases cover a capturable en passant target for each side
        // and asymmetric castling rights.
        let cases = [
            (
                fen::STARTING_POSITION,
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b KQkq - 0 1",
            ),
            (
                "r3k2r/pp1n1ppp/8/2pPp3/8/8/PPP2PPP/R3K1R1 w Qkq c6 0 12",
                "r3k1r1/ppp2ppp/8/8/2PpP3/8/PP1N1PPP/R3K2R b KQq c3 0 12",
            ),
            (
                "4k3/8/8/8/3pP3/8/8/4K2R b K e3 0 40",
                "4k2r/8/8/3Pp3/8/8/8/4K3 w k e6 0 40",
            ),
        ];
        for (record, expected) in cases {
            let position = fen::parse(record).expect("valid record");
            let mirrored = position.mirror();
            #[cfg(debug_assertions)]
            mirrored.assert_consistent();
            assert_eq!(fen::serialize(&mirrored), expected, "mirror of {record}");
            assert_eq!(
                mirrored,
                fen::parse(expected).expect("valid record"),
                "keys and counts of the mirror of {record}"
            );
            assert_eq!(
                mirrored.mirror(),
                position,
                "mirror is an involution: {record}"
            );
        }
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
        assert_eq!(start.check_piece_rules(), Ok(()));
        assert_eq!(
            start.check_castling_en_passant_and_king_rules(false),
            Ok(())
        );
        assert_eq!(start.check_castling_en_passant_and_king_rules(true), Ok(()));
    }

    /// The pair of records INVARIANT 9 is about: identical boards, one with an en-passant
    /// target recorded and one without.
    const NO_CAPTURER: (&str, &str) = (
        "rnbqkbnr/ppp1pppp/8/3p4/8/8/PPPPPPPP/RNBQKBNR w KQkq d6 0 3",
        "rnbqkbnr/ppp1pppp/8/3p4/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 3",
    );
    /// The same pair, with a white pawn on e5 that can actually take on d6.
    const WITH_CAPTURER: (&str, &str) = (
        "rnbqkbnr/ppp1pppp/8/3pP3/8/8/PPPP1PPP/RNBQKBNR w KQkq d6 0 3",
        "rnbqkbnr/ppp1pppp/8/3pP3/8/8/PPPP1PPP/RNBQKBNR w KQkq - 0 3",
    );

    fn parse(record: &str) -> Position {
        fen::parse(record).expect("a valid record")
    }

    /// Parses without the legality rules, for the deliberately illegal boards below — an empty board and
    /// a nine-queens-a-side one are exactly the positions `assert_consistent` must accept and
    /// the legality rules must not.
    fn parse_illegal(record: &str) -> Position {
        fen::parse_well_formed(record, fen::ParseOptions::default())
            .expect("a syntactically valid record")
            .assume_legal()
    }

    #[test]
    fn the_en_passant_file_is_hashed_only_when_a_capture_exists() {
        // INVARIANT 9. Hashing the file unconditionally would make the first pair differ,
        // which is exactly the silent loss of transpositions D-11 calls a bug rather than a
        // nicety: two positions that are the same position for search purposes, under two
        // different keys.
        let (target, none) = NO_CAPTURER;
        assert_eq!(parse(target).key(), parse(none).key());

        let (target, none) = WITH_CAPTURER;
        assert_ne!(parse(target).key(), parse(none).key());
    }

    #[test]
    fn the_en_passant_square_is_stored_whether_or_not_it_is_hashed() {
        // The key and the field answer different questions: `docs/fen.md` §5.3's original
        // convention records the square after every double push, and it has to survive a FEN
        // round-trip even when no capture is available to hash it.
        let (target, _) = NO_CAPTURER;
        let position = parse(target);
        assert_eq!(position.en_passant(), Some(Square::D6));
        assert_eq!(fen::serialize(&position), target);
    }

    // `assert_consistent` exists only with debug assertions on; an optimized test build
    // (`cargo test --release`, the T1 perft tier) compiles this out rather than failing.
    #[cfg(debug_assertions)]
    #[test]
    fn every_construction_path_leaves_a_consistent_position() {
        let records = [
            fen::STARTING_POSITION,
            NO_CAPTURER.0,
            WITH_CAPTURER.0,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "8/8/8/8/8/8/8/8 w - - 0 1",
        ];
        for record in records {
            parse_illegal(record).assert_consistent();
        }
        Position::empty().assert_consistent();
        Position::startpos().assert_consistent();
    }

    // `assert_consistent` exists only with debug assertions on; an optimized test build
    // (`cargo test --release`, the T1 perft tier) compiles this out rather than failing.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "bitboards and mailbox disagree")]
    fn assert_consistent_catches_a_desynchronized_mailbox() {
        let mut position = Position::startpos();
        position.corrupt_mailbox(Square::E2);
        position.assert_consistent();
    }

    // `assert_consistent` exists only with debug assertions on; an optimized test build
    // (`cargo test --release`, the T1 perft tier) compiles this out rather than failing.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "the main key is stale")]
    fn assert_consistent_catches_a_stale_key() {
        let mut position = Position::startpos();
        position.corrupt_key();
        position.assert_consistent();
    }

    // `assert_consistent` exists only with debug assertions on; an optimized test build
    // (`cargo test --release`, the T1 perft tier) compiles this out rather than failing.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "the material counts are stale")]
    fn assert_consistent_catches_a_stale_material_count() {
        let mut position = Position::startpos();
        position.corrupt_material_count(Color::White, PieceKind::Knight);
        position.assert_consistent();
    }

    #[test]
    fn material_counts_and_phase_track_the_board() {
        let start = Position::startpos();
        for color in Color::ALL {
            assert_eq!(start.count(color, PieceKind::Pawn), 8);
            assert_eq!(start.count(color, PieceKind::Knight), 2);
            assert_eq!(start.count(color, PieceKind::Bishop), 2);
            assert_eq!(start.count(color, PieceKind::Rook), 2);
            assert_eq!(start.count(color, PieceKind::Queen), 1);
            assert_eq!(start.count(color, PieceKind::King), 1);
        }
        assert_eq!(start.phase(), MAX_PHASE);
        assert_eq!(Position::empty().phase(), 0);

        // A bare-kings-plus-pawns ending: pawns carry no phase weight at all.
        let pawns = parse_illegal("4k3/pppppppp/8/8/8/8/PPPPPPPP/4K3 w - - 0 1");
        assert_eq!(pawns.phase(), 0);

        // Nine queens a side would be 72 unclamped; the formula is capped.
        let queens = parse_illegal("qqqqkqqq/qqqqqqqq/8/8/8/8/QQQQQQQQ/QQQQKQQQ w - - 0 1");
        assert_eq!(queens.phase(), MAX_PHASE);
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
