//! What a search may spend: the search's own view of `go`.
//!
//! `search` never depends on `uci`, which is a codec. [`control`](crate::control) translates a
//! `go` command into these limits. It picks the side to move's clock and folds in the
//! `Move Overhead` option.

use std::time::Duration;

use super::strength::Strength;
use crate::movegen::Move;

/// The limits of one search. The default value is unlimited: search until stopped, or until
/// the maximum depth.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Limits {
    /// The side to move's remaining clock time.
    pub time: Option<Duration>,
    /// The side to move's increment per move.
    pub increment: Duration,
    /// Moves until the next time control.
    pub moves_to_go: Option<u64>,
    /// Search exactly this long.
    pub move_time: Option<Duration>,
    /// Search at most this many plies.
    pub depth: Option<u32>,
    /// Search at most this many nodes.
    pub nodes: Option<u64>,
    /// Search until stopped, ignoring every time limit.
    pub infinite: bool,
    /// Start in ponder mode: no time limit applies until `ponderhit`.
    pub ponder: bool,
    /// `Move Overhead`, subtracted from the hard limit (D-31, D-36).
    pub move_overhead: Duration,
    /// Restrict the root to these moves, already resolved against the root position. Empty
    /// means every legal move.
    pub searchmoves: Vec<Move>,
    /// Play weaker, at this level (D-46). `None`, the default, is full strength.
    pub strength: Option<Strength>,
}
