//! Table-driven piece-placement scanner.
//!
//! The scanner is a deterministic finite automaton (DFA) whose state includes how many
//! squares of the current rank are already described. That makes the two rules an ABNF
//! grammar cannot express (`docs/fen.md` §10) *unrepresentable* rather than checked:
//!
//! - §2.3, the per-rank total of 8: a digit only has a transition when it fits, and a
//!   separator only has one from a full rank.
//! - §2.4, no two adjacent digits: the odd states send every digit to a dead state.
//!
//! The character-set rule (A1) falls out too: a byte outside FEN's alphabet has class
//! [`OUTSIDE_ALPHABET`](super::byte_class::OUTSIDE_ALPHABET), and no state gives that class a
//! live transition.

use crate::board::Position;
use crate::board::{Color, Piece, PieceKind, Square};

use super::byte_class::{CLASS_OF, DIGIT_BASE, SLASH, SPACE, is_piece};
use super::error::{FenError, Field};

/// `state = file * 2 + last_was_digit`, where `file` in `0..=8` counts the squares of the
/// current rank already described.
const STATES: usize = 18;
/// Rows are padded so the row index is a shift rather than a multiply.
const ROW_WIDTH: usize = 64;

/// A byte that cannot appear in piece placement: outside the alphabet, or a letter or digit
/// that is not a piece or an empty-square count.
const DEAD_UNEXPECTED_BYTE: u8 = 18;
/// Two empty-square digits in a row (§2.4).
const DEAD_ADJACENT_DIGITS: u8 = 19;
/// The rank would cover more than eight squares (§2.3).
const DEAD_RANK_TOO_LONG: u8 = 20;
/// The rank ended before covering eight squares (§2.3).
const DEAD_RANK_TOO_SHORT: u8 = 21;
/// The field ended cleanly on a full rank.
const ACCEPT: u8 = 22;

/// Builds the placement transition table.
// Const context cannot call `usize::from`, so the value casts are written as `as`.
// Every value is provably below `ACCEPT`, so none can truncate.
#[allow(clippy::cast_possible_truncation)]
const fn build_transitions() -> [[u8; ROW_WIDTH]; STATES] {
    let mut table = [[DEAD_UNEXPECTED_BYTE; ROW_WIDTH]; STATES];

    let mut file = 0usize;
    while file <= 8 {
        let mut last_was_digit = 0usize;
        while last_was_digit <= 1 {
            let state = file * 2 + last_was_digit;

            let mut class = 1usize;
            while class <= 12 {
                table[state][class] = if file < 8 {
                    ((file + 1) * 2) as u8
                } else {
                    DEAD_RANK_TOO_LONG
                };
                class += 1;
            }

            // Only digits 1 through 8 are meaningful; `0` and `9` stay invalid.
            let mut digit = 1usize;
            while digit <= 8 {
                table[state][DIGIT_BASE as usize + digit] = if last_was_digit == 1 {
                    DEAD_ADJACENT_DIGITS
                } else if file + digit <= 8 {
                    ((file + digit) * 2 + 1) as u8
                } else {
                    DEAD_RANK_TOO_LONG
                };
                digit += 1;
            }

            table[state][SLASH as usize] = if file == 8 { 0 } else { DEAD_RANK_TOO_SHORT };
            table[state][SPACE as usize] = if file == 8 {
                ACCEPT
            } else {
                DEAD_RANK_TOO_SHORT
            };

            last_was_digit += 1;
        }
        file += 1;
    }
    table
}

/// The placement transition table: 1152 bytes, eighteen cache lines.
const TRANSITIONS: [[u8; ROW_WIDTH]; STATES] = build_transitions();

/// Reads piece placement into `position`, returning the offset of its terminator.
///
/// A straightforward branchy loop was benchmarked against this and was ~1.9% faster
/// (110 ns vs 112 ns per record). The table won anyway: it makes §2.3 and §2.4
/// unrepresentable rather than checked, which is worth 2 ns on a path that runs once
/// per `position` command.
///
/// # Errors
///
/// Returns the first rule of `docs/fen.md` §2 that the field violates.
pub(crate) fn scan_placement(
    bytes: &[u8],
    start: usize,
    position: &mut Position,
) -> Result<usize, FenError> {
    let mut state = 0usize;
    // Squares described so far, in FEN's reading order: a8 is 0, h8 is 7, a7 is 8, h1 is 63.
    let mut fen_square = 0usize;
    let mut completed_ranks = 0u8;
    let mut offset = start;

    loop {
        let Some(&byte) = bytes.get(offset) else {
            return Err(FenError::UnexpectedEnd {
                field: Field::PiecePlacement,
            });
        };
        let class = usize::from(CLASS_OF[usize::from(byte)]);
        // Every index here is in range by construction: `state < 18` because only live
        // states reach this point, and `class < 34 <= ROW_WIDTH`.
        let next = TRANSITIONS[state][class];

        if next >= DEAD_UNEXPECTED_BYTE {
            return match next {
                ACCEPT if completed_ranks == 7 => Ok(offset),
                ACCEPT => Err(FenError::TooFewRanks {
                    offset,
                    ranks: completed_ranks + 1,
                }),
                DEAD_ADJACENT_DIGITS => Err(FenError::AdjacentDigits { offset }),
                DEAD_RANK_TOO_LONG => Err(FenError::RankTooLong { offset }),
                DEAD_RANK_TOO_SHORT => Err(FenError::RankTooShort {
                    offset,
                    // The pre-transition state carries the file in its high bits.
                    squares: u8::try_from(state >> 1).unwrap_or(0),
                }),
                _ => Err(FenError::UnexpectedByte {
                    field: Field::PiecePlacement,
                    offset,
                    byte,
                }),
            };
        }

        if is_piece(u8::try_from(class).unwrap_or(0)) {
            let code = class - 1;
            let piece = Piece::new(Color::ALL[code % 2], PieceKind::ALL[code / 2]);
            // FEN reads ranks 8 down to 1; XOR 56 flips that onto a1-is-zero indexing.
            position.put(Square::ALL[fen_square ^ 0x38], piece);
            fen_square += 1;
        } else if class == SLASH as usize {
            // The rank count is a monotone counter; folding it into the state would
            // multiply the table by eight for no gain.
            if completed_ranks == 7 {
                return Err(FenError::TooManyRanks { offset });
            }
            completed_ranks += 1;
        } else {
            fen_square += usize::from(byte & 0x0f);
        }

        state = usize::from(next);
        offset += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::fen::byte_class::CLASS_COUNT;

    /// An independently written transition function, used to check the built table.
    fn reference_transition(state: usize, class: usize) -> u8 {
        let file = state / 2;
        let last_was_digit = state % 2 == 1;

        if (1..=12).contains(&class) {
            return if file < 8 {
                u8::try_from((file + 1) * 2).unwrap()
            } else {
                DEAD_RANK_TOO_LONG
            };
        }
        if (14..=21).contains(&class) {
            let digit = class - usize::from(DIGIT_BASE);
            return if last_was_digit {
                DEAD_ADJACENT_DIGITS
            } else if file + digit <= 8 {
                u8::try_from((file + digit) * 2 + 1).unwrap()
            } else {
                DEAD_RANK_TOO_LONG
            };
        }
        if class == usize::from(SLASH) {
            return if file == 8 { 0 } else { DEAD_RANK_TOO_SHORT };
        }
        if class == usize::from(SPACE) {
            return if file == 8 {
                ACCEPT
            } else {
                DEAD_RANK_TOO_SHORT
            };
        }
        DEAD_UNEXPECTED_BYTE
    }

    #[test]
    fn table_matches_reference_for_every_state_and_class() {
        for (state, row) in TRANSITIONS.iter().enumerate() {
            for (class, &actual) in row.iter().enumerate().take(CLASS_COUNT) {
                assert_eq!(
                    actual,
                    reference_transition(state, class),
                    "state {state}, class {class}"
                );
            }
        }
    }

    /// docs/fen.md §2.3 is a property of the table, not a check in the loop.
    #[test]
    fn rank_totals_are_unrepresentable_when_wrong() {
        // A piece from a full rank, and an over-long empty run, both die.
        assert_eq!(TRANSITIONS[16][1], DEAD_RANK_TOO_LONG);
        assert_eq!(
            TRANSITIONS[/* file 5 */ 10][usize::from(DIGIT_BASE) + 5],
            DEAD_RANK_TOO_LONG
        );
        // A separator only has a transition from a full rank.
        for file in 0..8 {
            assert_eq!(
                TRANSITIONS[file * 2][usize::from(SLASH)],
                DEAD_RANK_TOO_SHORT
            );
        }
        assert_eq!(TRANSITIONS[16][usize::from(SLASH)], 0);
    }

    /// docs/fen.md §2.4 is likewise a table property: odd states kill every digit.
    #[test]
    fn adjacent_digits_are_unrepresentable() {
        for file in 0..8 {
            for digit in 1..=8 {
                assert_eq!(
                    TRANSITIONS[file * 2 + 1][usize::from(DIGIT_BASE) + digit],
                    DEAD_ADJACENT_DIGITS
                );
            }
        }
    }
}
