//! Byte classes: what each byte of a record can be.
//!
//! Every input byte maps to a dense class id in `0..=33`. The class is only ever used
//! to decide what a byte *is*; payload values (a digit's value, a file's index) are
//! recovered by arithmetic on the byte itself, which is already in a register.
//!
//! Bytes are polysemous — `b` is a black bishop, the active color Black, and file b —
//! so a byte has exactly one class and the *field being parsed* decides its role. That
//! is why one table serves all six fields.

/// A byte that may not appear anywhere in a record.
pub(crate) const OUTSIDE_ALPHABET: u8 = 0;
/// Lowest piece-letter class.
pub(crate) const PIECE_LETTER_MIN: u8 = 1;
/// Highest piece-letter class.
pub(crate) const PIECE_LETTER_MAX: u8 = 12;
/// Class of the digit `0`; digit `d` has class `DIGIT_BASE + d`.
pub(crate) const DIGIT_BASE: u8 = 13;
/// Highest digit class, that of `9`.
pub(crate) const DIGIT_MAX: u8 = 22;
/// Lowest class of a file letter other than `b`, that of `a`.
const FILE_LETTER_MIN: u8 = 23;
/// Highest class of a file letter other than `b`, that of `h`.
const FILE_LETTER_MAX: u8 = 29;
/// Class of the byte `w`.
pub(crate) const LOWERCASE_W: u8 = 30;
/// Class of the byte `/`.
pub(crate) const SLASH: u8 = 31;
/// Class of the byte ` `.
pub(crate) const SPACE: u8 = 32;
/// Class of the byte `-`.
pub(crate) const DASH: u8 = 33;
/// The number of distinct classes. Only the table tests need to name it.
#[cfg(test)]
pub(crate) const CLASS_COUNT: usize = 34;
/// Class of the byte `b`, which is the black bishop, the active color Black and file b.
pub(crate) const LOWERCASE_B: u8 = 6;

/// White's piece letters in `PieceKind` index order.
const WHITE_PIECE_LETTERS: [u8; 6] = *b"PNBRQK";
/// Black's piece letters in `PieceKind` index order.
const BLACK_PIECE_LETTERS: [u8; 6] = *b"pnbrqk";
/// File letters other than `b`, which reuses the black-bishop class.
const FILES_EXCEPT_B: [u8; 7] = *b"acdefgh";

/// The letter for each piece, indexed by `kind * 2 + color` — the exact inverse of the
/// piece class layout, so `PIECE_LETTERS[class - 1]` recovers the letter.
pub(crate) const PIECE_LETTERS: [u8; 12] = *b"PpNnBbRrQqKk";

/// Builds the byte classification table.
// Table builders run in const context, where `usize::from` is not callable, so the
// index and value casts have to be written as `as`.
#[allow(clippy::cast_lossless, clippy::cast_possible_truncation)]
const fn build_class_table() -> [u8; 256] {
    let mut table = [OUTSIDE_ALPHABET; 256];

    let mut kind = 0usize;
    while kind < 6 {
        table[WHITE_PIECE_LETTERS[kind] as usize] = (PIECE_LETTER_MIN as usize + kind * 2) as u8;
        table[BLACK_PIECE_LETTERS[kind] as usize] =
            (PIECE_LETTER_MIN as usize + kind * 2 + 1) as u8;
        kind += 1;
    }

    let mut digit = 0usize;
    while digit < 10 {
        table[b'0' as usize + digit] = (DIGIT_BASE as usize + digit) as u8;
        digit += 1;
    }

    let mut file = 0usize;
    while file < 7 {
        table[FILES_EXCEPT_B[file] as usize] = (FILE_LETTER_MIN as usize + file) as u8;
        file += 1;
    }

    table[b'w' as usize] = LOWERCASE_W;
    table[b'/' as usize] = SLASH;
    table[b' ' as usize] = SPACE;
    table[b'-' as usize] = DASH;
    table
}

/// The class of every byte value.
pub(crate) const CLASS_OF: [u8; 256] = build_class_table();

/// Whether `class` is a piece letter.
pub(crate) const fn is_piece(class: u8) -> bool {
    class >= PIECE_LETTER_MIN && class <= PIECE_LETTER_MAX
}

/// Whether `class` is a decimal digit.
pub(crate) const fn is_digit(class: u8) -> bool {
    class >= DIGIT_BASE && class <= DIGIT_MAX
}

/// Whether `class` is a file letter `a`..`h`.
pub(crate) const fn is_file(class: u8) -> bool {
    (class >= FILE_LETTER_MIN && class <= FILE_LETTER_MAX) || class == LOWERCASE_B
}

/// The castling-rights bit for `class`, or zero if it is not a castling letter.
///
/// Bits descend in canonical `KQkq` order, so a parser enforcing "strictly decreasing"
/// enforces both the ordering and the uniqueness rules at once.
pub(crate) const fn castling_bit(class: u8) -> u8 {
    match class {
        11 => 0b1000, // 'K'
        9 => 0b0100,  // 'Q'
        12 => 0b0010, // 'k'
        10 => 0b0001, // 'q'
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An independently written classifier, used to check the generated table.
    fn reference_class(byte: u8) -> u8 {
        match byte {
            b'P' => 1,
            b'p' => 2,
            b'N' => 3,
            b'n' => 4,
            b'B' => 5,
            b'b' => 6,
            b'R' => 7,
            b'r' => 8,
            b'Q' => 9,
            b'q' => 10,
            b'K' => 11,
            b'k' => 12,
            b'0'..=b'9' => 13 + (byte - b'0'),
            b'a' => 23,
            b'c' => 24,
            b'd' => 25,
            b'e' => 26,
            b'f' => 27,
            b'g' => 28,
            b'h' => 29,
            b'w' => 30,
            b'/' => 31,
            b' ' => 32,
            b'-' => 33,
            _ => 0,
        }
    }

    #[test]
    fn table_matches_reference_for_every_byte() {
        for byte in 0..=u8::MAX {
            assert_eq!(
                CLASS_OF[usize::from(byte)],
                reference_class(byte),
                "byte {byte:#04x}"
            );
        }
    }

    /// docs/fen.md §1: any byte outside the permitted set makes the record invalid.
    #[test]
    fn bytes_outside_the_character_set_are_invalid() {
        for byte in [b'\t', b'\n', b'\r', b'W', b'j', b'x', b';', 0x00, 0xff] {
            assert_eq!(
                CLASS_OF[usize::from(byte)],
                OUTSIDE_ALPHABET,
                "byte {byte:#04x}"
            );
        }
    }

    #[test]
    fn piece_letters_invert_the_piece_classes() {
        for byte in 0..=u8::MAX {
            let class = CLASS_OF[usize::from(byte)];
            if is_piece(class) {
                assert_eq!(PIECE_LETTERS[usize::from(class - 1)], byte);
            }
        }
    }

    #[test]
    fn castling_bits_descend_in_canonical_order() {
        let bits: Vec<u8> = (*b"KQkq")
            .into_iter()
            .map(|byte| castling_bit(CLASS_OF[usize::from(byte)]))
            .collect();
        assert_eq!(bits, vec![0b1000, 0b0100, 0b0010, 0b0001]);
        assert!(bits.windows(2).all(|pair| pair[0] > pair[1]));
        assert_eq!(castling_bit(CLASS_OF[usize::from(b'A')]), 0);
    }

    #[test]
    fn class_predicates_agree_with_the_table() {
        assert!(is_piece(CLASS_OF[usize::from(b'K')]));
        assert!(!is_piece(CLASS_OF[usize::from(b'1')]));
        assert!(is_digit(CLASS_OF[usize::from(b'0')]));
        assert!(is_digit(CLASS_OF[usize::from(b'9')]));
        assert!(!is_digit(CLASS_OF[usize::from(b'a')]));
        for byte in b'a'..=b'h' {
            assert!(is_file(CLASS_OF[usize::from(byte)]), "file {byte:#04x}");
        }
        assert!(!is_file(CLASS_OF[usize::from(b'j')]));
        assert!(!is_file(CLASS_OF[usize::from(b'B')]));
    }
}
