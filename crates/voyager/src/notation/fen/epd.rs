//! Extended Position Description (EPD) parsing.
//!
//! EPD is **not** a truncated FEN. It is FEN's first four fields followed by zero or
//! more `;`-terminated operations, with the two move counters returning as the optional
//! `hmvc` and `fmvn` operations (defaulting to 0 and 1). Test suites in the wild are
//! written this way:
//!
//! ```text
//! 2rr3k/pp3pp1/1nnqbN1p/3pN3/2pP4/2P3Q1/PPB4P/R4RK1 w - - bm Qg6; id "WAC.001";
//! ```

use crate::board::Position;

use super::ParseOptions;
use super::error::{FenError, Field};
use super::parse::{check_legality, check_move_counter_range, scan_first_four_fields};

/// Whether `byte` may appear in an opcode.
fn is_opcode_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Reads one operand, returning the offset just past it.
///
/// A quoted operand may contain spaces and semicolons, so it cannot be found by
/// splitting on either.
fn skip_operand(bytes: &[u8], offset: usize) -> Result<usize, FenError> {
    if bytes.get(offset) == Some(&b'"') {
        let mut cursor = offset + 1;
        while let Some(&byte) = bytes.get(cursor) {
            if byte == b'"' {
                return Ok(cursor + 1);
            }
            cursor += 1;
        }
        return Err(FenError::MalformedEpdOperation { offset });
    }

    let mut cursor = offset;
    while let Some(&byte) = bytes.get(cursor) {
        if byte == b' ' || byte == b';' {
            break;
        }
        cursor += 1;
    }
    Ok(cursor)
}

/// The value of an `hmvc` (halfmove clock) or `fmvn` (fullmove number) operand that starts at
/// `start`.
///
/// Anything but a run of digits, a quoted operand included, is a malformed operation. A run
/// of digits is held to the same range as the FEN field it stands in for.
fn move_counter_operand(
    operand: &[u8],
    field: Field,
    opcode_start: usize,
    start: usize,
) -> Result<u16, FenError> {
    if operand.is_empty() || !operand.iter().all(u8::is_ascii_digit) {
        return Err(FenError::MalformedEpdOperation {
            offset: opcode_start,
        });
    }
    let value = operand.iter().try_fold(0u16, |value, &byte| {
        value.checked_mul(10)?.checked_add(u16::from(byte - b'0'))
    });
    check_move_counter_range(value, field, start)
}

/// Parses an EPD record and applies the legality rules, which EPD never skips.
pub(crate) fn parse_epd_record(bytes: &[u8], options: ParseOptions) -> Result<Position, FenError> {
    let mut position = Position::empty();
    let mut offset = scan_first_four_fields(bytes, &mut position)?;

    let mut halfmove = 0u16;
    let mut fullmove = 1u16;
    // Where the `fmvn` operand began, for a `FullmoveZero` report.
    let mut fullmove_offset = 0usize;

    while offset < bytes.len() {
        // Operations are separated from the fields, and from each other, by one space.
        if bytes[offset] != b' ' {
            return Err(FenError::UnexpectedByte {
                field: Field::EpdOperations,
                offset,
                byte: bytes[offset],
            });
        }
        offset += 1;
        if offset >= bytes.len() {
            break;
        }

        let opcode_start = offset;
        while bytes.get(offset).is_some_and(|&byte| is_opcode_byte(byte)) {
            offset += 1;
        }
        if offset == opcode_start {
            return Err(FenError::MalformedEpdOperation {
                offset: opcode_start,
            });
        }
        let opcode = &bytes[opcode_start..offset];

        // Operands run until the terminating semicolon.
        let mut first_operand: Option<(usize, usize)> = None;
        loop {
            match bytes.get(offset) {
                None | Some(b';') => break,
                Some(b' ') => {
                    offset += 1;
                    if matches!(bytes.get(offset), None | Some(b';')) {
                        continue;
                    }
                    let start = offset;
                    offset = skip_operand(bytes, offset)?;
                    if first_operand.is_none() {
                        first_operand = Some((start, offset));
                    }
                }
                Some(_) => {
                    return Err(FenError::MalformedEpdOperation {
                        offset: opcode_start,
                    });
                }
            }
        }
        if bytes.get(offset) == Some(&b';') {
            offset += 1;
        }

        if matches!(opcode, b"hmvc" | b"fmvn") {
            let (start, end) = first_operand.ok_or(FenError::MalformedEpdOperation {
                offset: opcode_start,
            })?;
            let field = if opcode == b"hmvc" {
                Field::HalfmoveClock
            } else {
                Field::FullmoveNumber
            };
            let value = move_counter_operand(&bytes[start..end], field, opcode_start, start)?;
            if opcode == b"hmvc" {
                halfmove = value;
            } else {
                fullmove = value;
                fullmove_offset = start;
            }
        }
    }

    if fullmove == 0 {
        return Err(FenError::FullmoveZero {
            offset: fullmove_offset,
        });
    }
    position.set_move_counters(halfmove, fullmove);
    check_legality(&position, options)?;
    Ok(position)
}
