//! The evaluation (D-25): NNUE, inferred by the net project's crate.
//!
//! The net and its arithmetic come from the inference crate; this module owns what depends on
//! Voyager's types — the embedded net file, turning moves into feature changes, the refresh
//! policy — and the single concrete [`evaluate`] call (INVARIANT 23).

mod accumulator;
pub mod net;
pub mod score;

pub use accumulator::Accumulators;
pub(crate) use accumulator::RefreshCache;
pub(crate) use accumulator::delta;
pub use voyager_nnue::Network;

use crate::board::{Color, Position};

/// The static evaluation of `position`, in centipawns from the side to move's point of view,
/// clamped strictly inside the normal-eval band (D-26).
///
/// `accumulators` must be the current ply's, kept in step with `position` by refreshes and
/// incremental updates. Colour-symmetric by construction: `evaluate(pos) ==
/// evaluate(pos.mirror())` (D-28). Contempt never enters here (INVARIANT 27).
#[must_use]
pub fn evaluate(net: &Network, position: &Position, accumulators: &Accumulators) -> i32 {
    let us = position.side_to_move();
    let pieces = (position.by_color(Color::White) | position.by_color(Color::Black)).count();
    let raw = voyager_nnue::evaluate(
        net,
        accumulators.perspective(us),
        accumulators.perspective(us.opposite()),
        u8::try_from(pieces).unwrap_or(u8::MAX),
    );
    score::clamp_eval(raw)
}
