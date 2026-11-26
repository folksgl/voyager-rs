//! Errors produced when a FEN or EPD record does not meet the specification.

use crate::board::LegalityRule;
use thiserror::Error;

/// Which part of a record an error refers to. The six FEN fields are named as `docs/fen.md`
/// names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    /// Field 1, piece placement.
    PiecePlacement,
    /// Field 2, active color (the side to move).
    ActiveColor,
    /// Field 3, castling availability.
    CastlingAvailability,
    /// Field 4, en passant target square.
    EnPassantTarget,
    /// Field 5, halfmove clock.
    HalfmoveClock,
    /// Field 6, fullmove number.
    FullmoveNumber,
    /// The operations that follow an EPD record's four fields.
    EpdOperations,
}

impl core::fmt::Display for Field {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let name = match self {
            Self::PiecePlacement => "piece placement",
            Self::ActiveColor => "active color",
            Self::CastlingAvailability => "castling availability",
            Self::EnPassantTarget => "en passant target square",
            Self::HalfmoveClock => "halfmove clock",
            Self::FullmoveNumber => "fullmove number",
            Self::EpdOperations => "EPD operations",
        };
        f.write_str(name)
    }
}

/// An error encountered while parsing a FEN or EPD record.
///
/// Every variant but [`FenError::UnexpectedEnd`] and [`FenError::IllegalPosition`] carries
/// the byte offset at which the record went wrong, so a caller can point at the offending
/// character. The syntax variants come first, in field order; the last is the single legality
/// variant.
// The module is named `fen` and this is its established public error name.
#[allow(clippy::module_name_repetitions)]
#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum FenError {
    /// A byte that cannot appear at this point of the field being read: a character outside
    /// FEN's alphabet, or a permitted one in the wrong place (a digit after the active color,
    /// a Shredder-FEN file letter among the castling rights).
    #[error("unexpected byte {byte:#04x} at offset {offset} in the {field}")]
    UnexpectedByte {
        /// The field being read.
        field: Field,
        /// Byte offset of the offending byte.
        offset: usize,
        /// The offending byte.
        byte: u8,
    },

    /// The record ended before the field was complete, or before it began.
    #[error("record ended before the {field} was complete")]
    UnexpectedEnd {
        /// The field that was cut short or missing.
        field: Field,
    },

    /// Content followed the final field.
    #[error("unexpected trailing data at offset {offset}")]
    TrailingData {
        /// Byte offset of the first unexpected byte.
        offset: usize,
    },

    /// Two empty-square counts in a row; a run of empty squares is written as one digit.
    #[error("adjacent empty-square digits at offset {offset}; runs must be maximal")]
    AdjacentDigits {
        /// Byte offset of the second digit.
        offset: usize,
    },

    /// A rank description covers more than eight squares.
    #[error("rank description at offset {offset} covers more than 8 squares")]
    RankTooLong {
        /// Byte offset of the character that took the rank past eight squares.
        offset: usize,
    },

    /// A rank description ended before covering eight squares.
    #[error("rank description ended at offset {offset} covering {squares} of 8 squares")]
    RankTooShort {
        /// Byte offset of the terminating character.
        offset: usize,
        /// How many squares the rank covered.
        squares: u8,
    },

    /// Piece placement had fewer than eight ranks.
    #[error("piece placement ended at offset {offset} with {ranks} of 8 ranks")]
    TooFewRanks {
        /// Byte offset of the terminating character.
        offset: usize,
        /// How many ranks were present.
        ranks: u8,
    },

    /// Piece placement had more than eight ranks.
    #[error("piece placement has more than 8 ranks at offset {offset}")]
    TooManyRanks {
        /// Byte offset of the eighth `/`.
        offset: usize,
    },

    /// The active color was neither `w` nor `b`.
    #[error("expected active color 'w' or 'b' at offset {offset}")]
    InvalidActiveColor {
        /// Byte offset of the offending character.
        offset: usize,
    },

    /// Castling letters were not in the canonical `KQkq` order.
    #[error("castling rights at offset {offset} are not in canonical KQkq order")]
    CastlingOutOfOrder {
        /// Byte offset of the out-of-order letter.
        offset: usize,
    },

    /// A castling letter appeared more than once.
    #[error("castling right repeated at offset {offset}")]
    CastlingRepeated {
        /// Byte offset of the repeated letter.
        offset: usize,
    },

    /// The castling field was empty; absent rights are spelled `-`.
    #[error("castling field at offset {offset} is empty; use '-' for no rights")]
    CastlingEmpty {
        /// Byte offset where the field began.
        offset: usize,
    },

    /// The en passant file letter was outside `a`..`h`.
    #[error("en passant file at offset {offset} is not in a..h")]
    InvalidEnPassantFile {
        /// Byte offset of the offending character.
        offset: usize,
    },

    /// The en passant rank disagreed with the active color: White to move requires rank 6,
    /// Black to move rank 3.
    #[error("en passant rank at offset {offset} is '{found}'; active color requires '{expected}'")]
    EnPassantRankMismatch {
        /// Byte offset of the offending character.
        offset: usize,
        /// The rank digit the active color requires.
        expected: char,
        /// The rank digit present.
        found: char,
    },

    /// The halfmove clock or fullmove number contained no digits.
    #[error("{field} at offset {offset} contains no digits")]
    MissingDigits {
        /// The halfmove clock or the fullmove number.
        field: Field,
        /// Byte offset where the field began.
        offset: usize,
    },

    /// The halfmove clock or fullmove number had a non-canonical leading zero.
    #[error("{field} at offset {offset} has a leading zero")]
    LeadingZero {
        /// The halfmove clock or the fullmove number.
        field: Field,
        /// Byte offset of the leading zero.
        offset: usize,
    },

    /// The halfmove clock exceeded [`MAX_HALFMOVE_CLOCK`](super::MAX_HALFMOVE_CLOCK)
    /// (`docs/fen.md` §6.4).
    #[error("halfmove clock at offset {offset} exceeds {max}", max = super::MAX_HALFMOVE_CLOCK)]
    HalfmoveTooLarge {
        /// Byte offset where the field began.
        offset: usize,
    },

    /// The fullmove number was zero; it starts at one.
    #[error("fullmove number at offset {offset} is 0; it starts at 1")]
    FullmoveZero {
        /// Byte offset where the field began.
        offset: usize,
    },

    /// The fullmove number did not fit in 16 bits.
    #[error("fullmove number at offset {offset} exceeds {max}", max = u16::MAX)]
    FullmoveTooLarge {
        /// Byte offset where the field began.
        offset: usize,
    },

    /// An EPD operation was malformed: no opcode, an unterminated quoted operand, or an
    /// `hmvc`/`fmvn` operand that is not a plain number.
    #[error("malformed EPD operation at offset {offset}")]
    MalformedEpdOperation {
        /// Byte offset of the problem: the operation's opcode, or an unterminated quote.
        offset: usize,
    },

    /// The record is well-formed but describes a position that cannot arise in a game.
    #[error("position is not legal: {rule}")]
    IllegalPosition {
        /// The legality rule the position violates.
        rule: LegalityRule,
    },
}
