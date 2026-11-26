//! Universal Chess Interface (UCI) protocol codec.
//!
//! This module is a codec and nothing more. It covers both directions of `docs/uci.md`:
//! GUI-to-engine lines parse into [`Command`] values and render back, and engine-to-GUI
//! [`Response`] values render into lines and parse back. It owns no I/O loop and no search
//! state, so it can be tested without an engine. The binary target owns the I/O threads and
//! [`control`](crate::control) owns the state.
//!
//! The one position-aware piece is [`resolve`], which matches an incoming move token against
//! the generated moves. D-38 places it here, beside its only caller.

mod command;
mod error;
mod lex;
mod response;

pub use command::{Command, Go, Register, resolve};
pub use error::UciParseError;
pub use response::{Bound, CurrLine, Info, OptionDecl, OptionKind, Response, Score, Status};
