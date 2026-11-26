//! Bulk pseudo-legal move generation (D-12, D-14, D-15).
//!
//! **STUB(S1.8).** This is the seam the real generator fills. It has the signature the search,
//! perft and `uci::resolve` already call, and it generates nothing. S1.8 replaces the body:
//! - node-local `CheckInfo` (checker and pin masks)
//! - the en-passant special case
//! - generation over D-7's attack backend through the [`Gen`](super::Gen) alias
//!
//! The signature is meant to stay as it is.

use super::MoveList;
use crate::board::Position;

/// Writes every pseudo-legal move for the side to move into `list`, replacing what was there.
///
/// Pseudo-legal means the move may leave the mover's own king in check. Filter each move
/// through [`is_legal`](super::is_legal) before playing it (D-12).
///
/// **STUB(S1.8):** always leaves `list` empty.
pub fn generate(position: &Position, list: &mut MoveList) {
    let _ = position;
    list.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stub_generates_nothing() {
        // STUB(S1.8): replace with the real generator's tests.
        let mut list = MoveList::new();
        generate(&Position::startpos(), &mut list);
        assert_eq!(list.len(), 0);
    }
}
