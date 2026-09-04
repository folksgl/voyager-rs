//! Core vocabulary types shared by every Voyager crate.
//!
//! This crate has no dependencies, which is what keeps the workspace's
//! dependency graph acyclic: everything else may depend on `voyager-core`,
//! and `voyager-core` depends on nothing.

mod piece;
mod square;

pub use piece::{Color, Piece, PieceKind};
pub use square::{File, Rank, Square};
