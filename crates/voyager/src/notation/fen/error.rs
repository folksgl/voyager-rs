//! Errors produced when a FEN or EPD record does not meet the specification.

use crate::board::LegalityRule;
use thiserror::Error;

/// Which of a record's fields an error refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    /// Field 1, piece placement.
    Placement,
    /// Field 2, active color.
    ActiveColor,
    /// Field 3, castling availability.
    Castling,
    /// Field 4, en passant target square.
    EnPassant,
    /// Field 5, halfmove clock.
    Halfmove,
    /// Field 6, fullmove number.
    Fullmove,
}

impl core::fmt::Display for Field {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let name = match self {
            Self::Placement => "piece placement",
            Self::ActiveColor => "active color",
            Self::Castling => "castling availability",
            Self::EnPassant => "en passant target square",
            Self::Halfmove => "halfmove clock",
            Self::Fullmove => "fullmove number",
        };
        f.write_str(name)
    }
}

/// An error encountered while parsing a FEN or EPD record.
///
/// Every variant carries the byte offset at which the record became invalid, so a
/// caller can point at the offending character.
// The module is named `fen` and this is its established public error name.
#[allow(clippy::module_name_repetitions)]
#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum FenError {
    /// A byte outside the notation's permitted character set.
    #[error("byte {byte:#04x} at offset {offset} is not valid in a FEN record")]
    InvalidByte {
        /// Byte offset of the offending character.
        offset: usize,
        /// The offending byte.
        byte: u8,
    },

    /// Two empty-square digits in a row; empty runs must be maximal.
    #[error("adjacent empty-square digits at offset {offset}; runs must be maximal")]
    AdjacentDigits {
        /// Byte offset of the second digit.
        offset: usize,
    },

    /// A rank description covers more than eight squares.
    #[error("rank description at offset {offset} covers more than 8 squares")]
    RankOverflow {
        /// Byte offset of the character that overflowed the rank.
        offset: usize,
    },

    /// A rank description ended before covering eight squares.
    #[error("rank description ended at offset {offset} covering {found} of 8 squares")]
    RankTooShort {
        /// Byte offset of the terminating character.
        offset: usize,
        /// How many squares the rank actually covered.
        found: u8,
    },

    /// Piece placement had fewer than eight ranks.
    #[error("piece placement ended at offset {offset} with {found} of 8 ranks")]
    TooFewRanks {
        /// Byte offset of the terminating character.
        offset: usize,
        /// How many ranks were present.
        found: u8,
    },

    /// Piece placement had more than eight ranks.
    #[error("piece placement has more than 8 ranks at offset {offset}")]
    TooManyRanks {
        /// Byte offset of the eighth separator.
        offset: usize,
    },

    /// The record ended in the middle of a field.
    #[error("record ended unexpectedly while reading the {field}")]
    UnexpectedEnd {
        /// The field being read when input ran out.
        field: Field,
    },

    /// Content followed the final field.
    #[error("unexpected trailing data at offset {offset}")]
    TrailingData {
        /// Byte offset of the first unexpected byte.
        offset: usize,
    },

    /// The active color was neither `w` nor `b`.
    #[error("expected active color 'w' or 'b' at offset {offset}")]
    BadActiveColor {
        /// Byte offset of the offending character.
        offset: usize,
    },

    /// Castling letters were not in the canonical `KQkq` order.
    #[error("castling rights at offset {offset} are not in canonical KQkq order")]
    CastlingOutOfOrder {
        /// Byte offset of the out-of-order character.
        offset: usize,
    },

    /// A castling letter appeared more than once.
    #[error("castling right repeated at offset {offset}")]
    CastlingDuplicate {
        /// Byte offset of the repeated character.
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
    BadEnPassantFile {
        /// Byte offset of the offending character.
        offset: usize,
    },

    /// The en passant rank disagreed with the active color.
    #[error("en passant rank at offset {offset} is '{found}'; active color requires '{expected}'")]
    EnPassantRankMismatch {
        /// Byte offset of the offending character.
        offset: usize,
        /// The rank digit the active color requires.
        expected: char,
        /// The rank digit actually present.
        found: char,
    },

    /// A clock field had a leading zero.
    #[error("{field} at offset {offset} has a leading zero")]
    LeadingZero {
        /// Which clock field.
        field: Field,
        /// Byte offset of the leading zero.
        offset: usize,
    },

    /// The fullmove number was zero; it starts at one.
    #[error("fullmove number at offset {offset} is 0; it starts at 1")]
    FullmoveZero {
        /// Byte offset where the field began.
        offset: usize,
    },

    /// The halfmove clock exceeded [`MAX_HALFMOVE_CLOCK`](super::MAX_HALFMOVE_CLOCK)
    /// (`docs/fen.md` §6.4).
    #[error("halfmove clock at offset {offset} exceeds {max}", max = super::MAX_HALFMOVE_CLOCK)]
    HalfmoveTooLarge {
        /// Byte offset where the field began.
        offset: usize,
    },

    /// The fullmove number did not fit in 16 bits.
    #[error("{field} at offset {offset} is too large")]
    ClockOverflow {
        /// Which clock field.
        field: Field,
        /// Byte offset where the field began.
        offset: usize,
    },

    /// A clock field contained no digits.
    #[error("{field} at offset {offset} contains no digits")]
    MissingDigits {
        /// Which clock field.
        field: Field,
        /// Byte offset where the field began.
        offset: usize,
    },

    /// An EPD operation was malformed.
    #[error("malformed EPD operation at offset {offset}")]
    BadEpdOperation {
        /// Byte offset where the operation began.
        offset: usize,
    },

    /// The record is well-formed but does not describe a legal position.
    #[error("position is not legal: {rule}")]
    Illegal {
        /// The legality rule the position violates.
        rule: LegalityRule,
    },
}
