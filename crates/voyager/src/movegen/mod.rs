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
//!
//! **Stubs in place.** [`generate`] (S1.8), [`is_legal`] (S1.8) and [`is_pseudo_legal`]
//! (S4.1) have their final signatures and inert bodies: they generate nothing and accept
//! nothing. Everything above them (perft, `uci::resolve`, the search) is already wired to
//! them. `grep -rn 'STUB(S' src/` lists every seam.

mod attacks;
mod generate;
mod legality;
mod magic;
mod make;
mod moves;
mod perft;
#[cfg(test)]
pub(crate) mod test_support;

pub use attacks::{
    RayWalk, SlidingAttacks, is_attacked_by, king_attacks, knight_attacks, pawn_attacks,
};
pub use generate::generate;
pub use legality::{is_legal, is_pseudo_legal};
pub use magic::{Magic, bishop_relevant_occupancy, rook_relevant_occupancy};
pub use make::{Undo, make_move, unmake_move};
pub use perft::{divide, perft};
// The evaluation turns moves into feature changes with the same rules make/unmake use.
pub(crate) use make::{castling_rook_squares, en_passant_victim};
pub use moves::{Move, MoveFlag, MoveList, MoveParseError};

/// The sliding-attack backend the engine actually uses.
///
/// D-7's shipped path is this alias, so no type parameter reaches search code and no call is
/// virtual (rec 2.5). Every caller that does not deliberately want the oracle names the alias
/// rather than a concrete type, which is what made S1.6's switch from `RayWalk` to `Magic` a
/// one-line change rather than a search-and-replace.
///
/// D-40's authoritative perft deliberately does **not** use this — it names `RayWalk`
/// directly, so no magic table participates in the run that verifies the magic tables.
pub(crate) type Gen = Magic;
