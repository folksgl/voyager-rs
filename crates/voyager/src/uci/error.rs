//! The one parse error both directions share.

use thiserror::Error;

/// An error encountered while parsing a UCI line, in either direction.
///
/// None of these is fatal: the protocol requires a receiver to ignore what it does not
/// understand (`docs/uci.md` §2.5). The caller decides whether to report it.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum UciParseError {
    /// The line was blank or contained only whitespace (§2.1 rule 4). It carries no meaning.
    #[error("empty command")]
    Empty,
    /// No token on the line was a keyword for this direction (§2.5 rule 13). The spec says to
    /// ignore such a line, as if it were empty.
    #[error("unknown command: {0}")]
    Unknown(String),
    /// The command was recognized but its arguments were malformed (§2.5 rule 14).
    #[error("bad arguments for `{command}`: {detail}")]
    BadArguments {
        /// The command whose arguments failed to parse.
        command: &'static str,
        /// What was wrong with them.
        detail: String,
    },
}

/// Builds a [`UciParseError::BadArguments`].
pub(super) fn bad(command: &'static str, detail: impl Into<String>) -> UciParseError {
    UciParseError::BadArguments {
        command,
        detail: detail.into(),
    }
}
