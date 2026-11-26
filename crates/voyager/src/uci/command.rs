//! GUI-to-engine commands, and the position-aware resolution of their move tokens.
//!
//! Parsing follows `docs/uci.md` §2 and §6. One input line yields one [`Command`]. Leading
//! tokens that are not command keywords are skipped (§2.5 rule 13). Once a keyword is found,
//! that command's grammar governs the rest of the line. Move tokens are read in their pure
//! spelling (`movegen::moves`), and [`resolve`] matches them against the position's generated
//! moves (D-38).

use std::str::FromStr;

use thiserror::Error;

use crate::board::Position;
use crate::movegen::{self, Move, MoveList};
use crate::notation::fen;

/// A command sent from the GUI to the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Ask the engine to identify itself and report `uciok`.
    Uci,
    /// Enable or disable extra debug output.
    Debug(bool),
    /// Ask the engine to report `readyok` once it is ready.
    IsReady,
    /// Set an option: `setoption name <id> [value <x>]`.
    SetOption {
        /// The option's name, rejoined with single spaces. Matched case-insensitively.
        name: String,
        /// The value, rejoined with single spaces, or `None` for a button.
        value: Option<String>,
    },
    /// Reset the engine for a new game.
    UciNewGame,
    /// Set up a position: `position (startpos | fen <fen>) [moves <move>*]`.
    Position {
        /// The position before any of `moves` is played.
        root: Position,
        /// Move tokens in their pure spelling, not yet resolved against any position. Pass
        /// each one through [`resolve`] before playing it.
        moves: Vec<Move>,
    },
    /// Start searching.
    Go(Go),
    /// `go perft <depth>`, D-35's one sanctioned extension. Not a search, and it emits no
    /// `bestmove` (INVARIANT 32).
    Perft(u8),
    /// Stop calculating as soon as possible.
    Stop,
    /// The opponent played the expected move, so the ponder search becomes a normal one.
    PonderHit,
    /// Shut the engine down.
    Quit,
}

/// The arguments of `go` (`docs/uci.md` §6.8). Every field is optional, so the default value
/// is bare `go`.
///
/// Integer operands saturate at `u64::MAX` rather than failing (§4 rule 5).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Go {
    /// Restrict the search to these moves. They are unresolved tokens, like
    /// [`Command::Position`]'s.
    pub searchmoves: Vec<Move>,
    /// Search in ponder mode.
    pub ponder: bool,
    /// White's remaining time, in milliseconds.
    pub wtime: Option<u64>,
    /// Black's remaining time, in milliseconds.
    pub btime: Option<u64>,
    /// White's increment per move, in milliseconds.
    pub winc: Option<u64>,
    /// Black's increment per move, in milliseconds.
    pub binc: Option<u64>,
    /// Moves until the next time control.
    pub movestogo: Option<u64>,
    /// Search this many plies only.
    pub depth: Option<u64>,
    /// Search this many nodes only.
    pub nodes: Option<u64>,
    /// Search for a mate in this many moves.
    pub mate: Option<u64>,
    /// Search exactly this many milliseconds.
    pub movetime: Option<u64>,
    /// Search until `stop`.
    pub infinite: bool,
}

/// An error encountered while parsing a UCI command line.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum UciParseError {
    /// The line was blank or contained only whitespace.
    #[error("empty command")]
    Empty,
    /// No token on the line was a command this engine understands.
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

/// The command keywords this engine accepts, for prefix skipping (§2.5 rule 13). `register`
/// is left out on purpose: D-35's surface does not include it.
const KEYWORDS: [&str; 11] = [
    "uci",
    "debug",
    "isready",
    "setoption",
    "ucinewgame",
    "position",
    "go",
    "stop",
    "ponderhit",
    "quit",
    "perft",
];

impl FromStr for Command {
    type Err = UciParseError;

    fn from_str(line: &str) -> Result<Self, Self::Err> {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let first = *tokens.first().ok_or(UciParseError::Empty)?;
        // `perft` is in KEYWORDS only so that `go perft` survives prefix skipping when a
        // junk token precedes `go`. On its own it is not a command.
        let start = tokens
            .iter()
            .position(|t| KEYWORDS.contains(t) && *t != "perft")
            .ok_or_else(|| UciParseError::Unknown(first.to_owned()))?;
        let head = tokens[start];
        let args = &tokens[start + 1..];

        // Trailing tokens after an argument-free command are ignored (§2.5 rule 16).
        match head {
            "uci" => Ok(Self::Uci),
            "isready" => Ok(Self::IsReady),
            "ucinewgame" => Ok(Self::UciNewGame),
            "stop" => Ok(Self::Stop),
            "ponderhit" => Ok(Self::PonderHit),
            "quit" => Ok(Self::Quit),
            "debug" => match args.first() {
                Some(&"on") => Ok(Self::Debug(true)),
                Some(&"off") => Ok(Self::Debug(false)),
                other => Err(bad(
                    "debug",
                    format!("expected `on` or `off`, found {other:?}"),
                )),
            },
            "setoption" => parse_setoption(args),
            "position" => parse_position(args),
            "go" => parse_go(args),
            other => Err(UciParseError::Unknown(other.to_owned())),
        }
    }
}

/// Builds a [`UciParseError::BadArguments`].
fn bad(command: &'static str, detail: String) -> UciParseError {
    UciParseError::BadArguments { command, detail }
}

/// `setoption name <id> [value <x>]` (§6.4).
fn parse_setoption(args: &[&str]) -> Result<Command, UciParseError> {
    let Some((&"name", rest)) = args.split_first() else {
        return Err(bad("setoption", "expected `name`".to_owned()));
    };
    let (name, value) = match rest.iter().position(|t| *t == "value") {
        Some(i) => (&rest[..i], Some(rest[i + 1..].join(" "))),
        None => (rest, None),
    };
    if name.is_empty() {
        return Err(bad("setoption", "the option name is empty".to_owned()));
    }
    Ok(Command::SetOption {
        name: name.join(" "),
        value,
    })
}

/// `position (startpos | fen <fen>) [moves <move>*]` (§6.7).
fn parse_position(args: &[&str]) -> Result<Command, UciParseError> {
    let (root, rest) = match args.first() {
        Some(&"startpos") => (Position::startpos(), &args[1..]),
        Some(&"fen") => {
            let end = args
                .iter()
                .position(|t| *t == "moves")
                .unwrap_or(args.len());
            let fields = &args[1..end];
            // §6.7 rule 3: a lenient parser accepts the four-field form and defaults the
            // clocks.
            let record = match fields.len() {
                6 => fields.join(" "),
                4 => format!("{} 0 1", fields.join(" ")),
                n => {
                    return Err(bad(
                        "position",
                        format!("a FEN has 6 fields (or 4), found {n}"),
                    ));
                }
            };
            let root =
                fen::parse(&record).map_err(|e| bad("position", format!("invalid FEN: {e}")))?;
            (root, &args[end..])
        }
        other => {
            return Err(bad(
                "position",
                format!("expected `startpos` or `fen`, found {other:?}"),
            ));
        }
    };

    let moves = match rest.split_first() {
        None => Vec::new(),
        Some((&"moves", tokens)) => tokens
            .iter()
            .map(|token| list_move(token).map_err(|detail| bad("position", detail)))
            .collect::<Result<_, _>>()?,
        Some((other, _)) => {
            return Err(bad(
                "position",
                format!("expected `moves`, found `{other}`"),
            ));
        }
    };
    Ok(Command::Position { root, moves })
}

/// A move token inside a GUI-to-engine move list, where `0000` is not allowed (§3.1 rule 4).
fn list_move(token: &str) -> Result<Move, String> {
    match token.parse::<Move>() {
        Ok(Move::NONE) => Err("`0000` is not allowed in a move list".to_owned()),
        Ok(m) => Ok(m),
        Err(e) => Err(format!("`{token}`: {e}")),
    }
}

/// A `uint` operand (§4): one or more ASCII digits, saturating at `u64::MAX`.
fn uint(token: &str) -> Option<u64> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(token.bytes().fold(0u64, |acc, b| {
        acc.saturating_mul(10).saturating_add(u64::from(b - b'0'))
    }))
}

/// `go gosub*` (§6.8), plus D-35's `go perft <depth>`.
fn parse_go(args: &[&str]) -> Result<Command, UciParseError> {
    if args.first() == Some(&"perft") {
        let depth = args
            .get(1)
            .and_then(|t| uint(t))
            .and_then(|d| u8::try_from(d).ok())
            .ok_or_else(|| bad("go", "`perft` needs a depth in 0..=255".to_owned()))?;
        return Ok(Command::Perft(depth));
    }

    let mut go = Go::default();
    let mut i = 0;
    while let Some(&key) = args.get(i) {
        i += 1;
        match key {
            "ponder" => go.ponder = true,
            "infinite" => go.infinite = true,
            "searchmoves" => {
                // Greedy: take every following token that is a well-formed move (rule 4).
                let start = i;
                while let Some(Ok(m)) = args.get(i).map(|t| list_move(t)) {
                    go.searchmoves.push(m);
                    i += 1;
                }
                if i == start {
                    return Err(bad(
                        "go",
                        "`searchmoves` needs at least one move".to_owned(),
                    ));
                }
            }
            _ => {
                let slot = match key {
                    "wtime" => &mut go.wtime,
                    "btime" => &mut go.btime,
                    "winc" => &mut go.winc,
                    "binc" => &mut go.binc,
                    "movestogo" => &mut go.movestogo,
                    "depth" => &mut go.depth,
                    "nodes" => &mut go.nodes,
                    "mate" => &mut go.mate,
                    "movetime" => &mut go.movetime,
                    other => return Err(bad("go", format!("unknown parameter `{other}`"))),
                };
                let value = args
                    .get(i)
                    .and_then(|t| uint(t))
                    .ok_or_else(|| bad("go", format!("`{key}` needs an unsigned integer")))?;
                // A repeated parameter is allowed, and the last one wins (rule 6).
                *slot = Some(value);
                i += 1;
            }
        }
    }
    Ok(Command::Go(go))
}

/// Resolves a pure-spelling move token against `position`, as D-38 requires. The token is
/// matched on from-square, to-square and promotion piece against the generated moves that
/// pass `is_legal`.
///
/// Returns `None` when nothing matches. The caller reports that and does not play the move:
/// a move is never rebuilt from board rules.
///
/// Until the generator lands (S1.8), `movegen::generate` returns no moves, so this always
/// returns `None`.
#[must_use]
pub fn resolve(position: &Position, token: Move) -> Option<Move> {
    let mut list = MoveList::new();
    movegen::generate(position, &mut list);
    list.as_slice().iter().copied().find(|&m| {
        m.from() == token.from()
            && m.to() == token.to()
            && m.promotion() == token.promotion()
            && movegen::is_legal(position, m)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Command, UciParseError> {
        line.parse()
    }

    fn mv(token: &str) -> Move {
        token.parse().unwrap()
    }

    #[test]
    fn parses_argument_free_commands() {
        let cases = [
            ("uci", Command::Uci),
            ("  isready  ", Command::IsReady),
            ("ucinewgame", Command::UciNewGame),
            ("stop", Command::Stop),
            ("ponderhit", Command::PonderHit),
            ("quit", Command::Quit),
            ("debug on", Command::Debug(true)),
            ("debug off", Command::Debug(false)),
            // §2.5 rule 16: trailing tokens are ignored.
            ("isready now", Command::IsReady),
        ];
        for (line, expected) in cases {
            assert_eq!(parse(line).unwrap(), expected, "{line}");
        }
    }

    #[test]
    fn skips_unknown_leading_tokens() {
        assert_eq!(parse("joho debug on").unwrap(), Command::Debug(true));
        assert_eq!(parse("\tjoho  quit").unwrap(), Command::Quit);
    }

    #[test]
    fn reports_unknown_and_empty() {
        assert_eq!(parse(""), Err(UciParseError::Empty));
        assert_eq!(parse(" \t "), Err(UciParseError::Empty));
        assert_eq!(
            parse("frobnicate"),
            Err(UciParseError::Unknown("frobnicate".to_owned()))
        );
        // Keywords are case-sensitive (§2.4 rule 10).
        assert!(matches!(parse("Debug on"), Err(UciParseError::Unknown(_))));
        // `register` is outside D-35's surface, and `perft` is not a top-level command.
        assert!(matches!(
            parse("register later"),
            Err(UciParseError::Unknown(_))
        ));
        assert!(matches!(parse("perft 3"), Err(UciParseError::Unknown(_))));
        assert!(matches!(
            parse("debug maybe"),
            Err(UciParseError::BadArguments { .. })
        ));
    }

    #[test]
    fn parses_setoption() {
        let cases = [
            ("setoption name Hash value 32", "Hash", Some("32")),
            (
                "setoption name Move Overhead value 50",
                "Move Overhead",
                Some("50"),
            ),
            ("setoption name Clear Hash", "Clear Hash", None),
            ("setoption name draw value", "draw", Some("")),
            ("setoption name X value a  b", "X", Some("a b")),
        ];
        for (line, name, value) in cases {
            assert_eq!(
                parse(line).unwrap(),
                Command::SetOption {
                    name: name.to_owned(),
                    value: value.map(str::to_owned),
                },
                "{line}"
            );
        }
    }

    #[test]
    fn rejects_malformed_setoption() {
        for line in [
            "setoption Hash value 3",
            "setoption name",
            "setoption name value 3",
        ] {
            assert!(
                matches!(parse(line), Err(UciParseError::BadArguments { .. })),
                "{line}"
            );
        }
    }

    #[test]
    fn parses_position() {
        let Command::Position { root, moves } = parse("position startpos").unwrap() else {
            panic!("not a position");
        };
        assert_eq!(root, Position::startpos());
        assert_eq!(moves, Vec::<Move>::new());

        let Command::Position { moves, .. } = parse("position startpos moves").unwrap() else {
            panic!("not a position");
        };
        assert_eq!(moves, Vec::<Move>::new());

        let Command::Position { moves, .. } =
            parse("position startpos moves e2e4 e7e5 e7e8q").unwrap()
        else {
            panic!("not a position");
        };
        assert_eq!(moves, vec![mv("e2e4"), mv("e7e5"), mv("e7e8q")]);

        let line = format!("position fen {} moves e2e4", fen::STARTING_POSITION);
        let Command::Position { root, moves } = parse(&line).unwrap() else {
            panic!("not a position");
        };
        assert_eq!(root, Position::startpos());
        assert_eq!(moves, vec![mv("e2e4")]);

        // Lenient four-field FEN (§6.7 rule 3).
        let Command::Position { root, .. } =
            parse("position fen 8/8/8/4k3/8/8/4K3/8 b - -").unwrap()
        else {
            panic!("not a position");
        };
        assert_eq!(root.halfmove_clock(), 0);
        assert_eq!(root.fullmove_number(), 1);
    }

    #[test]
    fn rejects_malformed_position() {
        for line in [
            "position",
            "position moves e2e4",
            "position startpos moves e2e4 xyz",
            "position startpos moves 0000",
            "position startpos e2e4",
            "position fen 8/8/8 w",
            "position fen 8/8/8/8/8/8/8/8 w - - 0 1",
        ] {
            assert!(
                matches!(parse(line), Err(UciParseError::BadArguments { .. })),
                "{line}"
            );
        }
    }

    #[test]
    fn parses_go() {
        assert_eq!(parse("go").unwrap(), Command::Go(Go::default()));
        assert_eq!(
            parse("go wtime 300000 btime 200000 winc 1000 binc 2000 movestogo 40").unwrap(),
            Command::Go(Go {
                wtime: Some(300_000),
                btime: Some(200_000),
                winc: Some(1000),
                binc: Some(2000),
                movestogo: Some(40),
                ..Go::default()
            })
        );
        assert_eq!(
            parse("go searchmoves e2e4 d2d4 depth 12").unwrap(),
            Command::Go(Go {
                searchmoves: vec![mv("e2e4"), mv("d2d4")],
                depth: Some(12),
                ..Go::default()
            })
        );
        assert_eq!(
            parse("go infinite ponder nodes 5 mate 3 movetime 7").unwrap(),
            Command::Go(Go {
                infinite: true,
                ponder: true,
                nodes: Some(5),
                mate: Some(3),
                movetime: Some(7),
                ..Go::default()
            })
        );
        // Repeats: the last one wins. Overflow saturates (§4 rule 5).
        assert_eq!(
            parse("go depth 3 depth 4 nodes 99999999999999999999999").unwrap(),
            Command::Go(Go {
                depth: Some(4),
                nodes: Some(u64::MAX),
                ..Go::default()
            })
        );
        assert_eq!(parse("go perft 5").unwrap(), Command::Perft(5));
    }

    #[test]
    fn rejects_malformed_go() {
        for line in [
            "go depth",
            "go depth -3",
            "go depth infinite",
            "go searchmoves",
            "go searchmoves infinite",
            "go searchmoves e2e4 lala depth 3",
            "go searchmoves 0000",
            "go perft",
            "go perft 256",
            "go sideways",
        ] {
            assert!(
                matches!(parse(line), Err(UciParseError::BadArguments { .. })),
                "{line}"
            );
        }
    }

    #[test]
    fn resolve_finds_nothing_while_the_generator_is_a_stub() {
        // STUB(S1.8): replace with real resolution cases (castling, en passant,
        // promotion, an illegal token) once generation exists.
        assert_eq!(resolve(&Position::startpos(), mv("e2e4")), None);
    }
}
