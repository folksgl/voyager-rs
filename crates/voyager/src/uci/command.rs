//! GUI-to-engine commands, and the position-aware resolution of their move tokens.
//!
//! Parsing follows `docs/uci.md` §2 and §6. One input line yields one [`Command`]. Leading
//! tokens that are not command keywords are skipped (§2.5 rule 13). Once a keyword is found,
//! that command's grammar governs the rest of the line. Move tokens are read in their pure
//! spelling (`movegen::moves`), and [`resolve`] matches them against the position's generated
//! moves (D-38).
//!
//! `Display` writes the canonical spelling of each command, and parsing that spelling gives
//! the same value back. The exceptions are values the wire cannot carry: an option name that
//! contains the token `value`, a registration name that contains `code` (or a code that
//! contains `name`), runs of spaces inside rejoined text (§2.2 rule 8), and the move `a1a1`,
//! which D-13 encodes with the null move's bits and so renders as `0000`.

use std::fmt;
use std::str::FromStr;

use super::error::{UciParseError, bad};
use super::lex::{self, Token};
use crate::board::Position;
use crate::movegen::{self, Move, MoveList};
use crate::notation::fen;

/// A command sent from the GUI to the engine (§6).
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
    /// Registration details for an engine that requires them (§6.5).
    Register(Register),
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

/// The arguments of `register` (§6.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Register {
    /// `register later`: the user will register later.
    Later,
    /// `register [name <x>] [code <y>]`. At least one of the two is present.
    Now {
        /// The registration name, rejoined with single spaces.
        name: Option<String>,
        /// The registration code, rejoined with single spaces.
        code: Option<String>,
    },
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

/// The GUI-to-engine command keywords, for prefix skipping (§2.5 rule 13).
const KEYWORDS: [&str; 11] = [
    "uci",
    "debug",
    "isready",
    "setoption",
    "register",
    "ucinewgame",
    "position",
    "go",
    "stop",
    "ponderhit",
    "quit",
];

impl FromStr for Command {
    type Err = UciParseError;

    fn from_str(line: &str) -> Result<Self, Self::Err> {
        let tokens = lex::tokenize(lex::strip_terminator(line));
        let start = lex::find_keyword(&tokens, &KEYWORDS)?;
        let args = &tokens[start + 1..];
        let first = args.first().map(|t| t.text);

        // Trailing tokens after an argument-free command are ignored (§2.5 rule 16).
        match tokens[start].text {
            "uci" => Ok(Self::Uci),
            "isready" => Ok(Self::IsReady),
            "ucinewgame" => Ok(Self::UciNewGame),
            "stop" => Ok(Self::Stop),
            "ponderhit" => Ok(Self::PonderHit),
            "quit" => Ok(Self::Quit),
            "debug" => match first {
                Some("on") => Ok(Self::Debug(true)),
                Some("off") => Ok(Self::Debug(false)),
                other => Err(bad(
                    "debug",
                    format!("expected `on` or `off`, found {other:?}"),
                )),
            },
            "setoption" => parse_setoption(args),
            "register" => parse_register(args).map(Self::Register),
            "position" => parse_position(args),
            "go" => parse_go(args),
            other => Err(UciParseError::Unknown(other.to_owned())),
        }
    }
}

/// `setoption name <id> [value <x>]` (§6.4).
fn parse_setoption(args: &[Token<'_>]) -> Result<Command, UciParseError> {
    let Some((Token { text: "name", .. }, rest)) = args.split_first() else {
        return Err(bad("setoption", "expected `name`"));
    };
    let (name, value) = match rest.iter().position(|t| t.text == "value") {
        Some(i) => (&rest[..i], Some(lex::join(&rest[i + 1..]))),
        None => (rest, None),
    };
    if name.is_empty() {
        return Err(bad("setoption", "the option name is empty"));
    }
    Ok(Command::SetOption {
        name: lex::join(name),
        value,
    })
}

/// `register ( later | [name <x>] [code <y>] )` (§6.5).
fn parse_register(args: &[Token<'_>]) -> Result<Register, UciParseError> {
    match args.first().map(|t| t.text) {
        None => return Err(bad("register", "expected `later`, `name` or `code`")),
        Some("later") => {
            // Rule 2: `later` stands alone. Other trailing tokens are ignored (rule 16).
            if args[1..]
                .iter()
                .any(|t| t.text == "name" || t.text == "code")
            {
                return Err(bad(
                    "register",
                    "`later` cannot be combined with `name` or `code`",
                ));
            }
            return Ok(Register::Later);
        }
        Some(_) => {}
    }

    let (mut name, mut code) = (None, None);
    let mut i = 0;
    while let Some(key) = args.get(i).map(|t| t.text) {
        i += 1;
        // Each value runs to the other keyword, if that one is still to come (rules 3 and 4).
        let (is_name, other) = match key {
            "name" if name.is_none() => (true, "code"),
            "code" if code.is_none() => (false, "name"),
            other => return Err(bad("register", format!("unexpected `{other}`"))),
        };
        let other_pending = if is_name {
            code.is_none()
        } else {
            name.is_none()
        };
        let start = i;
        while args
            .get(i)
            .is_some_and(|t| !(other_pending && t.text == other))
        {
            i += 1;
        }
        if i == start {
            return Err(bad("register", format!("`{key}` needs a value")));
        }
        let value = Some(lex::join(&args[start..i]));
        if is_name {
            name = value;
        } else {
            code = value;
        }
    }
    Ok(Register::Now { name, code })
}

/// `position (startpos | fen <fen>) [moves <move>*]` (§6.7).
fn parse_position(args: &[Token<'_>]) -> Result<Command, UciParseError> {
    let (root, rest) = match args.first().map(|t| t.text) {
        Some("startpos") => (Position::startpos(), &args[1..]),
        Some("fen") => {
            let end = args
                .iter()
                .position(|t| t.text == "moves")
                .unwrap_or(args.len());
            let fields = &args[1..end];
            // §6.7 rule 3: a lenient parser accepts the four-field form and defaults the
            // clocks.
            let record = match fields.len() {
                6 => lex::join(fields),
                4 => format!("{} 0 1", lex::join(fields)),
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
        Some((Token { text: "moves", .. }, tokens)) => tokens
            .iter()
            .map(|token| list_move(token.text).map_err(|detail| bad("position", detail)))
            .collect::<Result<_, _>>()?,
        Some((other, _)) => {
            return Err(bad(
                "position",
                format!("expected `moves`, found `{}`", other.text),
            ));
        }
    };
    Ok(Command::Position { root, moves })
}

/// A move token inside a GUI-to-engine move list, where `0000` is not allowed (§3.1 rule 4).
///
/// The check is on the token's text, not on [`Move::NONE`]: D-13's encoding gives `a1a1` the
/// same bits as the null move, but `a1a1` is a well-formed token (§3.2) whose illegality is a
/// question for [`resolve`] (L3), not for the parser.
fn list_move(token: &str) -> Result<Move, String> {
    if token == "0000" {
        return Err("`0000` is not allowed in a move list".to_owned());
    }
    token.parse::<Move>().map_err(|e| format!("`{token}`: {e}"))
}

/// `go gosub*` (§6.8), plus D-35's `go perft <depth>`.
fn parse_go(args: &[Token<'_>]) -> Result<Command, UciParseError> {
    if args.first().map(|t| t.text) == Some("perft") {
        let depth = args
            .get(1)
            .and_then(|t| lex::uint(t.text))
            .and_then(|d| u8::try_from(d).ok())
            .ok_or_else(|| bad("go", "`perft` needs a depth in 0..=255"))?;
        return Ok(Command::Perft(depth));
    }

    let mut go = Go::default();
    let mut i = 0;
    while let Some(key) = args.get(i).map(|t| t.text) {
        i += 1;
        match key {
            "ponder" => go.ponder = true,
            "infinite" => go.infinite = true,
            "searchmoves" => {
                // Greedy: take every following token that is a well-formed move (rule 4).
                while let Some(m) = args.get(i).and_then(|t| list_move(t.text).ok()) {
                    go.searchmoves.push(m);
                    i += 1;
                }
                if go.searchmoves.is_empty() {
                    return Err(bad("go", "`searchmoves` needs at least one move"));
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
                    .and_then(|t| lex::uint(t.text))
                    .ok_or_else(|| bad("go", format!("`{key}` needs an unsigned integer")))?;
                // A repeated parameter is allowed, and the last one wins (rule 6).
                *slot = Some(value);
                i += 1;
            }
        }
    }
    Ok(Command::Go(go))
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Uci => f.write_str("uci"),
            Self::Debug(on) => f.write_str(if *on { "debug on" } else { "debug off" }),
            Self::IsReady => f.write_str("isready"),
            Self::SetOption { name, value } => {
                write!(f, "setoption name {name}")?;
                match value.as_deref() {
                    None => Ok(()),
                    Some("") => f.write_str(" value"),
                    Some(value) => write!(f, " value {value}"),
                }
            }
            Self::Register(register) => write!(f, "{register}"),
            Self::UciNewGame => f.write_str("ucinewgame"),
            Self::Position { root, moves } => {
                if *root == Position::startpos() {
                    f.write_str("position startpos")?;
                } else {
                    write!(f, "position fen {}", fen::serialize(root))?;
                }
                if !moves.is_empty() {
                    f.write_str(" moves")?;
                    for m in moves {
                        write!(f, " {m}")?;
                    }
                }
                Ok(())
            }
            Self::Go(go) => write!(f, "{go}"),
            Self::Perft(depth) => write!(f, "go perft {depth}"),
            Self::Stop => f.write_str("stop"),
            Self::PonderHit => f.write_str("ponderhit"),
            Self::Quit => f.write_str("quit"),
        }
    }
}

impl fmt::Display for Register {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Later => f.write_str("register later"),
            Self::Now { name, code } => {
                f.write_str("register")?;
                if let Some(name) = name {
                    write!(f, " name {name}")?;
                }
                if let Some(code) = code {
                    write!(f, " code {code}")?;
                }
                Ok(())
            }
        }
    }
}

impl fmt::Display for Go {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("go")?;
        if self.ponder {
            f.write_str(" ponder")?;
        }
        let operands = [
            ("wtime", self.wtime),
            ("btime", self.btime),
            ("winc", self.winc),
            ("binc", self.binc),
            ("movestogo", self.movestogo),
            ("depth", self.depth),
            ("nodes", self.nodes),
            ("mate", self.mate),
            ("movetime", self.movetime),
        ];
        for (key, value) in operands {
            if let Some(value) = value {
                write!(f, " {key} {value}")?;
            }
        }
        if self.infinite {
            f.write_str(" infinite")?;
        }
        if !self.searchmoves.is_empty() {
            f.write_str(" searchmoves")?;
            for m in &self.searchmoves {
                write!(f, " {m}")?;
            }
        }
        Ok(())
    }
}

/// Resolves a pure-spelling move token against `position`, as D-38 requires. The token is
/// matched on from-square, to-square and promotion piece against the generated moves that
/// pass `is_legal`.
///
/// Returns `None` when nothing matches. The caller reports that and does not play the move:
/// a move is never rebuilt from board rules.
///
/// The castling and en-passant flags come out of the generator, so there is no second copy
/// of those rules to drift from it (D-38). Castling arrives as the king's own move, `e1g1`
/// (`docs/uci.md` §3.1 rule 5), and en passant as the pawn's move to the capture square
/// (rule 6). `0000` names a1→a1, which nothing generates, so it never resolves (rule 4 and
/// §6.7 rule 6), and neither does the Chess960 spelling `e1h1` (D-3).
#[must_use]
pub fn resolve(position: &Position, token: Move) -> Option<Move> {
    let check_info = movegen::CheckInfo::new(position);
    let mut list = MoveList::new();
    movegen::generate(position, &mut list);
    list.as_slice().iter().copied().find(|&m| {
        m.from() == token.from()
            && m.to() == token.to()
            && m.promotion() == token.promotion()
            && movegen::is_legal(position, &check_info, m)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movegen::MoveFlag;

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
            // §2.1 rule 2: any terminator is stripped.
            ("isready\r\n", Command::IsReady),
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
        assert_eq!(parse("\r\n"), Err(UciParseError::Empty));
        assert_eq!(
            parse("frobnicate"),
            Err(UciParseError::Unknown("frobnicate".to_owned()))
        );
        // Keywords are case-sensitive (§2.4 rule 10).
        assert!(matches!(parse("Debug on"), Err(UciParseError::Unknown(_))));
        // `perft` is not a top-level command, and engine-to-GUI keywords are not commands.
        for line in ["perft 3", "bestmove e2e4", "readyok", "info depth 1"] {
            assert!(
                matches!(parse(line), Err(UciParseError::Unknown(_))),
                "{line}"
            );
        }
        for line in ["debug", "debug maybe", "debug joho on", "debug ON"] {
            assert!(
                matches!(parse(line), Err(UciParseError::BadArguments { .. })),
                "{line}"
            );
        }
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
            (
                "setoption name NalimovPath value c:\\chess\\tb\\4;c:\\chess\\tb\\5",
                "NalimovPath",
                Some("c:\\chess\\tb\\4;c:\\chess\\tb\\5"),
            ),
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
    fn parses_register() {
        let now = |name: Option<&str>, code: Option<&str>| {
            Command::Register(Register::Now {
                name: name.map(str::to_owned),
                code: code.map(str::to_owned),
            })
        };
        let cases = [
            ("register later", Command::Register(Register::Later)),
            (
                "register name Stefan MK code 4359874324",
                now(Some("Stefan MK"), Some("4359874324")),
            ),
            ("register code 4359874324", now(None, Some("4359874324"))),
            ("register name Stefan MK", now(Some("Stefan MK"), None)),
            // Rule 4: either order, each value terminated by the other keyword.
            (
                "register code 12 34 name A B",
                now(Some("A B"), Some("12 34")),
            ),
            // Once `name` is done, the code is the rest of the line (rule 3).
            (
                "register name A code 1 code 2",
                now(Some("A"), Some("1 code 2")),
            ),
        ];
        for (line, expected) in cases {
            assert_eq!(parse(line).unwrap(), expected, "{line}");
        }
    }

    #[test]
    fn rejects_malformed_register() {
        for line in [
            "register",
            "register later name Stefan",
            "register name",
            "register name code 12",
            "register code",
            "register stefan",
            "register code 1 name",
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
            "position startpos moves e2e4 0000",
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
        // `a1a1` is well-formed (§3.2), though D-13 encodes it with the null move's bits.
        assert_eq!(
            parse("go searchmoves a1a1 depth 1").unwrap(),
            Command::Go(Go {
                searchmoves: vec![mv("a1a1")],
                depth: Some(1),
                ..Go::default()
            })
        );
        assert!(matches!(
            parse("position startpos moves a1a1"),
            Ok(Command::Position { moves, .. }) if moves.len() == 1
        ));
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
    fn every_command_round_trips_through_display() {
        let midgame =
            fen::parse("r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4")
                .unwrap();
        let full_go = Go {
            searchmoves: vec![mv("e2e4"), mv("d2d4"), mv("a7a8q")],
            ponder: true,
            wtime: Some(300_000),
            btime: Some(299_000),
            winc: Some(2000),
            binc: Some(1000),
            movestogo: Some(40),
            depth: Some(12),
            nodes: Some(u64::MAX),
            mate: Some(3),
            movetime: Some(5000),
            infinite: true,
        };
        let commands = [
            Command::Uci,
            Command::Debug(true),
            Command::Debug(false),
            Command::IsReady,
            Command::SetOption {
                name: "Move Overhead".into(),
                value: Some("50".into()),
            },
            Command::SetOption {
                name: "Clear Hash".into(),
                value: None,
            },
            Command::SetOption {
                name: "draw".into(),
                value: Some(String::new()),
            },
            Command::Register(Register::Later),
            Command::Register(Register::Now {
                name: Some("Stefan MK".into()),
                code: Some("4359874324".into()),
            }),
            Command::Register(Register::Now {
                name: Some("A".into()),
                code: None,
            }),
            Command::Register(Register::Now {
                name: None,
                code: Some("1 2".into()),
            }),
            Command::UciNewGame,
            Command::Position {
                root: Position::startpos(),
                moves: Vec::new(),
            },
            Command::Position {
                root: Position::startpos(),
                moves: vec![mv("e2e4"), mv("e7e5")],
            },
            Command::Position {
                root: midgame,
                moves: vec![mv("e1g1")],
            },
            Command::Go(Go::default()),
            Command::Go(full_go),
            Command::Perft(0),
            Command::Perft(255),
            Command::Stop,
            Command::PonderHit,
            Command::Quit,
        ];
        for command in commands {
            let line = command.to_string();
            assert_eq!(parse(&line).as_ref(), Ok(&command), "{line}");
        }
    }

    /// Resolves `token` in the position `record`, returning the resolved move's flag.
    fn resolved_flag(record: &str, token: &str) -> Option<MoveFlag> {
        let position = crate::notation::fen::parse(record).unwrap();
        resolve(&position, mv(token)).map(Move::flag)
    }

    #[test]
    fn resolution_takes_its_flags_from_the_generator() {
        // D-38: a pure-spelling token is matched against the generated legal moves, so the
        // flag the parser could not know comes from the generator.
        let castling = "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1";
        let castling_black = "r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 1";
        let cases = [
            (
                crate::notation::fen::STARTING_POSITION,
                "e2e4",
                MoveFlag::DoublePawnPush,
            ),
            (
                crate::notation::fen::STARTING_POSITION,
                "e2e3",
                MoveFlag::Quiet,
            ),
            (
                crate::notation::fen::STARTING_POSITION,
                "g1f3",
                MoveFlag::Quiet,
            ),
            // §3.1 rule 5: castling is the king's own move.
            (castling, "e1g1", MoveFlag::KingCastle),
            (castling, "e1c1", MoveFlag::QueenCastle),
            (castling_black, "e8g8", MoveFlag::KingCastle),
            (castling_black, "e8c8", MoveFlag::QueenCastle),
            (castling, "a1a8", MoveFlag::Capture),
            // §3.1 rule 6: en passant is the pawn's move to the capture square.
            (
                "4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1",
                "e5d6",
                MoveFlag::EnPassant,
            ),
            (
                "4k3/8/8/8/3Pp3/8/8/4K3 b - d3 0 1",
                "e4d3",
                MoveFlag::EnPassant,
            ),
            // Promotions, quiet and capturing, and an under-promotion.
            (
                "1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1",
                "a7a8q",
                MoveFlag::QueenPromotion,
            ),
            (
                "1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1",
                "a7a8n",
                MoveFlag::KnightPromotion,
            ),
            (
                "1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1",
                "a7b8r",
                MoveFlag::RookPromotionCapture,
            ),
        ];
        for (record, token, flag) in cases {
            assert_eq!(
                resolved_flag(record, token),
                Some(flag),
                "{token} in {record}"
            );
        }
    }

    #[test]
    fn illegal_or_impossible_tokens_resolve_to_nothing() {
        let cases = [
            // Not a move any piece has.
            (crate::notation::fen::STARTING_POSITION, "e2e5"),
            (crate::notation::fen::STARTING_POSITION, "e1e2"),
            // §3.1 rule 4 and §6.7 rule 6: the nullmove is never a legal move.
            (crate::notation::fen::STARTING_POSITION, "0000"),
            // A promotion token on a move that does not promote, and a promotion without one.
            (crate::notation::fen::STARTING_POSITION, "e2e4q"),
            ("1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1", "a7a8"),
            // The Chess960 spelling of castling (D-3 excludes it).
            ("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1", "e1h1"),
            // Castling through an attacked square, and out of check.
            ("4kr2/8/8/8/8/8/8/R3K2R w KQ - 0 1", "e1g1"),
            ("4r1k1/8/8/8/8/8/8/R3K2R w KQ - 0 1", "e1c1"),
            // A pinned rook leaving its line, and en passant that exposes the king.
            ("4r1k1/8/8/8/8/8/4R3/4K3 w - - 0 1", "e2d2"),
            ("8/8/8/KPp4r/8/8/8/7k w - c6 0 1", "b5c6"),
        ];
        for (record, token) in cases {
            assert_eq!(resolved_flag(record, token), None, "{token} in {record}");
        }
    }
}
