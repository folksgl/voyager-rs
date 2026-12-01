//! Voyager, a UCI chess engine.
//!
//! The engine is one crate because board state, move generation, evaluation and
//! search are a single optimization domain: they inline into each other without
//! relying on link-time optimization, and `Position`'s representation invariants
//! (D-6, D-10) stay private to [`board`] rather than being forced public by a
//! crate boundary. Separate packages exist only for tools carrying dependencies
//! the engine must not link. See `docs/decisions/D-05-module-boundaries-crate-layout.md`.
//!
//! Modules are layered one way: [`board`] depends on nothing above it, [`movegen`]
//! on `board`, [`eval`] on both, [`search`] on all three, and [`control`] (game state,
//! options and the search lifecycle) on everything. [`notation`] and [`uci`] are
//! codecs. `uci::resolve` reads `movegen`, as D-38 places it. The binary target is the
//! only place that owns I/O. [`bench`](mod@bench), D-39's functional signature, sits
//! above `control`.

pub mod bench;
pub mod board;
pub mod control;
pub mod eval;
pub mod genfens;
pub mod movegen;
pub mod notation;
pub mod search;
pub mod uci;
