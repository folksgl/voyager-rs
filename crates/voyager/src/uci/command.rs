//! GUI-to-engine commands.

use std::str::FromStr;

use thiserror::Error;

/// A command sent from the GUI to the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Ask the engine to identify itself and report `uciok`.
    Uci,
    /// Ask the engine to report `readyok` once it is ready.
    IsReady,
    /// Reset the engine for a new game.
    UciNewGame,
    /// Enable or disable extra debug output.
    Debug(bool),
    /// Stop calculating as soon as possible.
    Stop,
    /// Shut the engine down.
    Quit,
}

/// An error encountered while parsing a UCI command line.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum UciParseError {
    /// The line was blank or contained only whitespace.
    #[error("empty command")]
    Empty,
    /// The first token was not a command this engine understands.
    #[error("unknown command: {0}")]
    Unknown(String),
    /// The command was recognized but its arguments were malformed.
    #[error("bad arguments for `{command}`: {detail}")]
    BadArguments {
        /// The command whose arguments failed to parse.
        command: &'static str,
        /// What was wrong with them.
        detail: String,
    },
}

impl FromStr for Command {
    type Err = UciParseError;

    fn from_str(line: &str) -> Result<Self, Self::Err> {
        let mut tokens = line.split_whitespace();
        let head = tokens.next().ok_or(UciParseError::Empty)?;
        match head {
            "uci" => Ok(Self::Uci),
            "isready" => Ok(Self::IsReady),
            "ucinewgame" => Ok(Self::UciNewGame),
            "stop" => Ok(Self::Stop),
            "quit" => Ok(Self::Quit),
            "debug" => match tokens.next() {
                Some("on") => Ok(Self::Debug(true)),
                Some("off") => Ok(Self::Debug(false)),
                other => Err(UciParseError::BadArguments {
                    command: "debug",
                    detail: format!("expected `on` or `off`, found {other:?}"),
                }),
            },
            other => Err(UciParseError::Unknown(other.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simple_commands() {
        assert_eq!("uci".parse::<Command>().unwrap(), Command::Uci);
        assert_eq!("  isready  ".parse::<Command>().unwrap(), Command::IsReady);
        assert_eq!("debug on".parse::<Command>().unwrap(), Command::Debug(true));
    }

    #[test]
    fn reports_unknown_and_empty() {
        assert_eq!("".parse::<Command>(), Err(UciParseError::Empty));
        assert!(matches!(
            "frobnicate".parse::<Command>(),
            Err(UciParseError::Unknown(_))
        ));
        assert!(matches!(
            "debug maybe".parse::<Command>(),
            Err(UciParseError::BadArguments { .. })
        ));
    }
}
