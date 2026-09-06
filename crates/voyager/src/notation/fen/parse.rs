//! The single-pass record parser: placement plus the five scalar fields.

use crate::board::{CastlingRights, Position};
use crate::board::{Color, LegalityRule, PieceKind, Square};
// D-5 sanctions this one crossing by name: rule S4 "had to be smuggled across a boundary as
// a public `CheckDetector` trait purely because the notation code could not see attack
// generation… S4 becomes a direct call when movegen lands." This is that call. It does not
// reopen the layering — `notation` remains a leaf that nothing depends on, `movegen` gains no
// dependency on `notation`, and the graph stays acyclic (INVARIANT 3).
use crate::movegen::{Gen, is_attacked_by};

use super::class::{ACTIVE_WHITE, BLACK_BISHOP, CLASS_OF, DASH, castling_bit, is_digit, is_file};
use super::error::{FenError, Field};

use super::{EpConvention, Options};

/// The rank digit each active color requires of an en passant target (`docs/fen.md` §5.2).
const EP_REQUIRED_RANK: [u8; 2] = *b"63";

/// Consumes exactly one separating space.
///
/// A record with two spaces in a row fails here or at the next field's first byte,
/// which is how `docs/fen.md` A2 is enforced without collapsing runs of whitespace.
fn expect_space(bytes: &[u8], offset: usize, field: Field) -> Result<usize, FenError> {
    match bytes.get(offset) {
        Some(b' ') => Ok(offset + 1),
        Some(&byte) => Err(FenError::InvalidByte { offset, byte }),
        None => Err(FenError::UnexpectedEnd { field }),
    }
}

/// Reads field 2, the active color (`docs/fen.md` §3).
fn scan_active_color(bytes: &[u8], offset: usize) -> Result<(Color, usize), FenError> {
    let Some(&byte) = bytes.get(offset) else {
        return Err(FenError::UnexpectedEnd {
            field: Field::ActiveColor,
        });
    };
    // `W` and `B` classify as invalid bytes, so §3's uppercase rule needs no test.
    let color = match CLASS_OF[usize::from(byte)] {
        ACTIVE_WHITE => Color::White,
        BLACK_BISHOP => Color::Black,
        _ => return Err(FenError::BadActiveColor { offset }),
    };
    Ok((color, offset + 1))
}

/// Reads field 3, castling availability (`docs/fen.md` §4).
///
/// This function is the Chess960 extension point. Shredder-FEN and X-FEN spell these
/// rights with rook file letters, which classify as invalid bytes here — as §8
/// requires of a standard-chess validator. Supporting them would additionally require
/// `CastlingRights` to store rook files rather than four fixed bits, so it is not a
/// parser-only change.
fn scan_castling(bytes: &[u8], offset: usize) -> Result<(CastlingRights, usize), FenError> {
    let Some(&first) = bytes.get(offset) else {
        return Err(FenError::UnexpectedEnd {
            field: Field::Castling,
        });
    };
    if CLASS_OF[usize::from(first)] == DASH {
        return Ok((CastlingRights::NONE, offset + 1));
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
            return Err(FenError::CastlingDuplicate { offset: cursor });
        }
        if bit > previous {
            return Err(FenError::CastlingOutOfOrder { offset: cursor });
        }
        previous = bit;
        rights |= bit;
        cursor += 1;
    }

    if rights == 0 {
        return Err(FenError::InvalidByte {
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
    active: Color,
) -> Result<(Option<Square>, usize), FenError> {
    let Some(&first) = bytes.get(offset) else {
        return Err(FenError::UnexpectedEnd {
            field: Field::EnPassant,
        });
    };
    if CLASS_OF[usize::from(first)] == DASH {
        return Ok((None, offset + 1));
    }
    if !is_file(CLASS_OF[usize::from(first)]) {
        return Err(FenError::BadEnPassantFile { offset });
    }

    let Some(&rank_byte) = bytes.get(offset + 1) else {
        return Err(FenError::UnexpectedEnd {
            field: Field::EnPassant,
        });
    };
    // §5.2: the rank is fully determined by the active color.
    let expected = EP_REQUIRED_RANK[active.index()];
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

/// Reads one decimal clock field (`docs/fen.md` §6, §7).
fn scan_clock(
    bytes: &[u8],
    offset: usize,
    field: Field,
    options: Options,
) -> Result<(u16, usize), FenError> {
    let mut value = 0u16;
    let mut digits = 0usize;
    let mut cursor = offset;
    while let Some(&byte) = bytes.get(cursor) {
        if !is_digit(CLASS_OF[usize::from(byte)]) {
            break;
        }
        value = value
            .checked_mul(10)
            .and_then(|scaled| scaled.checked_add(u16::from(byte & 0x0f)))
            .ok_or(FenError::ClockOverflow { field, offset })?;
        digits += 1;
        cursor += 1;
    }

    if digits == 0 {
        return Err(FenError::MissingDigits { field, offset });
    }
    // §6.3, §7.2: leading zeros are non-canonical unless the field is exactly `0`.
    if !options.allow_leading_zeros && digits > 1 && bytes[offset] == b'0' {
        return Err(FenError::LeadingZero { field, offset });
    }
    Ok((value, cursor))
}

/// Reads fields 1 through 4, which FEN and EPD share.
///
/// Returns the offset just past the en passant field.
pub(crate) fn scan_prefix(bytes: &[u8], position: &mut Position) -> Result<usize, FenError> {
    let offset = super::dfa::scan_placement(bytes, 0, position)?;
    let offset = expect_space(bytes, offset, Field::Placement)?;

    let (active, offset) = scan_active_color(bytes, offset)?;
    position.set_side_to_move(active);
    let offset = expect_space(bytes, offset, Field::ActiveColor)?;

    let (castling, offset) = scan_castling(bytes, offset)?;
    position.set_castling(castling);
    let offset = expect_space(bytes, offset, Field::Castling)?;

    let (en_passant, offset) = scan_en_passant(bytes, offset, active)?;
    position.set_en_passant(en_passant);
    Ok(offset)
}

/// Reads fields 5 and 6 and finishes the record.
fn scan_clocks(
    bytes: &[u8],
    offset: usize,
    position: &mut Position,
    options: Options,
) -> Result<(), FenError> {
    let offset = expect_space(bytes, offset, Field::EnPassant)?;
    let (halfmove, offset) = scan_clock(bytes, offset, Field::Halfmove, options)?;
    let offset = expect_space(bytes, offset, Field::Halfmove)?;

    let fullmove_start = offset;
    let (fullmove, offset) = scan_clock(bytes, offset, Field::Fullmove, options)?;
    // §7.1: the fullmove number starts at 1.
    if fullmove == 0 {
        return Err(FenError::FullmoveZero {
            offset: fullmove_start,
        });
    }
    if offset != bytes.len() {
        return Err(FenError::TrailingData { offset });
    }

    position.set_clocks(halfmove, fullmove);
    Ok(())
}

/// Applies the semantic rules of `docs/fen.md` §9 Stage B.
///
/// The rules run in specification order, S1 through S8, and the first failure is what the
/// caller sees — `docs/fen.md` requires exactly that ("validate in the order A1 → A8 → S1 →
/// S8 and report the **first** failing rule"). S4 sits between the two groups `board` can
/// decide for itself, which is why it is sequenced here rather than inside
/// [`Position`]: this module is the one that can see both halves.
pub(crate) fn check_stage_b(position: &Position, options: Options) -> Result<(), FenError> {
    position
        .check_placement_rules()
        .map_err(|rule| FenError::Illegal { rule })?;

    check_side_not_to_move_in_check(position)?;

    position
        .check_state_rules()
        .map_err(|rule| FenError::Illegal { rule })?;

    if options.en_passant == EpConvention::Strict {
        check_en_passant_available(position)?;
    }
    Ok(())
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
    let mover = position.side_to_move();
    let mut kings = position.pieces(mover.opposite(), PieceKind::King);

    let Some(king) = kings.pop_lsb() else {
        return Ok(());
    };

    if is_attacked_by::<Gen>(position, king, mover) {
        Err(FenError::Illegal {
            rule: LegalityRule::SideNotToMoveInCheck,
        })
    } else {
        Ok(())
    }
}

/// S6, strict convention only: the capture must actually be available to the mover.
fn check_en_passant_available(position: &Position) -> Result<(), FenError> {
    let Some(target) = position.en_passant() else {
        return Ok(());
    };
    let mover = position.side_to_move();
    // The pushed pawn stands directly in front of the target, from the mover's view.
    let pawn_index = match target.rank().index() {
        5 => target.index() - 8,
        _ => target.index() + 8,
    };
    let pawn_square = Square::ALL[usize::from(pawn_index)];
    let pawn_file = pawn_square.file().index();

    let friendly_pawns = position.pieces(mover, PieceKind::Pawn);
    let adjacent = [
        pawn_file.checked_sub(1),
        (pawn_file + 1 < 8).then_some(pawn_file + 1),
    ];
    let available = adjacent.into_iter().flatten().any(|file| {
        let square = Square::from_coords(
            crate::board::File::ALL[usize::from(file)],
            pawn_square.rank(),
        );
        friendly_pawns.contains(square)
    });

    if available {
        Ok(())
    } else {
        Err(FenError::Illegal {
            rule: crate::board::LegalityRule::EnPassant,
        })
    }
}

/// Parses a complete six-field FEN record.
pub(crate) fn parse_record(bytes: &[u8], options: Options) -> Result<Position, FenError> {
    let mut position = Position::empty();
    let offset = scan_prefix(bytes, &mut position)?;
    scan_clocks(bytes, offset, &mut position, options)?;
    if options.stage_b {
        check_stage_b(&position, options)?;
    }
    Ok(position)
}
