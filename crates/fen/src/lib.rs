//! Forsyth-Edwards Notation (FEN) parsing and serialization.
//!
//! The notation is specified in `docs/fen.md` at the repository root.

use thiserror::Error;

/// The starting position, in FEN.
pub const STARTING_POSITION: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// An error encountered while parsing a FEN string.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum FenError {
    /// The record did not have the six space-separated fields FEN requires.
    #[error("expected 6 fields in FEN record, found {0}")]
    FieldCount(usize),
}

/// Splits a FEN record into its six fields.
///
/// # Errors
///
/// Returns [`FenError::FieldCount`] if the record does not have exactly six
/// space-separated fields.
pub fn fields(record: &str) -> Result<[&str; 6], FenError> {
    let parts: Vec<&str> = record.split_whitespace().collect();
    <[&str; 6]>::try_from(parts.as_slice()).map_err(|_| FenError::FieldCount(parts.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_starting_position() {
        let fields = fields(STARTING_POSITION).unwrap();
        assert_eq!(fields[1], "w");
        assert_eq!(fields[5], "1");
    }

    #[test]
    fn rejects_short_record() {
        assert_eq!(fields("8/8/8/8/8/8/8/8 w"), Err(FenError::FieldCount(2)));
    }
}
