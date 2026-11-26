//! Serialization back to a FEN record.
//!
//! The mailbox makes this a straight-line walk, so the bitboards are unused here: the
//! output order is fixed, which makes a linear scan cheaper than iterating set bits.

use crate::board::{CastlingRights, Position};
use crate::board::{Color, Square};

use super::MAX_FEN_LEN;
use super::byte_class::PIECE_LETTERS;

/// Appends `byte` to `buf` at `len`, advancing it.
fn push(buf: &mut [u8; MAX_FEN_LEN], len: &mut usize, byte: u8) {
    buf[*len] = byte;
    *len += 1;
}

/// Appends the decimal spelling of `value`.
fn push_number(buf: &mut [u8; MAX_FEN_LEN], len: &mut usize, value: u16) {
    // u16::MAX is five digits; write them in reverse, then copy back in order.
    let mut digits = [0u8; 5];
    let mut count = 0usize;
    let mut remaining = value;
    loop {
        digits[count] = b'0' + u8::try_from(remaining % 10).unwrap_or(0);
        count += 1;
        remaining /= 10;
        if remaining == 0 {
            break;
        }
    }
    while count > 0 {
        count -= 1;
        push(buf, len, digits[count]);
    }
}

/// Writes `position` as a FEN record into `buf`, returning the number of bytes written.
pub(crate) fn write_record(position: &Position, buf: &mut [u8; MAX_FEN_LEN]) -> usize {
    let mut len = 0usize;

    // Field 1: ranks 8 down to 1, files a through h.
    for rank_index in (0..8usize).rev() {
        let mut empty_run = 0u8;
        for file_index in 0..8usize {
            let square = Square::ALL[rank_index * 8 + file_index];
            if let Some(piece) = position.piece_at(square) {
                if empty_run > 0 {
                    push(buf, &mut len, b'0' + empty_run);
                    empty_run = 0;
                }
                push(
                    buf,
                    &mut len,
                    PIECE_LETTERS[piece.kind.index() * 2 + piece.color.index()],
                );
            } else {
                empty_run += 1;
            }
        }
        if empty_run > 0 {
            push(buf, &mut len, b'0' + empty_run);
        }
        if rank_index > 0 {
            push(buf, &mut len, b'/');
        }
    }

    push(buf, &mut len, b' ');
    push(
        buf,
        &mut len,
        match position.side_to_move() {
            Color::White => b'w',
            Color::Black => b'b',
        },
    );

    // Field 3: emitted in canonical KQkq order by construction, so the writer cannot
    // produce a §4.2 violation.
    push(buf, &mut len, b' ');
    let castling = position.castling();
    if castling.is_empty() {
        push(buf, &mut len, b'-');
    } else {
        for (right, byte) in [
            (CastlingRights::WHITE_KING, b'K'),
            (CastlingRights::WHITE_QUEEN, b'Q'),
            (CastlingRights::BLACK_KING, b'k'),
            (CastlingRights::BLACK_QUEEN, b'q'),
        ] {
            if castling.contains(right) {
                push(buf, &mut len, byte);
            }
        }
    }

    push(buf, &mut len, b' ');
    if let Some(square) = position.en_passant() {
        push(buf, &mut len, b'a' + square.file().index());
        push(buf, &mut len, b'1' + square.rank().index());
    } else {
        push(buf, &mut len, b'-');
    }

    push(buf, &mut len, b' ');
    push_number(buf, &mut len, position.halfmove_clock());
    push(buf, &mut len, b' ');
    push_number(buf, &mut len, position.fullmove_number());

    len
}
