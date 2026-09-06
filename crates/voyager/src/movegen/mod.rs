//! Move representation, attack generation, and the legal-move generator.
//!
//! This module sits directly above [`board`](crate::board) in D-5's one-way layering: it
//! reads a [`Position`](crate::board::Position) and produces moves, and nothing in `board`
//! may depend on it. The consequence worth naming is that `Move` is a `movegen` type, so
//! there is no `Position::is_pseudo_legal` — it is `movegen::is_pseudo_legal(&Position,
//! Move)`, a free function, arriving at S4.1 (INVARIANT 15, rec 2.2).
//!
//! Everything here is **infallible** (rec 3.1). Generation, legality, make/unmake and perft
//! return values rather than `Result`, because under D-12 the caller has already filtered
//! and a `Result` would put a branch in the hottest loop in the engine to express a caller
//! bug. The one exception is the move codec's [`MoveParseError`], which reads untrusted text.
//!
//! Stage 1 fills this module in checkpoint order: the move vocabulary here at S1.3, attack
//! generation at S1.4 and S1.6, bulk generation and legality at S1.8, and evasions at S1.9.

mod attacks;
mod moves;

pub use attacks::{RayWalk, SlidingAttacks, king_attacks, knight_attacks, pawn_attacks};
pub use moves::{Move, MoveFlag, MoveList, MoveParseError};
