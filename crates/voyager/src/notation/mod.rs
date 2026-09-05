//! Position and move notation: reading and writing the text forms of a game.
//!
//! D-38 fixes the surface — read and write FEN, read EPD, emit UCI long algebraic
//! coordinate moves. This module is a leaf: it depends on [`board`](crate::board)
//! and on nothing above it.

pub mod fen;
