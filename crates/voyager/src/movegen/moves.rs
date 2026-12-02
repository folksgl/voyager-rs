//! The packed 16-bit move, its flag vocabulary, and the per-ply move list.
//!
//! # Layout
//!
//! D-13 fixes the representation: `from` (6 bits), `to` (6 bits), `flag` (4 bits), packed
//! into one `u16`.
//!
//! ```text
//!   15        12 11         6 5          0
//!  +------------+------------+------------+
//!  |    flag    |     to     |    from    |
//!  +------------+------------+------------+
//! ```
//!
//! Sixteen bits is what the consumers want rather than what is convenient here: D-19 budgets
//! 16 bits for the transposition table's best-move field, and D-21's killer, countermove and
//! continuation tables are large enough that doubling the element size is real memory. The
//! moving and captured pieces are deliberately *not* stored — they are one array load from
//! D-6's mailbox, which is a large part of what that mailbox is for.
//!
//! # Flags
//!
//! The flag nibble is the standard layout, in which bit 3 marks a promotion, bit 2 marks a
//! capture, and the low two bits name the promotion piece. That is what makes
//! [`Move::is_capture`] and [`Move::is_promotion`] single-bit tests, which matters because
//! D-21 evaluates them on every move it scores.
//!
//! | Code | Flag | Capture | Promotion |
//! | --- | --- | --- | --- |
//! | 0 | quiet | | |
//! | 1 | double pawn push | | |
//! | 2 | king-side castle | | |
//! | 3 | queen-side castle | | |
//! | 4 | capture | yes | |
//! | 5 | en-passant capture | yes | |
//! | 6, 7 | reserved | yes | |
//! | 8–11 | promotion to N, B, R, Q | | yes |
//! | 12–15 | promotion-capture to N, B, R, Q | yes | yes |
//!
//! Codes 6 and 7 carry no meaning. They exist as named variants because
//! [`MoveFlag::from_bits`] must be total — a four-bit field has sixteen inhabitants whether
//! or not the generator produces them all — and because a `match` over [`MoveFlag`] should
//! not need a wildcard arm to compile. The bit layout makes them read as captures; movegen
//! never emits one, and S1.8 asserts as much.
//!
//! # Spelling
//!
//! [`Display`](std::fmt::Display) and [`FromStr`] implement the **pure** spelling of
//! `docs/uci.md` §3.1 — origin square, destination square, optional promotion character —
//! which is exactly what the sixteen bits determine on their own. Castling spells as the
//! king's own move, `e1g1` and `e1c1`, never `e1h1` (INVARIANT 34; D-3 excluded the Chess960
//! spelling that would need the rook's square).
//!
//! What is deliberately absent is **position-aware resolution**: deciding that the token
//! `e1g1` names a castle rather than a king step, or that `e5d6` is an en-passant capture,
//! requires the position and belongs to `uci::command` at S2.1, beside its only caller
//! (rec 2.2). Parsing here yields [`MoveFlag::Quiet`] or a plain promotion flag; the caller
//! upgrades it. The consequence worth stating plainly is that a parsed move is a *spelling*,
//! not yet a legal move, and nothing in this module claims otherwise.
//!
//! ```
//! use voyager::movegen::Move;
//!
//! let m: Move = "e7e8q".parse().unwrap();
//! assert_eq!(m.to_string(), "e7e8q");
//! assert!(m.is_promotion());
//! ```

use std::fmt;
use std::str::FromStr;

use thiserror::Error;

use crate::board::{File, PieceKind, Rank, Square};

const _: () = assert!(size_of::<Move>() == 2);
const _: () = assert!(size_of::<[Move; CAPACITY]>() == 512);

/// Bit offset of the destination-square field.
///
/// Named rather than written as a literal shift so INVARIANT 7's grep stays as narrow as it
/// is today: that gate looks for a bare *direction* shift over D-8's board mapping, and a
/// bit-field offset is a different thing that happens to share a spelling. Naming it costs
/// nothing and says what the number is, which the bare shift does not.
const TO_SHIFT: u32 = 6;
/// Bit offset of the flag field.
const FLAG_SHIFT: u32 = 12;
/// A six-bit square field.
const SQUARE_MASK: u16 = 0b11_1111;

/// Bit 2 of the flag nibble: this move captures.
const CAPTURE_BIT: u8 = 0b0100;
/// Bit 3 of the flag nibble: this move promotes.
const PROMOTION_BIT: u8 = 0b1000;
/// The low two bits of the flag nibble: which piece a promotion becomes.
const PROMOTION_PIECE_MASK: u8 = 0b0011;
/// The whole flag nibble.
const FLAG_MASK: u8 = 0b1111;

/// The promotion targets, in the order the low two flag bits name them.
const PROMOTION_KINDS: [PieceKind; 4] = [
    PieceKind::Knight,
    PieceKind::Bishop,
    PieceKind::Rook,
    PieceKind::Queen,
];

/// The promotion characters, in the same order as [`PROMOTION_KINDS`].
///
/// One ordering written twice and pinned by a test, so the character a move prints and the
/// piece it becomes cannot drift apart.
const PROMOTION_CHARS: [u8; 4] = *b"nbrq";

/// The nullmove token of `docs/uci.md` §3.1.
const NULLMOVE: &str = "0000";

/// What kind of move this is, decoded from the four flag bits.
///
/// The enum exists for dispatch, not for storage — [`Move`] keeps the nibble. Its value is
/// that make/unmake matches on it exhaustively, which turns a forgotten en-passant or
/// castling arm from a perft mismatch at depth 4 into a compile error (rec 1.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MoveFlag {
    /// A non-capturing, non-promoting move.
    Quiet = 0,
    /// A pawn's two-square first move, which creates an en-passant target.
    DoublePawnPush = 1,
    /// King-side castling, spelled as the king's move to g1 or g8.
    KingCastle = 2,
    /// Queen-side castling, spelled as the king's move to c1 or c8.
    QueenCastle = 3,
    /// An ordinary capture.
    Capture = 4,
    /// An en-passant capture, where the captured pawn is not on the destination square.
    EnPassant = 5,
    /// Unused code 6. Never produced by move generation; see the module documentation.
    Reserved6 = 6,
    /// Unused code 7. Never produced by move generation; see the module documentation.
    Reserved7 = 7,
    /// Promotion to a knight.
    KnightPromotion = 8,
    /// Promotion to a bishop.
    BishopPromotion = 9,
    /// Promotion to a rook.
    RookPromotion = 10,
    /// Promotion to a queen.
    QueenPromotion = 11,
    /// A capture that promotes to a knight.
    KnightPromotionCapture = 12,
    /// A capture that promotes to a bishop.
    BishopPromotionCapture = 13,
    /// A capture that promotes to a rook.
    RookPromotionCapture = 14,
    /// A capture that promotes to a queen.
    QueenPromotionCapture = 15,
}

impl MoveFlag {
    /// Every flag, indexed by its own code.
    ///
    /// This table is what makes [`MoveFlag::from_bits`] total without a wildcard arm: the
    /// index is masked into range, so decoding cannot panic and cannot silently swallow a
    /// mistake the way a `_ => Quiet` arm would.
    pub const ALL: [Self; 16] = [
        Self::Quiet,
        Self::DoublePawnPush,
        Self::KingCastle,
        Self::QueenCastle,
        Self::Capture,
        Self::EnPassant,
        Self::Reserved6,
        Self::Reserved7,
        Self::KnightPromotion,
        Self::BishopPromotion,
        Self::RookPromotion,
        Self::QueenPromotion,
        Self::KnightPromotionCapture,
        Self::BishopPromotionCapture,
        Self::RookPromotionCapture,
        Self::QueenPromotionCapture,
    ];

    /// The flag's four-bit code.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self as u8
    }

    /// The flag named by the low four bits of `bits`, discarding the rest.
    ///
    /// Total by masking, for the same reason `Square::from_u6` is: the field is four bits
    /// wide, so every input names a variant and no caller needs an `unwrap`.
    #[must_use]
    pub fn from_bits(bits: u8) -> Self {
        Self::ALL[usize::from(bits & FLAG_MASK)]
    }

    /// Whether a move with this flag takes an enemy piece off the board.
    #[must_use]
    pub const fn is_capture(self) -> bool {
        self.bits() & CAPTURE_BIT != 0
    }

    /// Whether a move with this flag promotes a pawn.
    #[must_use]
    pub const fn is_promotion(self) -> bool {
        self.bits() & PROMOTION_BIT != 0
    }

    /// What the pawn becomes, or `None` if this flag does not promote.
    #[must_use]
    pub fn promotion(self) -> Option<PieceKind> {
        if self.is_promotion() {
            Some(PROMOTION_KINDS[usize::from(self.bits() & PROMOTION_PIECE_MASK)])
        } else {
            None
        }
    }
}

/// A move, packed into sixteen bits.
///
/// See the module documentation for the layout, the flag table and the spelling rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Move(u16);

impl Move {
    /// The absence of a move.
    ///
    /// This is the a1→a1 quiet encoding, which move generation can never produce because a
    /// move's origin and destination always differ. D-13 chose a sentinel over a
    /// `NonZeroU16` niche so [`Move::new`] stays infallible and `const`-constructible; the
    /// cost is that `NONE` is a bit pattern rather than a distinct type, so a caller reading
    /// it as a real move sees a1→a1 rather than a compile error.
    pub const NONE: Self = Self(0);

    /// Packs an origin, a destination and a flag into one move.
    // The two widening casts are exact — `Square::index` is six bits and `MoveFlag::bits` is
    // four — but `u16::from` is not a `const fn`, and dropping `const` to gain it would cost
    // D-13's const-constructibility for a conversion that cannot lose anything.
    #[allow(
        clippy::cast_lossless,
        reason = "u16::from is not const; both casts are widening"
    )]
    #[must_use]
    pub const fn new(from: Square, to: Square, flag: MoveFlag) -> Self {
        let from = from.index() as u16;
        let to = (to.index() as u16) << TO_SHIFT;
        let flag = (flag.bits() as u16) << FLAG_SHIFT;
        Self(from | to | flag)
    }

    /// The raw sixteen bits, for storage in a transposition-table entry.
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// A move from raw bits.
    ///
    /// Total: every `u16` decodes to some origin, destination and flag, which is what lets
    /// D-19 store a move in a table entry and read it back with no fallible step. It is not
    /// a claim that the result is legal or even that generation could produce it — D-19
    /// validates a move recovered from the table with `is_pseudo_legal` before playing it
    /// (INVARIANT 15).
    #[must_use]
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits)
    }

    /// The square the piece moves from.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the field is six bits wide, so the cast keeps all of it"
    )]
    #[must_use]
    pub const fn from(self) -> Square {
        Square::from_u6((self.0 & SQUARE_MASK) as u8)
    }

    /// The square the piece moves to.
    ///
    /// For castling this is the king's destination — g1/c1 or g8/c8 — never the rook's
    /// square. For an en-passant capture it is the square the pawn lands on, which is not
    /// where the captured pawn stands.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the field is six bits wide, so the cast keeps all of it"
    )]
    #[must_use]
    pub const fn to(self) -> Square {
        Square::from_u6(((self.0 >> TO_SHIFT) & SQUARE_MASK) as u8)
    }

    /// What kind of move this is.
    #[must_use]
    pub fn flag(self) -> MoveFlag {
        MoveFlag::from_bits(self.flag_bits())
    }

    /// Whether this move takes an enemy piece off the board.
    ///
    /// A single bit test rather than a decode — D-21 asks this of every move it scores.
    #[must_use]
    pub const fn is_capture(self) -> bool {
        self.flag_bits() & CAPTURE_BIT != 0
    }

    /// Whether this move promotes a pawn.
    #[must_use]
    pub const fn is_promotion(self) -> bool {
        self.flag_bits() & PROMOTION_BIT != 0
    }

    /// What the pawn becomes, or `None` if this move does not promote.
    #[must_use]
    pub fn promotion(self) -> Option<PieceKind> {
        self.flag().promotion()
    }

    /// The four flag bits, without decoding them to a [`MoveFlag`].
    #[allow(
        clippy::cast_possible_truncation,
        reason = "shifting a u16 down by 12 leaves four bits"
    )]
    const fn flag_bits(self) -> u8 {
        (self.0 >> FLAG_SHIFT) as u8 & FLAG_MASK
    }
}

/// Writes a square in the `a1` spelling `docs/uci.md` §3.1 defines.
///
/// Local to this codec rather than a `Display` impl on `Square`: under D-5's layering the
/// `board` module holds the vocabulary and the codecs hold the spellings, which is why
/// `notation::fen` writes its own en-passant square the same way.
fn write_square(square: Square, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let file = char::from(b'a' + square.file().index());
    let rank = char::from(b'1' + square.rank().index());
    write!(f, "{file}{rank}")
}

impl fmt::Display for Move {
    /// Writes the pure spelling: `e2e4`, `e7e8q`, or `0000` for [`Move::NONE`].
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if *self == Self::NONE {
            return f.write_str(NULLMOVE);
        }

        write_square(self.from(), f)?;
        write_square(self.to(), f)?;

        if self.is_promotion() {
            let piece = PROMOTION_CHARS[usize::from(self.flag_bits() & PROMOTION_PIECE_MASK)];
            write!(f, "{}", char::from(piece))?;
        }
        Ok(())
    }
}

/// Why a token could not be read as a move.
///
/// The single fallible surface Stage 1 adds (rec 3.1): generation, legality, make/unmake and
/// perft all return values. Every variant carries the byte offset it failed at, following
/// `notation::fen::error`'s convention so a caller can point at the offending character.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveParseError {
    /// The token was not four or five bytes long.
    #[error("a move token is 4 or 5 characters; found {found}")]
    WrongLength {
        /// How many bytes the token actually had.
        found: usize,
    },

    /// A file character outside `a`–`h`.
    #[error("byte {byte:#04x} at offset {offset} is not a file in a..h")]
    InvalidFile {
        /// Byte offset of the offending character.
        offset: usize,
        /// The offending byte.
        byte: u8,
    },

    /// A rank character outside `1`–`8`.
    #[error("byte {byte:#04x} at offset {offset} is not a rank in 1..8")]
    InvalidRank {
        /// Byte offset of the offending character.
        offset: usize,
        /// The offending byte.
        byte: u8,
    },

    /// A fifth character that is not `q`, `r`, `b` or `n`.
    #[error("byte {byte:#04x} at offset 4 is not a promotion piece (q, r, b or n)")]
    InvalidPromotion {
        /// The offending byte.
        byte: u8,
    },
}

/// Reads the square spelled by `bytes[offset]` and `bytes[offset + 1]`.
///
/// `checked_sub` before [`File::new`] is what makes this total for every byte: subtracting
/// `b'a'` from an uppercase or punctuation byte would otherwise underflow.
fn parse_square(bytes: &[u8], offset: usize) -> Result<Square, MoveParseError> {
    let file_byte = bytes[offset];
    let rank_byte = bytes[offset + 1];

    // Lowercase only. `docs/uci.md` §3.1 rule 2 makes `E2E4` invalid, and accepting it would
    // mean tolerating a token no conforming GUI sends.
    let file =
        file_byte
            .checked_sub(b'a')
            .and_then(File::new)
            .ok_or(MoveParseError::InvalidFile {
                offset,
                byte: file_byte,
            })?;
    let rank =
        rank_byte
            .checked_sub(b'1')
            .and_then(Rank::new)
            .ok_or(MoveParseError::InvalidRank {
                offset: offset + 1,
                byte: rank_byte,
            })?;

    Ok(Square::from_coords(file, rank))
}

impl FromStr for Move {
    type Err = MoveParseError;

    /// Reads the pure spelling of `docs/uci.md` §3.1.
    ///
    /// A four-character token yields [`MoveFlag::Quiet`] and a five-character one the
    /// matching plain promotion flag, because that is all the token determines. `0000` is
    /// the nullmove and yields [`Move::NONE`]; the spec's restriction of `0000` to the
    /// engine→GUI direction is a rule about *where* the token may appear, so it belongs to
    /// `uci::command` at S2.1 rather than to the grammar here.
    ///
    /// # Errors
    ///
    /// Returns [`MoveParseError`] when the token is the wrong length, or carries a byte the
    /// grammar does not permit at that position.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s == NULLMOVE {
            return Ok(Self::NONE);
        }

        let bytes = s.as_bytes();
        if bytes.len() != 4 && bytes.len() != 5 {
            return Err(MoveParseError::WrongLength { found: bytes.len() });
        }

        let from = parse_square(bytes, 0)?;
        let to = parse_square(bytes, 2)?;

        let flag = match bytes.get(4) {
            None => MoveFlag::Quiet,
            Some(&piece) => {
                let index = PROMOTION_CHARS
                    .iter()
                    .position(|&c| c == piece)
                    .ok_or(MoveParseError::InvalidPromotion { byte: piece })?;
                // The promotion flags are the four codes with bit 3 set, in PROMOTION_CHARS
                // order — which is why a test pins that ordering. `index` is 0..4, so the
                // conversion cannot fail and the fallback is unreachable.
                MoveFlag::from_bits(PROMOTION_BIT | u8::try_from(index).unwrap_or(0))
            }
        };

        Ok(Self::new(from, to, flag))
    }
}

/// D-15's bound on a **pseudo-legal** move list.
///
/// The often-quoted 218 is the maximum *legal* move count and is not the relevant bound:
/// under D-12 this array holds moves before the legality filter runs.
const CAPACITY: usize = 256;

/// One ply's worth of generated moves, on the stack.
///
/// No allocation, ever — INVARIANT 20 forbids it in search, and D-15 puts one of these in
/// each recursion frame instead. In Stage 1 it holds moves only: D-15's parallel `[i32; 256]`
/// score array lives inside D-14's move picker, which does not exist until S4.9, and adding
/// it now would triple the per-ply stack cost (512 B to 1,536 B) for S1.10's deep non-bulk
/// perft with nothing reading it (rec 1.10).
pub struct MoveList {
    /// The generated moves; only the first `len` are meaningful.
    moves: [Move; CAPACITY],
    /// How many moves have been pushed.
    len: usize,
}

impl MoveList {
    /// The most moves a list can hold.
    pub const CAPACITY: usize = CAPACITY;

    /// An empty list.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            moves: [Move::NONE; CAPACITY],
            len: 0,
        }
    }

    /// Appends a move.
    ///
    /// # Panics
    ///
    /// Panics if the list already holds [`MoveList::CAPACITY`] moves. That cannot happen for
    /// a pseudo-legal list from a legal position — 256 is D-15's bound — so reaching it means
    /// the generator is wrong. Under `forbid(unsafe_code)` the choices are a panic or
    /// silently dropping the move, and a dropped move is a wrong perft count that reads like
    /// a legality bug, so this panics.
    pub fn push(&mut self, mv: Move) {
        debug_assert!(self.len < CAPACITY, "move list overflow past {CAPACITY}");
        self.moves[self.len] = mv;
        self.len += 1;
    }

    /// The moves pushed so far.
    ///
    /// INVARIANT 12's set comparison between filtered evasions and filtered full generation
    /// is a two-line test with this (rec 1.10).
    #[must_use]
    pub fn as_slice(&self) -> &[Move] {
        &self.moves[..self.len]
    }

    /// The moves pushed so far, to reorder in place. The picker sorts a node's moves where they
    /// were generated (D-15).
    pub(crate) fn as_mut_slice(&mut self) -> &mut [Move] {
        &mut self.moves[..self.len]
    }

    /// How many moves the list holds.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether no moves have been pushed.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Discards every move, keeping the storage.
    pub const fn clear(&mut self) {
        self.len = 0;
    }

    /// Keeps the first `len` moves and discards the rest. A `len` past the end changes nothing.
    pub(crate) const fn truncate(&mut self, len: usize) {
        if len < self.len {
            self.len = len;
        }
    }
}

impl Default for MoveList {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for MoveList {
    /// Shows the moves actually held, not all 256 slots.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every point in the encoding space, all 65,536 of them.
    fn all_moves() -> impl Iterator<Item = (Square, Square, MoveFlag)> {
        Square::ALL.into_iter().flat_map(|from| {
            Square::ALL
                .into_iter()
                .flat_map(move |to| MoveFlag::ALL.into_iter().map(move |flag| (from, to, flag)))
        })
    }

    #[test]
    fn packing_round_trips_over_the_whole_encoding_space() {
        let mut count = 0;
        for (from, to, flag) in all_moves() {
            let mv = Move::new(from, to, flag);
            assert_eq!(mv.from(), from, "{mv:?}");
            assert_eq!(mv.to(), to, "{mv:?}");
            assert_eq!(mv.flag(), flag, "{mv:?}");
            assert_eq!(Move::from_bits(mv.bits()), mv);
            count += 1;
        }
        assert_eq!(count, 64 * 64 * 16);
    }

    #[test]
    fn every_bit_pattern_decodes_and_repacks_to_itself() {
        // The other direction, and the one D-19 depends on: a move read back out of a table
        // entry is an arbitrary `u16`, so decoding must be total over all 65,536 patterns
        // rather than only over what `new` can produce.
        for bits in 0..=u16::MAX {
            let mv = Move::from_bits(bits);
            assert_eq!(Move::new(mv.from(), mv.to(), mv.flag()).bits(), bits);
        }
    }

    #[test]
    fn none_is_the_a1_to_a1_quiet_encoding() {
        assert_eq!(Move::NONE.bits(), 0);
        assert_eq!(Move::NONE.from(), Square::A1);
        assert_eq!(Move::NONE.to(), Square::A1);
        assert_eq!(Move::NONE.flag(), MoveFlag::Quiet);
        assert!(!Move::NONE.is_capture());
        assert!(!Move::NONE.is_promotion());
        assert_eq!(Move::default(), Move::NONE);
    }

    #[test]
    fn the_flag_table_agrees_with_the_representation() {
        for (code, flag) in MoveFlag::ALL.into_iter().enumerate() {
            let code = u8::try_from(code).unwrap();
            assert_eq!(flag.bits(), code, "{flag:?}");
            assert_eq!(MoveFlag::from_bits(code), flag);
            // Masked, not bounds-checked: a high nibble is discarded rather than panicking.
            assert_eq!(MoveFlag::from_bits(code | 0b1111_0000), flag);
        }
    }

    #[test]
    fn the_predicates_are_the_bit_layout_d13_specifies() {
        // Written out by hand rather than derived from the bits, so this checks the layout
        // instead of restating it.
        let expected: [(MoveFlag, bool, bool, Option<PieceKind>); 16] = [
            (MoveFlag::Quiet, false, false, None),
            (MoveFlag::DoublePawnPush, false, false, None),
            (MoveFlag::KingCastle, false, false, None),
            (MoveFlag::QueenCastle, false, false, None),
            (MoveFlag::Capture, true, false, None),
            (MoveFlag::EnPassant, true, false, None),
            (MoveFlag::Reserved6, true, false, None),
            (MoveFlag::Reserved7, true, false, None),
            (
                MoveFlag::KnightPromotion,
                false,
                true,
                Some(PieceKind::Knight),
            ),
            (
                MoveFlag::BishopPromotion,
                false,
                true,
                Some(PieceKind::Bishop),
            ),
            (MoveFlag::RookPromotion, false, true, Some(PieceKind::Rook)),
            (
                MoveFlag::QueenPromotion,
                false,
                true,
                Some(PieceKind::Queen),
            ),
            (
                MoveFlag::KnightPromotionCapture,
                true,
                true,
                Some(PieceKind::Knight),
            ),
            (
                MoveFlag::BishopPromotionCapture,
                true,
                true,
                Some(PieceKind::Bishop),
            ),
            (
                MoveFlag::RookPromotionCapture,
                true,
                true,
                Some(PieceKind::Rook),
            ),
            (
                MoveFlag::QueenPromotionCapture,
                true,
                true,
                Some(PieceKind::Queen),
            ),
        ];

        for (flag, is_capture, is_promotion, promotion) in expected {
            assert_eq!(flag.is_capture(), is_capture, "{flag:?}");
            assert_eq!(flag.is_promotion(), is_promotion, "{flag:?}");
            assert_eq!(flag.promotion(), promotion, "{flag:?}");

            // A `Move` carrying the flag must answer identically, since D-21 asks the move
            // rather than the flag.
            let mv = Move::new(Square::E2, Square::E4, flag);
            assert_eq!(mv.is_capture(), is_capture, "{flag:?}");
            assert_eq!(mv.is_promotion(), is_promotion, "{flag:?}");
            assert_eq!(mv.promotion(), promotion, "{flag:?}");
        }
    }

    #[test]
    fn a_match_over_every_flag_needs_no_wildcard_arm() {
        // This is the whole reason the enum exists alongside the nibble (rec 1.1). S1.7's
        // make/unmake dispatches through exactly this shape, so a seventeenth code, or a
        // renamed variant, is a compile error here rather than a perft mismatch at depth 4.
        // The arms are spelled out on purpose: adding `_ =>` would silently restore the
        // failure mode this is guarding against.
        fn describe(flag: MoveFlag) -> &'static str {
            match flag {
                MoveFlag::Quiet => "quiet",
                MoveFlag::DoublePawnPush => "double pawn push",
                MoveFlag::KingCastle => "O-O",
                MoveFlag::QueenCastle => "O-O-O",
                MoveFlag::Capture => "capture",
                MoveFlag::EnPassant => "en passant",
                MoveFlag::Reserved6 | MoveFlag::Reserved7 => "reserved",
                MoveFlag::KnightPromotion => "=N",
                MoveFlag::BishopPromotion => "=B",
                MoveFlag::RookPromotion => "=R",
                MoveFlag::QueenPromotion => "=Q",
                MoveFlag::KnightPromotionCapture => "x=N",
                MoveFlag::BishopPromotionCapture => "x=B",
                MoveFlag::RookPromotionCapture => "x=R",
                MoveFlag::QueenPromotionCapture => "x=Q",
            }
        }

        for flag in MoveFlag::ALL {
            assert!(!describe(flag).is_empty(), "{flag:?}");
        }
    }

    #[test]
    fn the_promotion_tables_are_in_the_same_order() {
        // If these two ever disagree, a move prints as one piece and becomes another.
        let by_char = [
            (b'n', PieceKind::Knight),
            (b'b', PieceKind::Bishop),
            (b'r', PieceKind::Rook),
            (b'q', PieceKind::Queen),
        ];
        for (index, (character, kind)) in by_char.into_iter().enumerate() {
            assert_eq!(PROMOTION_CHARS[index], character);
            assert_eq!(PROMOTION_KINDS[index], kind);
        }
    }

    #[test]
    fn the_spelling_round_trips_over_the_whole_encoding_space() {
        for (from, to, flag) in all_moves() {
            let mv = Move::new(from, to, flag);
            let spelling = mv.to_string();
            let parsed: Move = spelling
                .parse()
                .unwrap_or_else(|e| panic!("{spelling} from {mv:?}: {e}"));

            // Pure spelling carries origin, destination and promotion piece and nothing
            // else, so those three are what must survive — not the flag, which the parser
            // has no way to recover and which S2.1 resolves from the position.
            assert_eq!(parsed.from(), mv.from(), "{spelling}");
            assert_eq!(parsed.to(), mv.to(), "{spelling}");
            assert_eq!(parsed.promotion(), mv.promotion(), "{spelling}");

            // Printing is idempotent, which is the strongest statement available: it is not
            // the case that every printed token prints back to itself. The a1→a1 encodings
            // with a non-quiet flag print as `a1a1`, which parses to `Move::NONE` — the
            // a1→a1 *quiet* encoding — and that prints as `0000`. Two tokens naming one
            // encoding is exactly what §3.2 describes, and none of those encodings is
            // reachable from move generation, where origin and destination always differ.
            assert_eq!(parsed.to_string().parse::<Move>(), Ok(parsed), "{spelling}");
        }
    }

    #[test]
    fn moves_the_parser_can_fully_recover_round_trip_exactly() {
        // The flags pure spelling *does* determine: a quiet move and the four non-capturing
        // promotions. For those, parse-then-print is the identity on the bits as well.
        let recoverable = [
            MoveFlag::Quiet,
            MoveFlag::KnightPromotion,
            MoveFlag::BishopPromotion,
            MoveFlag::RookPromotion,
            MoveFlag::QueenPromotion,
        ];
        for from in Square::ALL {
            for to in Square::ALL {
                for flag in recoverable {
                    let mv = Move::new(from, to, flag);
                    assert_eq!(mv.to_string().parse::<Move>(), Ok(mv), "{mv:?}");
                }
            }
        }
    }

    #[test]
    fn castling_spells_as_the_kings_own_move() {
        // INVARIANT 34. `e1h1` is the Chess960 spelling D-3 excluded; if castling ever
        // starts printing it, every castling move a GUI receives is unplayable.
        let cases = [
            (Square::E1, Square::G1, MoveFlag::KingCastle, "e1g1"),
            (Square::E1, Square::C1, MoveFlag::QueenCastle, "e1c1"),
            (Square::E8, Square::G8, MoveFlag::KingCastle, "e8g8"),
            (Square::E8, Square::C8, MoveFlag::QueenCastle, "e8c8"),
        ];
        for (from, to, flag, spelling) in cases {
            let mv = Move::new(from, to, flag);
            assert_eq!(mv.to_string(), spelling);
            assert_ne!(mv.to(), Square::H1);
            assert_ne!(mv.to(), Square::A1);
        }
    }

    #[test]
    fn the_nullmove_token_is_both_read_and_written() {
        assert_eq!(Move::NONE.to_string(), NULLMOVE);
        assert_eq!(NULLMOVE.parse::<Move>(), Ok(Move::NONE));
        // `a1a1` is syntactically valid per §3.2 and names the same encoding.
        assert_eq!("a1a1".parse::<Move>(), Ok(Move::NONE));
    }

    #[test]
    fn ordinary_spellings_parse_to_the_squares_they_name() {
        let cases = [
            ("e2e4", Square::E2, Square::E4, None),
            ("a1h8", Square::A1, Square::H8, None),
            ("h8a1", Square::H8, Square::A1, None),
            ("e7e8q", Square::E7, Square::E8, Some(PieceKind::Queen)),
            ("b7a8n", Square::B7, Square::A8, Some(PieceKind::Knight)),
            ("g2g1r", Square::G2, Square::G1, Some(PieceKind::Rook)),
            ("c7c8b", Square::C7, Square::C8, Some(PieceKind::Bishop)),
        ];
        for (token, from, to, promotion) in cases {
            let mv: Move = token.parse().unwrap();
            assert_eq!(mv.from(), from, "{token}");
            assert_eq!(mv.to(), to, "{token}");
            assert_eq!(mv.promotion(), promotion, "{token}");
        }
    }

    #[test]
    fn rejected_tokens_say_which_byte_was_wrong() {
        // Every row is a line from `docs/uci.md` §3.2's invalid-token table.
        let cases = [
            ("", MoveParseError::WrongLength { found: 0 }),
            ("e2", MoveParseError::WrongLength { found: 2 }),
            ("e2e4qq", MoveParseError::WrongLength { found: 6 }),
            (
                "i2i4",
                MoveParseError::InvalidFile {
                    offset: 0,
                    byte: b'i',
                },
            ),
            (
                "E2E4",
                MoveParseError::InvalidFile {
                    offset: 0,
                    byte: b'E',
                },
            ),
            (
                "e2e9",
                MoveParseError::InvalidRank {
                    offset: 3,
                    byte: b'9',
                },
            ),
            (
                "e0e4",
                MoveParseError::InvalidRank {
                    offset: 1,
                    byte: b'0',
                },
            ),
            ("e7e8k", MoveParseError::InvalidPromotion { byte: b'k' }),
            ("e7e8p", MoveParseError::InvalidPromotion { byte: b'p' }),
            ("e7e8Q", MoveParseError::InvalidPromotion { byte: b'Q' }),
        ];
        for (token, expected) in cases {
            assert_eq!(token.parse::<Move>(), Err(expected), "{token}");
        }
    }

    #[test]
    fn a_separator_is_not_a_promotion_character() {
        // `e2-e4` is five bytes, so it reaches the field checks rather than the length one.
        assert_eq!(
            "e2-e4".parse::<Move>(),
            Err(MoveParseError::InvalidFile {
                offset: 2,
                byte: b'-',
            })
        );
    }

    #[test]
    fn a_multibyte_character_is_rejected_rather_than_split() {
        // Byte length, not character count: `é2e4` is five bytes and must not be read as a
        // five-character token that happens to parse.
        assert!("é2e4".parse::<Move>().is_err());
    }

    #[test]
    fn a_move_list_holds_what_was_pushed_in_order() {
        let mut list = MoveList::new();
        assert!(list.is_empty());
        assert_eq!(list.as_slice(), &[]);

        let pushed: Vec<Move> = (0..10usize)
            .map(|i| Move::new(Square::ALL[i], Square::E4, MoveFlag::Quiet))
            .collect();
        for mv in &pushed {
            list.push(*mv);
        }

        assert_eq!(list.len(), 10);
        assert!(!list.is_empty());
        assert_eq!(list.as_slice(), pushed.as_slice());

        list.clear();
        assert!(list.is_empty());
        assert_eq!(list.as_slice(), &[]);
    }

    #[test]
    fn a_move_list_fills_to_its_documented_bound() {
        let mut list = MoveList::new();
        for index in 0..MoveList::CAPACITY {
            list.push(Move::from_bits(u16::try_from(index).unwrap()));
        }
        assert_eq!(list.len(), MoveList::CAPACITY);
        assert_eq!(list.as_slice().len(), 256);
        assert_eq!(list.as_slice()[255], Move::from_bits(255));
    }

    #[test]
    fn a_move_lists_debug_shows_only_the_moves_it_holds() {
        // Deriving `Debug` would print all 256 slots, which makes a failing assertion in
        // S1.8 unreadable.
        assert_eq!(format!("{:?}", MoveList::new()), "[]");

        let mut list = MoveList::new();
        let mv = Move::new(Square::E2, Square::E4, MoveFlag::DoublePawnPush);
        list.push(mv);
        assert_eq!(format!("{list:?}"), format!("[{mv:?}]"));
    }
}
