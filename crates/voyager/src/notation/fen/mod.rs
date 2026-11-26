//! Forsyth-Edwards Notation (FEN) parsing and serialization.
//!
//! The notation is specified in `docs/fen.md` at the repository root, which this module
//! follows rule by rule. Parsing is a single allocation-free forward pass over the
//! record's bytes; the result is a [`Position`].
//!
//! **Every `Position` this module returns is legal** under all of Stage A and Stage B
//! (`docs/fen.md` §9). Move generation, make/unmake and evaluation assume S1–S8 hold (one
//! king a side, no pawn on a back rank, castling rights backed by a king and rook), so there is
//! no option to skip Stage B. A caller that wants syntax alone gets an [`Unchecked`], which
//! becomes a `Position` only through [`Unchecked::validate`].
//!
//! ```
//! let position = voyager::notation::fen::parse(voyager::notation::fen::STARTING_POSITION)?;
//! assert_eq!(voyager::notation::fen::serialize(&position), voyager::notation::fen::STARTING_POSITION);
//! # Ok::<(), voyager::notation::fen::FenError>(())
//! ```

mod class;
mod dfa;
mod epd;
mod error;
mod parse;
mod write;

use crate::board::Position;

pub use error::{FenError, Field};

/// The starting position, in FEN.
pub const STARTING_POSITION: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// The longest FEN record this module can produce.
///
/// 71 bytes of placement (64 squares plus 7 separators), 5 separating spaces, 1 for the
/// active color, up to 4 for castling, 2 for an en passant square, 3 digits for the halfmove
/// clock and 5 for the fullmove number, is 91; the constant is rounded up.
pub const MAX_FEN_LEN: usize = 96;

/// The largest halfmove clock a record may carry (`docs/fen.md` §6.4).
///
/// A larger value is impossible under the 75-move rule, which ends the game automatically at
/// 150 halfmoves. Bounding it here also keeps every clock make/unmake will see far from `u16`
/// overflow.
pub const MAX_HALFMOVE_CLOCK: u16 = 150;

/// Which en passant convention a record is read under (`docs/fen.md` §5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum EpConvention {
    /// The target square is recorded after every double pawn push.
    ///
    /// This is the original FEN convention and what engines and GUIs emit in practice.
    #[default]
    Classic,
    /// The target square is recorded only when the capture is actually available.
    ///
    /// This is the X-FEN reading, and additionally requires a friendly pawn positioned
    /// to make the capture.
    Strict,
}

/// How strictly a record is read. Stage B (S1–S8) always applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Options {
    /// Whether to accept non-canonical leading zeros in the clock fields.
    pub allow_leading_zeros: bool,
    /// Which en passant convention applies.
    pub en_passant: EpConvention,
}

/// A record that passed Stage A (syntax) but has not been checked against Stage B.
///
/// It may describe an illegal position: no king, three kings, a pawn on rank 8, castling
/// rights with no rook. That is why it does not expose the board. Any `&Position` could be
/// handed straight to move generation, which assumes S1–S8 hold. [`Unchecked::validate`] is
/// the only way out.
///
/// ```
/// use voyager::notation::fen::{self, FenError};
/// use voyager::board::LegalityRule;
///
/// // Well-formed, but White has no king.
/// let unchecked = fen::parse_unchecked("4k3/8/8/8/8/8/8/8 w - - 0 1", fen::Options::default())?;
/// assert_eq!(
///     unchecked.validate(),
///     Err(FenError::Illegal { rule: LegalityRule::KingCount })
/// );
/// # Ok::<(), FenError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unchecked {
    /// The board as parsed, possibly illegal.
    position: Position,
    /// The options it was parsed under, which also govern Stage B's S6.
    options: Options,
}

impl Unchecked {
    /// Applies Stage B (S1–S8) under the options the record was parsed with.
    ///
    /// # Errors
    ///
    /// Returns the first Stage B rule the position violates, as [`FenError::Illegal`].
    pub fn validate(self) -> Result<Position, FenError> {
        parse::check_stage_b(&self.position, self.options)?;
        Ok(self.position)
    }

    /// The position without Stage B, for tests that need a deliberately illegal board.
    #[cfg(test)]
    pub(crate) fn assume_legal(self) -> Position {
        self.position
    }
}

/// Parses a FEN record under the strict default options.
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
    parse_with(record, Options::default())
}

/// Parses a FEN record under the given options.
///
/// # Errors
///
/// Returns the first rule of `docs/fen.md` the record violates.
pub fn parse_with(record: &str, options: Options) -> Result<Position, FenError> {
    parse_unchecked(record, options)?.validate()
}

/// Applies Stage A (syntax) only. The result becomes a [`Position`] through
/// [`Unchecked::validate`].
///
/// # Errors
///
/// Returns the first Stage A rule of `docs/fen.md` the record violates.
pub fn parse_unchecked(record: &str, options: Options) -> Result<Unchecked, FenError> {
    let position = parse::parse_syntax(record.as_bytes(), options)?;
    Ok(Unchecked { position, options })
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
    parse_epd_with(record, Options::default())
}

/// Parses an EPD record under the given options. Stage B always applies.
///
/// # Errors
///
/// Returns the first rule the record violates.
pub fn parse_epd_with(record: &str, options: Options) -> Result<Position, FenError> {
    epd::parse_epd_record(record.as_bytes(), options)
}

/// Writes `position` as a FEN record into `buf`, returning the record as a string.
#[must_use]
pub fn write_into<'a>(position: &Position, buf: &'a mut [u8; MAX_FEN_LEN]) -> &'a str {
    let len = write::write_record(position, buf);
    debug_assert!(
        core::str::from_utf8(&buf[..len]).is_ok(),
        "the writer emits ASCII only"
    );
    core::str::from_utf8(&buf[..len]).unwrap_or("")
}

/// Serializes `position` as a FEN record.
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
            // A2 — only four fields.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -",
                FenError::UnexpectedEnd {
                    field: Field::EnPassant,
                },
            ),
            // A3 / §2.3 — last rank sums to 7.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBN w KQkq - 0 1",
                FenError::RankTooShort {
                    offset: 42,
                    found: 7,
                },
            ),
            // A3 / §2.3 — last rank sums to 9.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNRR w KQkq - 0 1",
                FenError::RankOverflow { offset: 43 },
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
                    found: 7,
                },
            ),
            // A4 — active color is neither `w` nor `b`.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR x KQkq - 0 1",
                FenError::BadActiveColor { offset: 44 },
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
                FenError::BadEnPassantFile { offset: 53 },
            ),
            // A7 / §6.2 — negative halfmove clock.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - -1 1",
                FenError::MissingDigits {
                    field: Field::Halfmove,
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
                FenError::Illegal {
                    rule: LegalityRule::KingCount,
                },
            ),
            // S2 — white pawn on rank 8.
            (
                "Pnbqkbnr/pppppppp/8/8/8/8/1PPPPPPP/RNBQKBNR w KQkq - 0 1",
                FenError::Illegal {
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
                FenError::Illegal {
                    rule: LegalityRule::CastlingRights,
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
            Err(FenError::Illegal {
                rule: LegalityRule::HalfmoveClock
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
            Err(FenError::InvalidByte {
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
                field: Field::Halfmove,
                offset: 26,
            })
        );

        let lenient = Options {
            allow_leading_zeros: true,
            ..Options::default()
        };
        assert_eq!(parse_with(record, lenient).unwrap().halfmove_clock(), 7);
    }

    /// docs/fen.md §5.3: the strict convention also requires the capture be available.
    #[test]
    fn strict_en_passant_requires_an_adjacent_friendly_pawn() {
        // Black just played c5; White has no pawn beside it, so only Classic accepts.
        let record = "rnbqkbnr/pp1ppppp/8/2p5/8/8/PPPPPPPP/RNBQKBNR w KQkq c6 0 2";
        assert!(parse(record).is_ok());

        let strict = Options {
            en_passant: EpConvention::Strict,
            ..Options::default()
        };
        assert_eq!(
            parse_with(record, strict),
            Err(FenError::Illegal {
                rule: LegalityRule::EnPassant
            })
        );

        // With a White pawn on d5 the capture is available and both conventions accept.
        let available = "rnbqkbnr/pp1ppppp/8/2pP4/8/8/PPP1PPPP/RNBQKBNR w KQkq c6 0 2";
        assert!(parse_with(available, strict).is_ok());
    }

    #[test]
    fn parse_unchecked_accepts_what_validate_rejects() {
        // No white king, and three kings: well-formed FEN, and neither may become a `Position`.
        for record in [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQ1BNR w KQkq - 0 1",
            "4k3/8/8/8/8/8/8/K3K3 w - - 0 1",
        ] {
            assert!(parse(record).is_err(), "{record}");
            let unchecked = parse_unchecked(record, Options::default()).unwrap();
            assert_eq!(
                unchecked.validate(),
                Err(FenError::Illegal {
                    rule: LegalityRule::KingCount
                }),
                "{record}"
            );
        }
        // A legal record validates to exactly what `parse` returns.
        let unchecked = parse_unchecked(STARTING_POSITION, Options::default()).unwrap();
        assert_eq!(unchecked.validate(), parse(STARTING_POSITION));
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
                FenError::CastlingDuplicate { offset: 23 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w  - - 0 1",
                FenError::CastlingEmpty { offset: 22 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - 0 65536",
                FenError::ClockOverflow {
                    field: Field::Fullmove,
                    offset: 28,
                },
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
                FenError::ClockOverflow {
                    field: Field::Fullmove,
                    offset: 31,
                },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - id \"x\"; fmvn 0;",
                FenError::FullmoveZero { offset: 39 },
            ),
            // A clock operand must be bare digits; a quoted one is malformed, not "too large".
            (
                "4k3/8/8/8/8/8/8/4K3 w - - hmvc \"3\";",
                FenError::BadEpdOperation { offset: 26 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - id \"open;",
                FenError::BadEpdOperation { offset: 29 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - ;",
                FenError::BadEpdOperation { offset: 26 },
            ),
            (
                "4k3/8/8/8/8/8/8/4K3 w - - hmvc;",
                FenError::BadEpdOperation { offset: 26 },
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
        let strict = Options {
            en_passant: EpConvention::Strict,
            ..Options::default()
        };
        assert_eq!(
            parse_epd_with(record, strict),
            Err(FenError::Illegal {
                rule: LegalityRule::EnPassant
            })
        );
    }

    /// docs/fen.md §12: the strict convention is part of S6, so it is reported before S7.
    #[test]
    fn strict_en_passant_is_reported_before_the_halfmove_clock_rule() {
        // No white pawn beside c5 (strict S6 fails) *and* a non-zero clock (S7 fails).
        let record = "rnbqkbnr/pp1ppppp/8/2p5/8/8/PPPPPPPP/RNBQKBNR w KQkq c6 3 2";
        assert_eq!(
            parse(record),
            Err(FenError::Illegal {
                rule: LegalityRule::HalfmoveClock
            })
        );
        let strict = Options {
            en_passant: EpConvention::Strict,
            ..Options::default()
        };
        assert_eq!(
            parse_with(record, strict),
            Err(FenError::Illegal {
                rule: LegalityRule::EnPassant
            })
        );
    }

    /// The message reaches a GUI as `info string`, so it names the rule rather than a variant.
    #[test]
    fn illegal_positions_name_the_rule_in_their_message() {
        let error = parse("4k3/8/8/8/8/8/4R3/K7 w - - 0 1").unwrap_err();
        assert_eq!(
            error.to_string(),
            "position is not legal: S4: the side not to move is in check"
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
        let options = Options::default();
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
        // A board full of pieces with both clocks at their widest.
        let record = "rnbqkbnr/pppppppp/pppppppp/pppppppp/PPPPPPPP/PPPPPPPP/PPPPPPPP/RNBQKBNR w KQkq - 150 65535";
        let position = parse_unchecked(record, Options::default())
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
    /// Stage B rule fires and a failure here cannot be a mis-attributed S5 or S8.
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
                Err(FenError::Illegal {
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
        // e1 — and S4 comes first. This is the whole reason `Position`'s Stage B checks are
        // split into two groups with S4 sequenced between them.
        let both = "4k3/8/8/8/8/8/4R3/K7 w KQ - 0 1";
        assert_eq!(
            parse(both),
            Err(FenError::Illegal {
                rule: LegalityRule::SideNotToMoveInCheck,
            })
        );

        // And S1 still comes before S4: with no black king at all, the missing king is the
        // failure worth reporting, not the check that cannot be evaluated.
        let no_black_king = "8/8/8/8/8/8/4R3/K7 w - - 0 1";
        assert_eq!(
            parse(no_black_king),
            Err(FenError::Illegal {
                rule: LegalityRule::KingCount,
            })
        );
    }

    #[test]
    fn s4_is_a_stage_b_rule_not_a_syntax_rule() {
        for (record, why) in SIDE_NOT_TO_MOVE_IN_CHECK {
            let unchecked = parse_unchecked(record, Options::default());
            assert!(
                unchecked.is_ok(),
                "{why}: {record} is well-formed FEN whatever its legality"
            );
            assert_eq!(
                unchecked.unwrap().validate(),
                Err(FenError::Illegal {
                    rule: LegalityRule::SideNotToMoveInCheck,
                }),
                "{why}: {record}"
            );
        }
    }

    #[test]
    fn epd_applies_s4_too() {
        // EPD routes through the same `check_stage_b`, so S4 must reach it without a second
        // call site. The record is an EPD one: four fields plus operations, no clocks.
        assert_eq!(
            parse_epd("4k3/8/8/8/8/8/4R3/K7 w - - id \"s4\";"),
            Err(FenError::Illegal {
                rule: LegalityRule::SideNotToMoveInCheck,
            })
        );
        assert!(parse_epd("4k3/8/8/8/8/8/4R3/K7 b - - id \"s4\";").is_ok());
    }
}
