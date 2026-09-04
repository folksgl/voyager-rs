//! Engine-to-GUI responses.

use std::fmt;

/// A response sent from the engine to the GUI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    /// The engine's name.
    IdName(String),
    /// The engine's author.
    IdAuthor(String),
    /// Sent after `uci`, once identification and options are done.
    UciOk,
    /// Sent in reply to `isready`.
    ReadyOk,
}

impl fmt::Display for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IdName(name) => write!(f, "id name {name}"),
            Self::IdAuthor(author) => write!(f, "id author {author}"),
            Self::UciOk => f.write_str("uciok"),
            Self::ReadyOk => f.write_str("readyok"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_protocol_lines() {
        assert_eq!(
            Response::IdName("Voyager".into()).to_string(),
            "id name Voyager"
        );
        assert_eq!(Response::UciOk.to_string(), "uciok");
    }
}
