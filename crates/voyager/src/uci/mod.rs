//! Universal Chess Interface (UCI) protocol codec.
//!
//! This module is a codec and nothing more: it turns GUI-to-engine lines into
//! [`Command`] values and renders engine-to-GUI [`Response`] values. It owns no
//! I/O loop and no search state, so it can be tested without an engine — the
//! binary target owns both. The protocol is specified in `docs/uci.md` at the
//! repository root.

mod command;
mod response;

pub use command::{Command, UciParseError};
pub use response::Response;
