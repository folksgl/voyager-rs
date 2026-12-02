//! Move representation, attack generation, and the legal-move generator.
//!
//! This module sits directly above [`board`](crate::board) in D-5's one-way layering: it
//! reads a [`Position`](crate::board::Position) and produces moves, and nothing in `board`
//! may depend on it. The consequence worth naming is that `Move` is a `movegen` type, so
//! there is no `Position::is_pseudo_legal` — it is `movegen::is_pseudo_legal(&Position,
//! Move)`, a free function (INVARIANT 15, rec 2.2).
//!
//! Everything on the search path is **infallible** (rec 3.1). Generation, legality,
//! make/unmake and perft return values rather than `Result`, because under D-12 the caller has
//! already filtered and a `Result` would put a branch in the hottest loop in the engine to
//! express a caller bug. The two exceptions are off that path: the move codec's
//! [`MoveParseError`], which reads untrusted text, and the [`PerftMismatch`] D-40's checked
//! perft reports when the legality filter and making the move disagree, or when the evasion
//! generator and full generation do.
//!
//! # How a node uses this module
//!
//! D-12 generates **pseudo-legal** moves and verifies each one lazily, as it is used:
//!
//! ```
//! use voyager::board::Position;
//! use voyager::movegen::{CheckInfo, MoveList, generate, is_legal, make_move, unmake_move};
//!
//! let mut position = Position::startpos();
//! let check_info = CheckInfo::new(&position); // checkers and pins, once per node (D-10)
//! let mut list = MoveList::new(); // fixed size, on the stack (D-15)
//! generate(&position, &mut list);
//! let mut legal = 0;
//! for &m in list.as_slice() {
//!     if !is_legal(&position, &check_info, m) {
//!         continue;
//!     }
//!     let undo = make_move(&mut position, m);
//!     legal += 1; // search the child here
//!     unmake_move(&mut position, m, undo);
//! }
//! assert_eq!(legal, 20);
//! ```
//!
//! A node whose side to move is in check calls [`evasions`] instead of [`generate`] (D-20). It
//! takes the same `CheckInfo` and produces only king moves, captures of the checker and blocks,
//! so the filter loop above runs over a handful of moves rather than the whole list. The
//! filtered result is the same set either way (INVARIANT 12).
//!
//! Generation, the check and pin masks and the legality test are all generic over D-7's
//! sliding-attack backend. The functions above use the shipped `Magic` backend; perft's
//! `divide_with::<RayWalk>` is D-40's authoritative run, in which no magic table participates.
//!
//! Stage 1 fills this module in checkpoint order: the move vocabulary here at S1.3, attack
//! generation at S1.4 and S1.6, bulk generation and legality at S1.8, evasions at S1.9, and
//! perft's modes at S1.10. Stage 4 added [`is_pseudo_legal`] (S4.1), the validator every
//! transposition-table move passes before it is played, and the ordering primitives (S4.2):
//! [`see`], D-20's swap-list exchange evaluator, and [`mvv_lva`] with [`captured_kind`] and
//! quiescence's [`tactical_key`].

mod attacks;
mod check;
mod evasions;
mod generate;
mod legality;
mod magic;
mod make;
mod moves;
mod ordering;
mod perft;
mod rays;
mod see;
#[cfg(test)]
pub(crate) mod test_support;

pub use attacks::{
    RayWalk, SlidingAttacks, is_attacked_by, king_attacks, knight_attacks, pawn_attacks,
};
pub use check::CheckInfo;
pub(crate) use check::in_check;
pub use evasions::evasions;
pub use generate::generate;
// Quiescence generates only the tactical moves (D-20).
pub(crate) use generate::{generate_quiets, generate_tacticals};
pub use legality::{is_legal, is_pseudo_legal};
pub use magic::{Magic, bishop_relevant_occupancy, rook_relevant_occupancy};
pub use make::{Undo, make_move, unmake_move};
pub use perft::{
    ExpectedStats, PerftCase, PerftMismatch, PerftMode, PerftStats, STANDARD_SUITE, divide,
    divide_with, perft, perft_stats,
};
// The evaluation turns moves into feature changes with the same rules make/unmake use.
pub(crate) use make::{
    NullUndo, castling_rook_squares, en_passant_victim, make_null_move, unmake_null_move,
};
pub use moves::{Move, MoveFlag, MoveList, MoveParseError};
pub use ordering::{captured_kind, mvv_lva, tactical_key};
pub use see::{SEE_VALUES, see};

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
