//! Forsyth-Edwards Notation (FEN) parsing and serialization, and EPD parsing.
//!
//! The notation is specified in `docs/fen.md` at the repository root, which this module
//! follows rule by rule. That specification has two sets of rules:
//!
//! - **syntax rules** (its A1–A8): the record is spelled correctly. A record that passes them
//!   is *well-formed*.
//! - **legality rules** (its S1–S8): the position is one a game can reach. One king a side, no
//!   pawn on a back rank, castling rights backed by a king and rook, the side not to move not
//!   in check, and so on. They are listed by [`LegalityRule`](crate::board::LegalityRule).
//!
//! **Every `Position` this module returns has passed both.** Move generation, make/unmake and
//! evaluation assume the legality rules hold, so there is no option to skip them. A caller
//! that wants the syntax rules alone gets a [`WellFormed`], which becomes a `Position` only
//! through [`WellFormed::check_legality`].
//!
//! Parsing is a single allocation-free forward pass over the record's bytes.
//!
//! ```
//! let position = voyager::notation::fen::parse(voyager::notation::fen::STARTING_POSITION)?;
//! assert_eq!(voyager::notation::fen::serialize(&position), voyager::notation::fen::STARTING_POSITION);
//! # Ok::<(), voyager::notation::fen::FenError>(())
//! ```

mod byte_class;
mod epd;
mod error;
mod parse;
mod placement;
mod write;

use crate::board::Position;

pub use error::{FenError, Field};

/// The FEN record of the standard starting position.
pub const STARTING_POSITION: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// The size of the buffer [`write_into`] fills: at least the longest record this module can
/// produce.
///
/// 71 bytes of placement (64 squares plus 7 `/`), 5 separating spaces, 1 for the active
/// color, up to 4 for castling, 2 for an en passant square, 3 digits for the halfmove clock
/// and 5 for the fullmove number, is 91; the constant is rounded up.
pub const MAX_FEN_LEN: usize = 96;

/// The largest halfmove clock a record may carry (`docs/fen.md` §6.4).
///
/// A larger value is impossible under the 75-move rule, which ends the game automatically at
/// 150 halfmoves. Bounding it here also keeps every halfmove clock make/unmake will see far
/// from `u16` overflow.
pub const MAX_HALFMOVE_CLOCK: u16 = 150;

/// When a record writes an en passant target square (`docs/fen.md` §5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum EnPassantConvention {
    /// The target square is written after every double pawn push, whether or not a pawn can
    /// capture onto it.
    ///
    /// This is the original FEN convention and what engines and GUIs emit in practice.
    #[default]
    AfterEveryDoublePush,
    /// The target square is written only when a pawn of the side to move stands beside the
    /// pushed pawn, ready to capture it. Pins are not considered.
    ///
    /// This is the X-FEN reading. A record with a target no pawn can reach fails legality
    /// rule S6 as [`LegalityRule::EnPassantNotCapturable`](crate::board::LegalityRule::EnPassantNotCapturable).
    OnlyWhenCapturable,
}

/// The choices a caller can make about how a record is read. The legality rules always apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct ParseOptions {
    /// Whether to accept non-canonical leading zeros in the halfmove clock and fullmove
    /// number, such as `007`.
    pub allow_leading_zeros: bool,
    /// When the record is expected to write an en passant target.
    pub en_passant_convention: EnPassantConvention,
}

/// A record that passed the syntax rules but whose position has not been checked against the
/// legality rules.
///
/// The position may be illegal: no king, three kings, a pawn on rank 8, castling rights with
/// no rook. That is why this type does not expose it. Any `&Position` could be handed straight
/// to move generation, which assumes the legality rules hold. [`WellFormed::check_legality`]
/// is the only way to a `Position`.
///
/// ```
/// use voyager::notation::fen::{self, FenError};
/// use voyager::board::LegalityRule;
///
/// // Well-formed, but White has no king.
/// let record = fen::parse_well_formed("4k3/8/8/8/8/8/8/8 w - - 0 1", fen::ParseOptions::default())?;
/// assert_eq!(
///     record.check_legality(),
///     Err(FenError::IllegalPosition { rule: LegalityRule::WrongKingCount })
/// );
/// # Ok::<(), FenError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WellFormed {
    /// The position as parsed, possibly illegal.
    position: Position,
    /// The options the record was parsed under. The en passant convention also governs
    /// legality rule S6.
    options: ParseOptions,
}

impl WellFormed {
    /// Applies the legality rules (S1–S8) under the options the record was parsed with.
    ///
    /// # Errors
    ///
    /// Returns the first legality rule the position violates, as
    /// [`FenError::IllegalPosition`].
    pub fn check_legality(self) -> Result<Position, FenError> {
        parse::check_legality(&self.position, self.options)?;
        Ok(self.position)
    }

    /// The position without the legality rules, for tests that need a deliberately illegal
    /// board.
    #[cfg(test)]
    pub(crate) fn assume_legal(self) -> Position {
        self.position
    }
}

/// Parses a FEN record under the default options: canonical counters and the
/// [`AfterEveryDoublePush`](EnPassantConvention::AfterEveryDoublePush) convention.
///
/// # Errors
///
/// Returns the first rule of `docs/fen.md` the record violates.
///
/// ```
/// let position = voyager::notation::fen::parse("8/8/8/4k3/8/8/4K3/8 w - - 0 1")?;
/// assert_eq!(position.side_to_move(), voyager::board::Color::White);
/// # Ok::<(), voyager::notation::fen::FenError>(())
/// ```
pub fn parse(record: &str) -> Result<Position, FenError> {
    parse_with(record, ParseOptions::default())
}

/// Parses a FEN record under the given options.
///
/// # Errors
///
/// Returns the first rule of `docs/fen.md` the record violates.
pub fn parse_with(record: &str, options: ParseOptions) -> Result<Position, FenError> {
    parse_well_formed(record, options)?.check_legality()
}

/// Applies the syntax rules only. The result becomes a [`Position`] through
/// [`WellFormed::check_legality`].
///
/// # Errors
///
/// Returns the first syntax rule of `docs/fen.md` the record violates.
pub fn parse_well_formed(record: &str, options: ParseOptions) -> Result<WellFormed, FenError> {
    let position = parse::parse_well_formed(record.as_bytes(), options)?;
    Ok(WellFormed { position, options })
}

/// Parses an EPD record: four FEN fields followed by zero or more operations.
///
/// The `hmvc` and `fmvn` operations supply the halfmove clock and fullmove number,
/// defaulting to 0 and 1 when absent. Other operations are skipped.
///
/// # Errors
///
/// Returns the first rule the record violates.
///
/// ```
/// let position = voyager::notation::fen::parse_epd("8/8/8/4k3/8/8/4K3/8 w - - hmvc 3; id \"x\";")?;
/// assert_eq!(position.halfmove_clock(), 3);
/// # Ok::<(), voyager::notation::fen::FenError>(())
/// ```
pub fn parse_epd(record: &str) -> Result<Position, FenError> {
    parse_epd_with(record, ParseOptions::default())
}

/// Parses an EPD record under the given options. The legality rules always apply.
///
/// # Errors
///
/// Returns the first rule the record violates.
pub fn parse_epd_with(record: &str, options: ParseOptions) -> Result<Position, FenError> {
    epd::parse_epd_record(record.as_bytes(), options)
}

/// Writes `position` as a FEN record into `buf` without allocating, returning the record.
#[must_use]
pub fn write_into<'a>(position: &Position, buf: &'a mut [u8; MAX_FEN_LEN]) -> &'a str {
    let len = write::write_record(position, buf);
    debug_assert!(
        core::str::from_utf8(&buf[..len]).is_ok(),
        "the writer emits ASCII only"
    );
    core::str::from_utf8(&buf[..len]).unwrap_or("")
}

/// Writes `position` as a FEN record into a new `String`.
#[must_use]
pub fn serialize(position: &Position) -> String {
    let mut buf = [0u8; MAX_FEN_LEN];
    write_into(position, &mut buf).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::LegalityRule;

    /// Every valid record from `docs/fen.md` §11.
    const VALID: [&str; 5] = [
        STARTING_POSITION,
        "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1",
        "rnbqkbnr/pp1ppppp/8/2p5/4P3/8/PPPP1PPP/RNBQKBNR w KQkq c6 0 2",
        "rnbqkbnr/pp1ppppp/8/2p5/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2",
        "8/8/8/4k3/8/8/4K3/8 w - - 0 1",
    ];

    #[test]
    fn accepts_every_valid_record_from_section_11() {
        for record in VALID {
            assert!(parse(record).is_ok(), "should accept {record}");
        }
    }

    /// `.claude/rules/fen.md` requires round-tripping as the primary test form.
    #[test]
    fn serialize_round_trips_every_valid_record() {
        for record in VALID {
            let position = parse(record).unwrap();
            assert_eq!(serialize(&position), record);
        }
    }

    #[test]
    fn rejects_every_invalid_record_from_section_11() {
        // (record, the rule docs/fen.md §11 says it violates)
        let cases: [(&str, FenError); 16] = [
            // A2 — only four fields: the record stops where the halfmove clock belongs.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -",
                FenError::UnexpectedEnd {
                    field: Field::HalfmoveClock,
                },
            ),
            // A3 / §2.3 — last rank sums to 7.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBN w KQkq - 0 1",
                FenError::RankTooShort {
                    offset: 42,
                    squares: 7,
                },
            ),
            // A3 / §2.3 — last rank sums to 9.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNRR w KQkq - 0 1",
                FenError::RankTooLong { offset: 43 },
            ),
            // A3 / §2.4 — adjacent digits.
            (
                "rnbqkbnr/pppppppp/44/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
                FenError::AdjacentDigits { offset: 19 },
            ),
            // A3 / §2.1 — only seven ranks.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP w KQkq - 0 1",
                FenError::TooFewRanks {
                    offset: 34,
                    ranks: 7,
                },
            ),
            // A4 — active color is neither `w` nor `b`.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR x KQkq - 0 1",
                FenError::InvalidActiveColor { offset: 44 },
            ),
            // A5 / §4.2 — repeated right.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkqK - 0 1",
                FenError::CastlingOutOfOrder { offset: 50 },
            ),
            // A5 / §4.2 — wrong order.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w qkQK - 0 1",
                FenError::CastlingOutOfOrder { offset: 47 },
            ),
            // A6 / §5.2 — rank 6 with Black to move.
            (
                "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e6 0 1",
                FenError::EnPassantRankMismatch {
                    offset: 54,
                    expected: '3',
                    found: '6',
                },
            ),
            // A6 / §5.1 — file out of range.
            (
                "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq j3 0 1",
                FenError::InvalidEnPassantFile { offset: 53 },
            ),
            // A7 / §6.2 — negative halfmove clock.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - -1 1",
                FenError::MissingDigits {
                    field: Field::HalfmoveClock,
                    offset: 53,
                },
            ),
            // A8 / §7.1 — fullmove number below 1.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 0",
                FenError::FullmoveZero { offset: 55 },
            ),
            // S1 — no white king.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQ1BNR w KQkq - 0 1",
                FenError::IllegalPosition {
                    rule: LegalityRule::WrongKingCount,
                },
            ),
            // S2 — white pawn on rank 8.
            (
                "Pnbqkbnr/pppppppp/8/8/8/8/1PPPPPPP/RNBQKBNR w KQkq - 0 1",
                FenError::IllegalPosition {
                    rule: LegalityRule::PawnOnBackRank,
                },
            ),
            // §11 lists this row as violating S7, but §12 requires reporting the
            // *first* failing rule, and it violates A6 (§5.2) earlier: the active
            // color is `w`, which requires an en passant rank of 6, not 3.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq e3 5 3",
                FenError::EnPassantRankMismatch {
                    offset: 52,
                    expected: '6',
                    found: '3',
                },
            ),
            // S5 — castling rights without king and rook on their home squares.
            (
                "8/8/8/4k3/8/8/4K3/8 w KQkq - 0 1",
                FenError::IllegalPosition {
                    rule: LegalityRule::CastlingPiecesNotHome,
                },
            ),
        ];

        for (record, expected) in cases {
            assert_eq!(parse(record), Err(expected), "record: {record}");
        }
    }

    /// docs/fen.md S7: an en passant target implies the previous move was a pawn
    /// advance, which resets the halfmove clock.
    #[test]
    fn rejects_en_passant_with_a_non_zero_halfmove_clock_s7() {
        // Reaches S7 only because S6 passes: e3 and e2 are empty and a white pawn
        // stands on e4.
        let record = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 5 3";
        assert_eq!(
            parse(record),
            Err(FenError::IllegalPosition {
                rule: LegalityRule::EnPassantWithNonzeroHalfmove
            })
        );
    }

    /// docs/fen.md A2: runs of spaces produce empty fields and are invalid.
    #[test]
    fn rejects_runs_of_spaces_and_stray_whitespace() {
        for record in [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR  w KQkq - 0 1",
            " rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1 ",
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR\tw KQkq - 0 1",
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1\n",
        ] {
            assert!(parse(record).is_err(), "should reject {record:?}");
        }
    }

    /// docs/fen.md §8: a standard-chess validator rejects Shredder-FEN and X-FEN.
    #[test]
    fn rejects_shredder_fen_castling_rights() {
        let record = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w AHah - 0 1";
        assert_eq!(
            parse(record),
            Err(FenError::UnexpectedByte {
                field: Field::CastlingAvailability,
                offset: 46,
                byte: b'A'
            })
        );
    }

    /// docs/fen.md §6.3, §7.2: leading zeros are non-canonical.
    #[test]
    fn leading_zeros_are_rejected_unless_allowed() {
        let record = "8/8/8/4k3/8/8/4K3/8 w - - 007 1";
        assert_eq!(
            parse(record),
            Err(FenError::LeadingZero {
                field: Field::HalfmoveClock,
                offset: 26,
            })
        );

        let lenient = ParseOptions {
            allow_leading_zeros: true,
            ..ParseOptions::default()
        };
        assert_eq!(parse_with(record, lenient).unwrap().halfmove_clock(), 7);
    }

    /// docs/fen.md §5.3: under `OnlyWhenCapturable`, a pawn must be ready to make the capture.
    #[test]
    fn only_when_capturable_requires_a_pawn_ready_to_capture() {
        // Black just played c5; White has no pawn beside it, so only `AfterEveryDoublePush`
        // accepts.
        let record = "rnbqkbnr/pp1ppppp/8/2p5/8/8/PPPPPPPP/RNBQKBNR w KQkq c6 0 2";
        assert!(parse(record).is_ok());

        let only_when_capturable = ParseOptions {
            en_passant_convention: EnPassantConvention::OnlyWhenCapturable,
            ..ParseOptions::default()
        };
        assert_eq!(
            parse_with(record, only_when_capturable),
            Err(FenError::IllegalPosition {
                rule: LegalityRule::EnPassantNotCapturable
            })
        );

        // With a White pawn on d5 the capture is available and both conventions accept.
        let available = "rnbqkbnr/pp1ppppp/8/2pP4/8/8/PPP1PPPP/RNBQKBNR w KQkq c6 0 2";
        assert!(parse_with(available, only_when_capturable).is_ok());
    }

    #[test]
    fn parse_well_formed_accepts_what_check_legality_rejects() {
        // No white king, and three kings: well-formed FEN, and neither may become a `Position`.
        for record in [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQ1BNR w KQkq - 0 1",
            "4k3/8/8/8/8/8/8/K3K3 w - - 0 1",
        ] {
            assert!(parse(record).is_err(), "{record}");
            let well_formed = parse_well_formed(record, ParseOptions::default()).unwrap();
            assert_eq!(
                well_formed.check_legality(),
                Err(FenError::IllegalPosition {
                    rule: LegalityRule::WrongKingCount
                }),
                "{record}"
            );
        }
        // A legal record passes `check_legality` as exactly what `parse` returns.
        let well_formed = parse_well_formed(STARTING_POSITION, ParseOptions::default()).unwrap();
        assert_eq!(well_formed.check_legality(), parse(STARTING_POSITION));
    }

    /// One case per syntax error the §11 table doesn't reach, each asserting the exact variant
    /// and offset (`.claude/rules/fen.md`: a rejection test for every `FenError` variant).
    #[test]
    fn rejects_each_remaining_malformation_with_its_own_variant() {
        let cases: [(&str, FenError); 7] = [
            (
                "8/8/8/8/8/8/8/8/8 w - - 0 1",
                FenError::TooManyRanks { offset: 15 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - 0 1 x",
                FenError::TrailingData { offset: 29 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w KK - 0 1",
                FenError::CastlingRepeated { offset: 23 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w  - - 0 1",
                FenError::CastlingEmpty { offset: 22 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - 0 65536",
                FenError::FullmoveTooLarge { offset: 28 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - 151 1",
                FenError::HalfmoveTooLarge { offset: 26 },
            ),
            // Too large for `u16` is still "too large for a halfmove clock".
            (
                "4k3/8/8/8/8/8/8/4K3 w - - 99999 1",
                FenError::HalfmoveTooLarge { offset: 26 },
            ),
        ];
        for (record, expected) in cases {
            assert_eq!(parse(record), Err(expected), "record: {record}");
        }
    }

    /// docs/fen.md §6.4: the bound is inclusive.
    #[test]
    fn accepts_a_halfmove_clock_of_exactly_the_bound() {
        let record = "4k3/8/8/8/8/8/8/4K3 w - - 150 200";
        assert_eq!(parse(record).unwrap().halfmove_clock(), MAX_HALFMOVE_CLOCK);
    }

    #[test]
    fn epd_rejects_each_malformed_operation_with_its_own_variant() {
        let cases: [(&str, FenError); 7] = [
            (
                "4k3/8/8/8/8/8/8/4K3 w - - hmvc 151;",
                FenError::HalfmoveTooLarge { offset: 31 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - fmvn 65536;",
                FenError::FullmoveTooLarge { offset: 31 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - id \"x\"; fmvn 0;",
                FenError::FullmoveZero { offset: 39 },
            ),
            // A clock operand must be bare digits; a quoted one is malformed, not "too large".
            (
                "4k3/8/8/8/8/8/8/4K3 w - - hmvc \"3\";",
                FenError::MalformedEpdOperation { offset: 26 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - id \"open;",
                FenError::MalformedEpdOperation { offset: 29 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - ;",
                FenError::MalformedEpdOperation { offset: 26 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - hmvc;",
                FenError::MalformedEpdOperation { offset: 26 },
            ),
        ];
        for (record, expected) in cases {
            assert_eq!(parse_epd(record), Err(expected), "record: {record}");
        }
    }

    #[test]
    fn parse_epd_with_honours_the_en_passant_convention() {
        let record = "rnbqkbnr/pp1ppppp/8/2p5/8/8/PPPPPPPP/RNBQKBNR w KQkq c6 hmvc 0;";
        assert!(parse_epd(record).is_ok());
        let only_when_capturable = ParseOptions {
            en_passant_convention: EnPassantConvention::OnlyWhenCapturable,
            ..ParseOptions::default()
        };
        assert_eq!(
            parse_epd_with(record, only_when_capturable),
            Err(FenError::IllegalPosition {
                rule: LegalityRule::EnPassantNotCapturable
            })
        );
    }

    /// docs/fen.md §12: the capturable requirement is part of S6, so it is reported before S7.
    #[test]
    fn the_capturable_requirement_is_reported_before_the_halfmove_clock_rule() {
        // No white pawn beside c5 (S6 fails under `OnlyWhenCapturable`) *and* a non-zero
        // halfmove clock (S7 fails).
        let record = "rnbqkbnr/pp1ppppp/8/2p5/8/8/PPPPPPPP/RNBQKBNR w KQkq c6 3 2";
        assert_eq!(
            parse(record),
            Err(FenError::IllegalPosition {
                rule: LegalityRule::EnPassantWithNonzeroHalfmove
            })
        );
        let only_when_capturable = ParseOptions {
            en_passant_convention: EnPassantConvention::OnlyWhenCapturable,
            ..ParseOptions::default()
        };
        assert_eq!(
            parse_with(record, only_when_capturable),
            Err(FenError::IllegalPosition {
                rule: LegalityRule::EnPassantNotCapturable
            })
        );
    }

    /// The message reaches a GUI as `info string`, so it names the rule rather than a variant.
    #[test]
    fn illegal_positions_name_the_rule_in_their_message() {
        let error = parse("4k3/8/8/8/8/8/4R3/K7 w - - 0 1").unwrap_err();
        assert_eq!(
            error.to_string(),
            "position is not legal: the side not to move is in check"
        );
    }

    /// Real lines from the Win at Chess and Nolot suites.
    #[test]
    fn parses_real_epd_records() {
        let cases = [
            "2rr3k/pp3pp1/1nnqbN1p/3pN3/2pP4/2P3Q1/PPB4P/R4RK1 w - - bm Qg6; id \"WAC.001\";",
            "8/7p/5k2/5p2/p1p2P2/Pr1pPK2/1P1R3P/8 b - - bm Rxb2; id \"WAC.002\";",
            "r2qk2r/ppp1b1pp/2n1p3/3pP1n1/3P2b1/2PB1NN1/PP4PP/R1BQK2R w KQkq - bm Nxg5; id \"Position 3\";",
        ];
        for record in cases {
            assert!(parse_epd(record).is_ok(), "should accept {record}");
        }
    }

    #[test]
    fn epd_clock_operations_override_their_defaults() {
        let bare = parse_epd("8/8/8/4k3/8/8/4K3/8 w - -").unwrap();
        assert_eq!((bare.halfmove_clock(), bare.fullmove_number()), (0, 1));

        let with_clocks = parse_epd("8/8/8/4k3/8/8/4K3/8 w - - hmvc 12; fmvn 47;").unwrap();
        assert_eq!(
            (with_clocks.halfmove_clock(), with_clocks.fullmove_number()),
            (12, 47)
        );
    }

    /// A quoted operand may contain spaces, so operations cannot be split on them.
    #[test]
    fn epd_quoted_operands_may_contain_spaces() {
        let position = parse_epd("8/8/8/4k3/8/8/4K3/8 w - - id \"two words\"; hmvc 4;").unwrap();
        assert_eq!(position.halfmove_clock(), 4);
    }

    /// EPD is not FEN: the six-field parser must not accept an EPD line.
    #[test]
    fn parse_rejects_epd_records() {
        assert!(parse("8/8/8/4k3/8/8/4K3/8 w - - bm Qg6; id \"x\";").is_err());
    }

    /// Anything this crate accepts, it must be able to write back byte for byte.
    ///
    /// The corpus is every valid record mutated at every byte, plus every truncation,
    /// which also exercises the parser's rejection paths for absence of panics.
    #[test]
    fn every_accepted_record_round_trips() {
        let options = ParseOptions::default();
        let mut accepted = 0usize;
        let mut rejected = 0usize;

        let mut check = |record: &str| match parse_with(record, options) {
            Ok(position) => {
                assert_eq!(serialize(&position), record, "round trip failed");
                accepted += 1;
            }
            Err(_) => rejected += 1,
        };

        for record in VALID {
            check(record);

            let bytes = record.as_bytes();
            for index in 0..bytes.len() {
                for replacement in b"0123456789/ KkPp-wbxj" {
                    let mut mutated = bytes.to_vec();
                    mutated[index] = *replacement;
                    if let Ok(mutated) = core::str::from_utf8(&mutated) {
                        check(mutated);
                    }
                }
            }

            for length in 0..record.len() {
                check(&record[..length]);
            }
        }

        assert!(
            accepted > 5 && rejected > 5_000,
            "corpus was unexpectedly small: {accepted} accepted, {rejected} rejected"
        );
    }

    #[test]
    fn write_into_bounds_the_longest_record() {
        // A board full of pieces with both move counters at their widest.
        let record = "rnbqkbnr/pppppppp/pppppppp/pppppppp/PPPPPPPP/PPPPPPPP/PPPPPPPP/RNBQKBNR w KQkq - 150 65535";
        let position = parse_well_formed(record, ParseOptions::default())
            .unwrap()
            .assume_legal();
        assert_eq!(serialize(&position), record);
        assert!(record.len() <= MAX_FEN_LEN);
    }

    /// Records where the side **not** to move is in check, one per attacking piece kind.
    ///
    /// `docs/fen.md` §11 has no S4 row, so these are hand-built and hand-verified. Every one
    /// places a lone black king on e8 with White to move, so White's previous move must have
    /// been the illegal one; the white king sits on a1, far from everything, so no other
    /// legality rule fires and a failure here cannot be a mis-attributed S5 or S8.
    const SIDE_NOT_TO_MOVE_IN_CHECK: [(&str, &str); 4] = [
        ("4k3/8/8/8/8/8/4R3/K7 w - - 0 1", "rook down the e-file"),
        ("4k3/8/3N4/8/8/8/8/K7 w - - 0 1", "knight on d6"),
        ("4k3/3P4/8/8/8/8/8/K7 w - - 0 1", "pawn on d7"),
        ("4k3/8/8/8/B7/8/8/K7 w - - 0 1", "bishop along a4-e8"),
    ];

    #[test]
    fn rejects_a_position_whose_previous_move_left_a_king_in_check() {
        for (record, why) in SIDE_NOT_TO_MOVE_IN_CHECK {
            assert_eq!(
                parse(record),
                Err(FenError::IllegalPosition {
                    rule: LegalityRule::SideNotToMoveInCheck,
                }),
                "{why}: {record}"
            );
        }
    }

    #[test]
    fn the_same_records_are_legal_when_it_is_the_checked_sides_turn() {
        // The only change is the active colour. With Black to move the check is simply a
        // check, and the position is reachable — so S4 must be reading the side to move and
        // not merely asking whether any king is attacked.
        for (record, why) in SIDE_NOT_TO_MOVE_IN_CHECK {
            let black_to_move = record.replace(" w ", " b ");
            assert!(
                parse(&black_to_move).is_ok(),
                "{why}: {black_to_move} should be legal"
            );
        }
    }

    #[test]
    fn s4_reads_the_occupancy_between_the_slider_and_the_king() {
        // The rook record from above with a black pawn interposed on e5. If the attack test
        // ignored occupancy this would still be rejected, and it is the single most likely
        // way for S4 to be wrong while passing every other test here.
        let blocked = "4k3/8/8/4p3/8/8/4R3/K7 w - - 0 1";
        assert!(parse(blocked).is_ok(), "{blocked}");

        // Remove the blocker and the same record is illegal again.
        let unblocked = "4k3/8/8/8/8/8/4R3/K7 w - - 0 1";
        assert!(parse(unblocked).is_err(), "{unblocked}");
    }

    #[test]
    fn s4_is_reported_before_the_rules_that_follow_it() {
        // `docs/fen.md` §12: "validate in the order A1 → A8 → S1 → S8 and report the first
        // failing rule". This record violates S4 *and* S5 — castling rights with no king on
        // e1 — and S4 comes first. This is the whole reason `Position`'s legality checks are
        // split into two groups with S4 sequenced between them.
        let both = "4k3/8/8/8/8/8/4R3/K7 w KQ - 0 1";
        assert_eq!(
            parse(both),
            Err(FenError::IllegalPosition {
                rule: LegalityRule::SideNotToMoveInCheck,
            })
        );

        // And S1 still comes before S4: with no black king at all, the missing king is the
        // failure worth reporting, not the check that cannot be evaluated.
        let no_black_king = "8/8/8/8/8/8/4R3/K7 w - - 0 1";
        assert_eq!(
            parse(no_black_king),
            Err(FenError::IllegalPosition {
                rule: LegalityRule::WrongKingCount,
            })
        );
    }

    #[test]
    fn s4_is_a_legality_rule_not_a_syntax_rule() {
        for (record, why) in SIDE_NOT_TO_MOVE_IN_CHECK {
            let well_formed = parse_well_formed(record, ParseOptions::default());
            assert!(
                well_formed.is_ok(),
                "{why}: {record} is well-formed FEN whatever its legality"
            );
            assert_eq!(
                well_formed.unwrap().check_legality(),
                Err(FenError::IllegalPosition {
                    rule: LegalityRule::SideNotToMoveInCheck,
                }),
                "{why}: {record}"
            );
        }
    }

    #[test]
    fn epd_applies_s4_too() {
        // EPD routes through the same `check_legality`, so S4 must reach it without a second
        // call site. The record is an EPD one: four fields plus operations, no move counters.
        assert_eq!(
            parse_epd("4k3/8/8/8/8/8/4R3/K7 w - - id \"s4\";"),
            Err(FenError::IllegalPosition {
                rule: LegalityRule::SideNotToMoveInCheck,
            })
        );
        assert!(parse_epd("4k3/8/8/8/8/8/4R3/K7 b - - id \"s4\";").is_ok());
    }
}
