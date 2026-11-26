//! Legality tests over generated and untrusted moves (D-12, D-19).
//!
//! **STUB(S1.8, S4.1).** Both functions answer `false`, which is the safe default: the search
//! plays nothing it can't prove legal, and a transposition-table move is never trusted.

use super::Move;
use crate::board::Position;

/// Whether the pseudo-legal move `m` leaves the mover's own king safe (D-12's lazy filter).
///
/// `m` must come from [`generate`](super::generate) for this `position`.
///
/// **STUB(S1.8):** always `false`.
#[must_use]
pub fn is_legal(position: &Position, m: Move) -> bool {
    let _ = (position, m);
    false
}

/// Whether `m`, a move from an untrusted source such as the transposition table, is
/// pseudo-legal in `position` (D-19, INVARIANT 15).
///
/// This is a free function rather than a `Position` method because `Move` belongs to
/// `movegen`. A `board` method taking one would invert the layering.
///
/// **STUB(S4.1):** always `false`.
#[must_use]
pub fn is_pseudo_legal(position: &Position, m: Move) -> bool {
    let _ = (position, m);
    false
}
