//! The FEN record parser: the syntax rules in one forward pass over the bytes, then the
//! legality rules over the position that pass built.

use crate::board::{CastlingRights, Position};
use crate::board::{Color, LegalityRule, PieceKind, Square};
// D-5 sanctions this one crossing by name: rule S4 "had to be smuggled across a boundary as
// a public `CheckDetector` trait purely because the notation code could not see attack
// generation… S4 becomes a direct call when movegen lands." This is that call. It does not
// reopen the layering — `notation` remains a leaf that nothing depends on, `movegen` gains no
// dependency on `notation`, and the graph stays acyclic (INVARIANT 3).
use crate::movegen::{Gen, is_attacked_by};

use super::byte_class::{
    CLASS_OF, DASH, LOWERCASE_B, LOWERCASE_W, SPACE, castling_bit, is_digit, is_file,
};
use super::error::{FenError, Field};

use super::{EnPassantConvention, MAX_HALFMOVE_CLOCK, ParseOptions};

/// The rank digit an en passant target must have, indexed by the side to move
/// (`docs/fen.md` §5.2): White to move means Black just pushed, onto rank 6.
const EN_PASSANT_RANK_BY_SIDE_TO_MOVE: [u8; 2] = *b"63";

/// Consumes the single space between the field `ending` and the field `next`.
///
/// Any other byte continues `ending` where it should have stopped, so it is reported against
/// `ending`. Running out of input means `next` is missing. Two spaces in a row fail at the
/// first byte of `next`, which is how `docs/fen.md` A2 is enforced without collapsing runs of
/// whitespace.
fn expect_space(
    bytes: &[u8],
    offset: usize,
    ending: Field,
    next: Field,
) -> Result<usize, FenError> {
    match bytes.get(offset) {
        Some(b' ') => Ok(offset + 1),
        Some(&byte) => Err(FenError::UnexpectedByte {
            field: ending,
            offset,
            byte,
        }),
        None => Err(FenError::UnexpectedEnd { field: next }),
    }
}

/// Reads field 2, the active color (`docs/fen.md` §3).
fn scan_active_color(bytes: &[u8], offset: usize) -> Result<(Color, usize), FenError> {
    let Some(&byte) = bytes.get(offset) else {
        return Err(FenError::UnexpectedEnd {
            field: Field::ActiveColor,
        });
    };
    // `W` and `B` are outside FEN's alphabet, so §3's lowercase rule needs no test of its own.
    let color = match CLASS_OF[usize::from(byte)] {
        LOWERCASE_W => Color::White,
        LOWERCASE_B => Color::Black,
        _ => return Err(FenError::InvalidActiveColor { offset }),
    };
    Ok((color, offset + 1))
}

/// Reads field 3, castling availability (`docs/fen.md` §4).
///
/// This function is the Chess960 extension point. Shredder-FEN and X-FEN spell these rights
/// with rook file letters, which this field rejects as unexpected bytes, as §8 requires of a
/// standard-chess validator. Supporting them would also require `CastlingRights` to store rook
/// files rather than four fixed bits, so it is not a parser-only change.
fn scan_castling(bytes: &[u8], offset: usize) -> Result<(CastlingRights, usize), FenError> {
    let Some(&first) = bytes.get(offset) else {
        return Err(FenError::UnexpectedEnd {
            field: Field::CastlingAvailability,
        });
    };
    match CLASS_OF[usize::from(first)] {
        DASH => return Ok((CastlingRights::NONE, offset + 1)),
        // A second space in a row: the field is present but empty.
        SPACE => return Err(FenError::CastlingEmpty { offset }),
        _ => {}
    }

    // Bits descend in canonical KQkq order, so "strictly decreasing" is simultaneously
    // §4.2's ordering rule and its at-most-once rule. The sentinel sits above `K`.
    let mut previous = 0b1_0000u8;
    let mut rights = 0u8;
    let mut cursor = offset;
    while let Some(&byte) = bytes.get(cursor) {
        let bit = castling_bit(CLASS_OF[usize::from(byte)]);
        if bit == 0 {
            break;
        }
        if bit == previous {
            return Err(FenError::CastlingRepeated { offset: cursor });
        }
        if bit > previous {
            return Err(FenError::CastlingOutOfOrder { offset: cursor });
        }
        previous = bit;
        rights |= bit;
        cursor += 1;
    }

    if rights == 0 {
        return Err(FenError::UnexpectedByte {
            field: Field::CastlingAvailability,
            offset,
            byte: first,
        });
    }
    Ok((CastlingRights::from_bits(rights), cursor))
}

/// Reads field 4, the en passant target square (`docs/fen.md` §5).
fn scan_en_passant(
    bytes: &[u8],
    offset: usize,
    side_to_move: Color,
) -> Result<(Option<Square>, usize), FenError> {
    let Some(&first) = bytes.get(offset) else {
        return Err(FenError::UnexpectedEnd {
            field: Field::EnPassantTarget,
        });
    };
    if CLASS_OF[usize::from(first)] == DASH {
        return Ok((None, offset + 1));
    }
    if !is_file(CLASS_OF[usize::from(first)]) {
        return Err(FenError::InvalidEnPassantFile { offset });
    }

    let Some(&rank_byte) = bytes.get(offset + 1) else {
        return Err(FenError::UnexpectedEnd {
            field: Field::EnPassantTarget,
        });
    };
    // §5.2: the rank is fully determined by the side to move.
    let expected = EN_PASSANT_RANK_BY_SIDE_TO_MOVE[side_to_move.index()];
    if rank_byte != expected {
        return Err(FenError::EnPassantRankMismatch {
            offset: offset + 1,
            expected: char::from(expected),
            found: char::from(rank_byte),
        });
    }

    let file = first - b'a';
    let rank = rank_byte - b'1';
    Ok((Some(Square::ALL[usize::from(rank * 8 + file)]), offset + 2))
}

/// Reads field 5 or 6: the halfmove clock or the fullmove number (`docs/fen.md` §6, §7).
///
/// The whole digit run is consumed before any rule is applied, so the rules report in a fixed
/// order: no digits, then a leading zero, then the range.
fn scan_move_counter(
    bytes: &[u8],
    offset: usize,
    field: Field,
    options: ParseOptions,
) -> Result<(u16, usize), FenError> {
    let mut value = Some(0u16);
    let mut cursor = offset;
    while let Some(&byte) = bytes.get(cursor) {
        if !is_digit(CLASS_OF[usize::from(byte)]) {
            break;
        }
        value = value
            .and_then(|value| value.checked_mul(10))
            .and_then(|scaled| scaled.checked_add(u16::from(byte & 0x0f)));
        cursor += 1;
    }

    let digits = cursor - offset;
    if digits == 0 {
        return Err(FenError::MissingDigits { field, offset });
    }
    // §6.3, §7.2: leading zeros are non-canonical unless the field is exactly `0`.
    if !options.allow_leading_zeros && digits > 1 && bytes[offset] == b'0' {
        return Err(FenError::LeadingZero { field, offset });
    }
    check_move_counter_range(value, field, offset).map(|value| (value, cursor))
}

/// Holds a move counter to its range: the halfmove clock to [`MAX_HALFMOVE_CLOCK`]
/// (`docs/fen.md` §6.4), the fullmove number to 16 bits. `value` is `None` when the digits
/// overflowed `u16`. EPD's `hmvc` and `fmvn` operations share this.
pub(crate) fn check_move_counter_range(
    value: Option<u16>,
    field: Field,
    offset: usize,
) -> Result<u16, FenError> {
    match (field, value) {
        (Field::HalfmoveClock, Some(value)) if value <= MAX_HALFMOVE_CLOCK => Ok(value),
        (Field::HalfmoveClock, _) => Err(FenError::HalfmoveTooLarge { offset }),
        (_, Some(value)) => Ok(value),
        (_, None) => Err(FenError::FullmoveTooLarge { offset }),
    }
}

/// Reads fields 1 through 4, which FEN and EPD share, into `position`.
///
/// Returns the offset just past the en passant target.
pub(crate) fn scan_first_four_fields(
    bytes: &[u8],
    position: &mut Position,
) -> Result<usize, FenError> {
    let offset = super::placement::scan_placement(bytes, 0, position)?;
    let offset = expect_space(bytes, offset, Field::PiecePlacement, Field::ActiveColor)?;

    let (side_to_move, offset) = scan_active_color(bytes, offset)?;
    position.set_side_to_move(side_to_move);
    let offset = expect_space(
        bytes,
        offset,
        Field::ActiveColor,
        Field::CastlingAvailability,
    )?;

    let (castling, offset) = scan_castling(bytes, offset)?;
    position.set_castling(castling);
    let offset = expect_space(
        bytes,
        offset,
        Field::CastlingAvailability,
        Field::EnPassantTarget,
    )?;

    let (en_passant, offset) = scan_en_passant(bytes, offset, side_to_move)?;
    position.set_en_passant(en_passant);
    Ok(offset)
}

/// Reads fields 5 and 6, the halfmove clock and the fullmove number, and checks that nothing
/// follows them.
fn scan_move_counters(
    bytes: &[u8],
    offset: usize,
    position: &mut Position,
    options: ParseOptions,
) -> Result<(), FenError> {
    let offset = expect_space(bytes, offset, Field::EnPassantTarget, Field::HalfmoveClock)?;
    let (halfmove, offset) = scan_move_counter(bytes, offset, Field::HalfmoveClock, options)?;
    let offset = expect_space(bytes, offset, Field::HalfmoveClock, Field::FullmoveNumber)?;

    let fullmove_start = offset;
    let (fullmove, offset) = scan_move_counter(bytes, offset, Field::FullmoveNumber, options)?;
    // §7.1: the fullmove number starts at 1.
    if fullmove == 0 {
        return Err(FenError::FullmoveZero {
            offset: fullmove_start,
        });
    }
    if offset != bytes.len() {
        return Err(FenError::TrailingData { offset });
    }

    position.set_move_counters(halfmove, fullmove);
    Ok(())
}

/// Applies the legality rules, `docs/fen.md` S1–S8, to a well-formed record's position.
///
/// The rules run in specification order and the first failure is what the caller sees, as
/// `docs/fen.md` §12 requires. S4 sits between the two groups `board` can decide for itself,
/// which is why it is sequenced here rather than inside [`Position`]: this module is the one
/// that can see both halves.
pub(crate) fn check_legality(position: &Position, options: ParseOptions) -> Result<(), FenError> {
    position
        .check_piece_rules()
        .map_err(|rule| FenError::IllegalPosition { rule })?;

    check_side_not_to_move_in_check(position)?;

    let en_passant_must_be_capturable =
        options.en_passant_convention == EnPassantConvention::OnlyWhenCapturable;
    position
        .check_castling_en_passant_and_king_rules(en_passant_must_be_capturable)
        .map_err(|rule| FenError::IllegalPosition { rule })
}

/// S4: the side not to move must not already be in check.
///
/// If it were, the previous move left its own king attacked and was therefore illegal, so no
/// sequence of legal moves reaches this position. `docs/fen.md` states the equivalent form
/// the code actually tests: the side to move must not be able to capture the enemy king.
///
/// S1 has already run, so the enemy king exists; the empty case returns `Ok` rather than
/// panicking, because this function should not be the one that reports a missing king.
fn check_side_not_to_move_in_check(position: &Position) -> Result<(), FenError> {
    let side_to_move = position.side_to_move();
    let mut kings = position.pieces(side_to_move.opposite(), PieceKind::King);

    let Some(king) = kings.pop_lsb() else {
        return Ok(());
    };

    if is_attacked_by::<Gen>(position, king, side_to_move) {
        Err(FenError::IllegalPosition {
            rule: LegalityRule::SideNotToMoveInCheck,
        })
    } else {
        Ok(())
    }
}

/// Applies the syntax rules (`docs/fen.md` A1–A8) to a complete six-field FEN record.
///
/// The legality rules are the caller's. Until they run, the result may describe an illegal
/// position, which is why it leaves this module only inside [`WellFormed`](super::WellFormed).
pub(crate) fn parse_well_formed(bytes: &[u8], options: ParseOptions) -> Result<Position, FenError> {
    let mut position = Position::empty();
    let offset = scan_first_four_fields(bytes, &mut position)?;
    scan_move_counters(bytes, offset, &mut position, options)?;
    Ok(position)
}
