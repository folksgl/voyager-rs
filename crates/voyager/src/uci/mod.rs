//! Universal Chess Interface (UCI) protocol codec.
//!
//! This module is a codec and nothing more. It turns GUI-to-engine lines into [`Command`]
//! values and renders engine-to-GUI [`Response`] values. It owns no I/O loop and no search
//! state, so it can be tested without an engine. The binary target owns the loop and
//! [`control`](crate::control) owns the state. The protocol is specified in `docs/uci.md` at
//! the repository root.
//!
//! The one position-aware piece is [`resolve`], which matches an incoming move token against
//! the generated moves. D-38 places it here, beside its only caller.

mod command;
mod response;

pub use command::{Command, Go, UciParseError, resolve};
pub use response::{Info, OptionDecl, OptionKind, Response, Score};
