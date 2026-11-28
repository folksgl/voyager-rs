//! Engine-to-GUI responses (`docs/uci.md` §7), plus D-40's two perft output lines.
//!
//! `Display` writes exactly one wire line, with no terminator, and `FromStr` reads one back.
//! For every value the wire can represent, parsing the rendered line gives the same value.
//! The exceptions are:
//! - an option name containing the token `type`
//! - runs of spaces in an `id` operand or an option name (§2.2 rule 8)
//! - a `string` option default that is literally `<empty>` (§7.8 rule 8)
//! - the move `a1a1`, which D-13 encodes with the null move's bits, so it renders as `0000`
//! - an [`Info`] with no fields at all, which renders as `info string`, the same line as
//!   `Info { string: Some("") }`

use std::fmt;
use std::str::FromStr;

use super::error::{UciParseError, bad};
use super::lex::{self, Token};
use crate::movegen::Move;

/// A response sent from the engine to the GUI. Its `Display` impl writes exactly one wire line,
/// with no terminator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    /// The engine's name.
    IdName(String),
    /// The engine's author.
    IdAuthor(String),
    /// One option the engine supports. Sent between `id` and `uciok`.
    Option(OptionDecl),
    /// Sent after `uci`, once identification and options are done.
    UciOk,
    /// Sent in reply to `isready`.
    ReadyOk,
    /// Search progress, or free text in [`Info::string`].
    Info(Info),
    /// The result of a search. Exactly one follows every `go` (INVARIANT 32).
    BestMove {
        /// The move to play. [`Move::NONE`] (`0000`) means no move was found.
        best: Move,
        /// The expected reply, to ponder on.
        ponder: Option<Move>,
    },
    /// The state of the engine's copy-protection check (§7.5). Voyager has none and never
    /// sends it.
    CopyProtection(Status),
    /// The state of the engine's registration check (§7.6). Voyager needs no registration and
    /// never sends it.
    Registration(Status),
    /// One root move's subtree count in `go perft` divide output (D-40).
    PerftDivide {
        /// The root move.
        mv: Move,
        /// Leaf nodes beneath it.
        nodes: u64,
    },
    /// The total at the end of `go perft` output.
    PerftTotal(u64),
}

impl Response {
    /// Free text: `info string <text>`.
    #[must_use]
    pub fn info_string(text: impl Into<String>) -> Self {
        Self::Info(Info {
            string: Some(text.into()),
            ..Info::default()
        })
    }
}

/// The argument of `copyprotection` and `registration` (§7.5, §7.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The check is in progress.
    Checking,
    /// The check passed.
    Ok,
    /// The check failed.
    Error,
}

/// A search score as `info score` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Score {
    /// Centipawns from the engine's point of view.
    Cp(i32),
    /// Mate in this many moves. Negative when the engine is being mated.
    Mate(i32),
}

/// Whether an `info score` is only a bound (§7.7 rule 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    /// `lowerbound`: the true score is at least this.
    Lower,
    /// `upperbound`: the true score is at most this.
    Upper,
}

/// `info currline [<cpunr>] <move>+` (§7.7 rule 7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrLine {
    /// The CPU the line is being searched on, when the engine uses several.
    pub cpu: Option<u32>,
    /// The line, which must not be empty.
    pub moves: Vec<Move>,
}

/// The fields of one `info` line (§7.7). Fields that are `None` or empty are left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Info {
    /// Search depth in plies.
    pub depth: Option<u32>,
    /// Selective search depth. Written only when `depth` is set too (§7.7 rule 8).
    pub seldepth: Option<u32>,
    /// Which line this is in multi-PV mode, from 1.
    pub multipv: Option<u32>,
    /// The score.
    pub score: Option<Score>,
    /// Whether the score is only a bound. Written only when `score` is set too.
    pub bound: Option<Bound>,
    /// The root move being searched.
    pub currmove: Option<Move>,
    /// Its number in the root move list, from 1.
    pub currmovenumber: Option<u32>,
    /// Nodes searched.
    pub nodes: Option<u64>,
    /// Nodes per second.
    pub nps: Option<u64>,
    /// Transposition-table fill, in permille.
    pub hashfull: Option<u32>,
    /// Tablebase hits.
    pub tbhits: Option<u64>,
    /// Shredderbase hits.
    pub sbhits: Option<u64>,
    /// CPU usage, in permille.
    pub cpuload: Option<u32>,
    /// Time searched, in milliseconds.
    pub time: Option<u64>,
    /// The principal variation.
    pub pv: Vec<Move>,
    /// A refuted move followed by its refutation, which may be empty (§7.7 rule 6).
    pub refutation: Vec<Move>,
    /// The line currently being searched.
    pub currline: Option<CurrLine>,
    /// Free text. Always written last, because it runs to the end of the line (§7.7 rule 5).
    pub string: Option<String>,
}

/// An `option` declaration (§7.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionDecl {
    /// The option's name, which may contain spaces.
    pub name: String,
    /// Its type and the values that go with it.
    pub kind: OptionKind,
}

/// The five option types (§7.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionKind {
    /// `type check default <bool>`.
    Check {
        /// The default value.
        default: bool,
    },
    /// `type spin default <x> min <x> max <x>`.
    Spin {
        /// The default value.
        default: i64,
        /// The smallest accepted value.
        min: i64,
        /// The largest accepted value.
        max: i64,
    },
    /// `type combo default <x> var <x>+`. The default is one of the vars.
    Combo {
        /// The default value.
        default: String,
        /// The accepted values, in order.
        vars: Vec<String>,
    },
    /// `type button`.
    Button,
    /// `type string default <x>`, where an empty default is written `<empty>`.
    String {
        /// The default value.
        default: String,
    },
}

impl fmt::Display for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IdName(name) => write!(f, "id name {name}"),
            Self::IdAuthor(author) => write!(f, "id author {author}"),
            Self::Option(decl) => write!(f, "{decl}"),
            Self::UciOk => f.write_str("uciok"),
            Self::ReadyOk => f.write_str("readyok"),
            Self::Info(info) => write!(f, "{info}"),
            Self::BestMove { best, ponder } => {
                write!(f, "bestmove {best}")?;
                if let Some(ponder) = ponder {
                    write!(f, " ponder {ponder}")?;
                }
                Ok(())
            }
            Self::CopyProtection(status) => write!(f, "copyprotection {status}"),
            Self::Registration(status) => write!(f, "registration {status}"),
            Self::PerftDivide { mv, nodes } => write!(f, "{mv}: {nodes}"),
            Self::PerftTotal(nodes) => write!(f, "Nodes searched: {nodes}"),
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Checking => "checking",
            Self::Ok => "ok",
            Self::Error => "error",
        })
    }
}

impl fmt::Display for Info {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        /// Writes ` <key> <moves...>` when `moves` is not empty.
        fn moves(f: &mut fmt::Formatter<'_>, key: &str, moves: &[Move]) -> fmt::Result {
            if !moves.is_empty() {
                write!(f, " {key}")?;
                for m in moves {
                    write!(f, " {m}")?;
                }
            }
            Ok(())
        }

        f.write_str("info")?;
        let mut empty = true;
        if let Some(depth) = self.depth {
            write!(f, " depth {depth}")?;
            if let Some(seldepth) = self.seldepth {
                write!(f, " seldepth {seldepth}")?;
            }
            empty = false;
        }
        if let Some(multipv) = self.multipv {
            write!(f, " multipv {multipv}")?;
            empty = false;
        }
        if let Some(score) = self.score {
            match score {
                Score::Cp(cp) => write!(f, " score cp {cp}")?,
                Score::Mate(moves) => write!(f, " score mate {moves}")?,
            }
            match self.bound {
                Some(Bound::Lower) => f.write_str(" lowerbound")?,
                Some(Bound::Upper) => f.write_str(" upperbound")?,
                None => {}
            }
            empty = false;
        }
        if let Some(currmove) = self.currmove {
            write!(f, " currmove {currmove}")?;
            empty = false;
        }
        let counters = [
            ("currmovenumber", self.currmovenumber.map(u64::from)),
            ("nodes", self.nodes),
            ("nps", self.nps),
            ("hashfull", self.hashfull.map(u64::from)),
            ("tbhits", self.tbhits),
            ("sbhits", self.sbhits),
            ("cpuload", self.cpuload.map(u64::from)),
            ("time", self.time),
        ];
        for (key, value) in counters {
            if let Some(value) = value {
                write!(f, " {key} {value}")?;
                empty = false;
            }
        }
        moves(f, "pv", &self.pv)?;
        moves(f, "refutation", &self.refutation)?;
        if let Some(line) = self.currline.as_ref().filter(|l| !l.moves.is_empty()) {
            f.write_str(" currline")?;
            if let Some(cpu) = line.cpu {
                write!(f, " {cpu}")?;
            }
            for m in &line.moves {
                write!(f, " {m}")?;
            }
        }
        empty &= self.pv.is_empty() && self.refutation.is_empty();
        empty &= self.currline.as_ref().is_none_or(|l| l.moves.is_empty());
        match self.string.as_deref() {
            Some(text) if !text.is_empty() => write!(f, " string {text}")?,
            // Bare `info` is invalid (§7.7 rule 1), and an empty string is a valid sub-key.
            Some(_) => f.write_str(" string")?,
            None if empty => f.write_str(" string")?,
            None => {}
        }
        Ok(())
    }
}

impl fmt::Display for OptionDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "option name {} type ", self.name)?;
        match &self.kind {
            OptionKind::Check { default } => write!(f, "check default {default}"),
            OptionKind::Spin { default, min, max } => {
                write!(f, "spin default {default} min {min} max {max}")
            }
            OptionKind::Combo { default, vars } => {
                write!(f, "combo default {default}")?;
                for var in vars {
                    write!(f, " var {var}")?;
                }
                Ok(())
            }
            OptionKind::Button => f.write_str("button"),
            OptionKind::String { default } if default.is_empty() => {
                f.write_str("string default <empty>")
            }
            OptionKind::String { default } => write!(f, "string default {default}"),
        }
    }
}

/// The engine-to-GUI keywords, for prefix skipping (§2.5 rule 13).
const KEYWORDS: [&str; 8] = [
    "id",
    "uciok",
    "readyok",
    "bestmove",
    "copyprotection",
    "registration",
    "info",
    "option",
];

impl FromStr for Response {
    type Err = UciParseError;

    fn from_str(line: &str) -> Result<Self, Self::Err> {
        let line = lex::strip_terminator(line);
        let tokens = lex::tokenize(line);
        let start = match lex::find_keyword(&tokens, &KEYWORDS) {
            Ok(start) => start,
            Err(UciParseError::Unknown(first)) => {
                return parse_perft(&tokens).ok_or(UciParseError::Unknown(first));
            }
            Err(error) => return Err(error),
        };
        let args = &tokens[start + 1..];
        let first = args.first().map(|t| t.text);

        match tokens[start].text {
            "uciok" => Ok(Self::UciOk),
            "readyok" => Ok(Self::ReadyOk),
            "id" => {
                let rest = lex::join(args.get(1..).unwrap_or_default());
                match first {
                    _ if rest.is_empty() => Err(bad("id", "the operand is empty")),
                    Some("name") => Ok(Self::IdName(rest)),
                    Some("author") => Ok(Self::IdAuthor(rest)),
                    _ => Err(bad("id", "expected `name` or `author`")),
                }
            }
            "bestmove" => parse_bestmove(args),
            "copyprotection" => parse_status("copyprotection", first).map(Self::CopyProtection),
            "registration" => parse_status("registration", first).map(Self::Registration),
            "info" => parse_info(line, args).map(Self::Info),
            "option" => parse_option(line, args).map(Self::Option),
            other => Err(UciParseError::Unknown(other.to_owned())),
        }
    }
}

/// D-40's perft lines, `<move>: <nodes>` and `Nodes searched: <nodes>`. They are not UCI, so
/// they are tried only when no keyword is found.
fn parse_perft(tokens: &[Token<'_>]) -> Option<Response> {
    match tokens {
        [mv, nodes] => {
            let mv = lex::move_token(mv.text.strip_suffix(':')?)?;
            Some(Response::PerftDivide {
                mv,
                nodes: lex::uint(nodes.text)?,
            })
        }
        [
            Token { text: "Nodes", .. },
            Token {
                text: "searched:", ..
            },
            nodes,
        ] => Some(Response::PerftTotal(lex::uint(nodes.text)?)),
        _ => None,
    }
}

/// `bestmove <move> [ponder <move>]` (§7.4).
fn parse_bestmove(args: &[Token<'_>]) -> Result<Response, UciParseError> {
    let best = args
        .first()
        .and_then(|t| lex::move_token(t.text))
        .ok_or_else(|| bad("bestmove", "expected a move"))?;
    let ponder = match args.get(1).map(|t| t.text) {
        Some("ponder") => Some(
            args.get(2)
                .and_then(|t| lex::move_token(t.text))
                .ok_or_else(|| bad("bestmove", "`ponder` needs a move"))?,
        ),
        // Anything else trailing is ignored (§2.5 rule 16).
        _ => None,
    };
    Ok(Response::BestMove { best, ponder })
}

/// `checking | ok | error` (§7.5, §7.6).
fn parse_status(command: &'static str, token: Option<&str>) -> Result<Status, UciParseError> {
    match token {
        Some("checking") => Ok(Status::Checking),
        Some("ok") => Ok(Status::Ok),
        Some("error") => Ok(Status::Error),
        other => Err(bad(
            command,
            format!("expected `checking`, `ok` or `error`, found {other:?}"),
        )),
    }
}

/// `info infosub+` (§7.7).
fn parse_info(line: &str, args: &[Token<'_>]) -> Result<Info, UciParseError> {
    let operand = |i: usize, key: &str| {
        args.get(i)
            .map(|t| t.text)
            .ok_or_else(|| bad("info", format!("`{key}` needs an operand")))
    };
    let uint = |i: usize, key: &str| {
        lex::uint(operand(i, key)?)
            .ok_or_else(|| bad("info", format!("`{key}` needs an unsigned integer")))
    };
    let uint32 = |i: usize, key: &str| uint(i, key).map(|v| u32::try_from(v).unwrap_or(u32::MAX));
    let moves = |i: &mut usize, key: &str| {
        let moves = lex::greedy_moves(args, i);
        if moves.is_empty() {
            Err(bad("info", format!("`{key}` needs at least one move")))
        } else {
            Ok(moves)
        }
    };

    if args.is_empty() {
        return Err(bad("info", "bare `info` carries no sub-key"));
    }
    let mut info = Info::default();
    let mut i = 0;
    while let Some(token) = args.get(i) {
        let key = token.text;
        i += 1;
        match key {
            "depth" => info.depth = Some(uint32(i, key)?),
            "seldepth" => info.seldepth = Some(uint32(i, key)?),
            "multipv" => info.multipv = Some(uint32(i, key)?),
            "currmovenumber" => info.currmovenumber = Some(uint32(i, key)?),
            "hashfull" => info.hashfull = Some(uint32(i, key)?),
            "cpuload" => info.cpuload = Some(uint32(i, key)?),
            "time" => info.time = Some(uint(i, key)?),
            "nodes" => info.nodes = Some(uint(i, key)?),
            "nps" => info.nps = Some(uint(i, key)?),
            "tbhits" => info.tbhits = Some(uint(i, key)?),
            "sbhits" => info.sbhits = Some(uint(i, key)?),
            "currmove" => {
                info.currmove = Some(
                    lex::move_token(operand(i, key)?)
                        .ok_or_else(|| bad("info", "`currmove` needs a move"))?,
                );
            }
            "score" => {
                let value = operand(i + 1, key).ok().and_then(lex::int32);
                info.score = Some(match (operand(i, key)?, value) {
                    ("cp", Some(cp)) => Score::Cp(cp),
                    ("mate", Some(moves)) => Score::Mate(moves),
                    _ => return Err(bad("info", "`score` needs `cp <int>` or `mate <int>`")),
                });
                i += 2;
                info.bound = match args.get(i).map(|t| t.text) {
                    Some("lowerbound") => Some(Bound::Lower),
                    Some("upperbound") => Some(Bound::Upper),
                    _ => None,
                };
                if info.bound.is_some() {
                    i += 1;
                }
                continue;
            }
            "pv" => {
                info.pv = moves(&mut i, key)?;
                continue;
            }
            "refutation" => {
                info.refutation = moves(&mut i, key)?;
                continue;
            }
            "currline" => {
                // Rule 7: a leading `uint` is the CPU number. A move never looks like one.
                let cpu = args.get(i).and_then(|t| lex::uint32(t.text));
                if cpu.is_some() {
                    i += 1;
                }
                info.currline = Some(CurrLine {
                    cpu,
                    moves: moves(&mut i, key)?,
                });
                continue;
            }
            // Rule 5: `string` is terminal, and everything after it is the text.
            "string" => {
                info.string = Some(lex::raw_tail(line, token).to_owned());
                break;
            }
            other => return Err(bad("info", format!("unknown sub-key `{other}`"))),
        }
        // Every arm that falls through here took exactly one operand.
        i += 1;
    }
    if info.seldepth.is_some() && info.depth.is_none() {
        return Err(bad("info", "`seldepth` needs `depth` on the same line"));
    }
    Ok(info)
}

/// `option name <id> type <t> optmod*` (§7.8).
fn parse_option(line: &str, args: &[Token<'_>]) -> Result<OptionDecl, UciParseError> {
    let Some((Token { text: "name", .. }, rest)) = args.split_first() else {
        return Err(bad("option", "expected `name`"));
    };
    let type_at = rest
        .iter()
        .position(|t| t.text == "type")
        .ok_or_else(|| bad("option", "expected `type`"))?;
    if type_at == 0 {
        return Err(bad("option", "the option name is empty"));
    }
    let name = lex::join(&rest[..type_at]);
    let mods = &rest[type_at + 2..];
    let kind = match rest.get(type_at + 1).map(|t| t.text) {
        Some("string") => match mods.first() {
            Some(
                keyword @ Token {
                    text: "default", ..
                },
            ) => {
                // Rule 8: a raw tail, so `default` is the last modifier.
                let default = lex::raw_tail(line, keyword);
                OptionKind::String {
                    default: if default == "<empty>" {
                        String::new()
                    } else {
                        default.to_owned()
                    },
                }
            }
            _ => return Err(bad("option", "a `string` option needs `default`")),
        },
        Some(t @ ("check" | "spin" | "combo" | "button")) => {
            let mods = modifiers(mods)?;
            let allowed: &[&str] = match t {
                "check" => &["default"],
                "spin" => &["default", "min", "max"],
                "combo" => &["default", "var"],
                _ => &[],
            };
            if let Some((key, _)) = mods.iter().find(|(key, _)| !allowed.contains(key)) {
                return Err(bad("option", format!("`{key}` is not allowed on `{t}`")));
            }
            option_kind(t, &mods)?
        }
        other => return Err(bad("option", format!("unknown type {other:?}"))),
    };
    Ok(OptionDecl { name, kind })
}

/// The `optmod*` pairs of a `check`, `spin`, `combo` or `button` option, each value one token
/// (§7.8 rule 9). `default`, `min` and `max` may each appear once (rule 10).
fn modifiers<'a>(tokens: &[Token<'a>]) -> Result<Vec<(&'a str, &'a str)>, UciParseError> {
    let mut mods: Vec<(&str, &str)> = Vec::new();
    for pair in tokens.chunks(2) {
        let key = pair[0].text;
        if !matches!(key, "default" | "min" | "max" | "var") {
            return Err(bad("option", format!("unknown modifier `{key}`")));
        }
        let value = pair
            .get(1)
            .ok_or_else(|| bad("option", format!("`{key}` needs a value")))?
            .text;
        if key != "var" && mods.iter().any(|(k, _)| *k == key) {
            return Err(bad("option", format!("`{key}` appears twice")));
        }
        mods.push((key, value));
    }
    Ok(mods)
}

/// Builds the [`OptionKind`] for a type other than `string`, checking §7.8 rule 4's table.
fn option_kind(t: &str, mods: &[(&str, &str)]) -> Result<OptionKind, UciParseError> {
    let get = |key: &str| mods.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    let need = |key: &str| get(key).ok_or_else(|| bad("option", format!("`{t}` needs `{key}`")));
    let int = |key: &str| {
        lex::int(need(key)?).ok_or_else(|| bad("option", format!("`{key}` needs an integer")))
    };
    Ok(match t {
        "check" => {
            // Rule 7: matched case-insensitively.
            let default = need("default")?;
            if default.eq_ignore_ascii_case("true") {
                OptionKind::Check { default: true }
            } else if default.eq_ignore_ascii_case("false") {
                OptionKind::Check { default: false }
            } else {
                return Err(bad("option", "a `check` default is `true` or `false`"));
            }
        }
        "spin" => {
            let (default, min, max) = (int("default")?, int("min")?, int("max")?);
            if min > max {
                return Err(bad("option", "`min` is above `max`"));
            }
            OptionKind::Spin { default, min, max }
        }
        "combo" => {
            let default = need("default")?.to_owned();
            let vars: Vec<String> = mods
                .iter()
                .filter(|(k, _)| *k == "var")
                .map(|(_, v)| (*v).to_owned())
                .collect();
            if vars.is_empty() {
                return Err(bad("option", "a `combo` needs at least one `var`"));
            }
            // Rule 6, case-insensitively (§2.4 rule 11).
            if !vars.iter().any(|v| v.eq_ignore_ascii_case(&default)) {
                return Err(bad("option", "the `combo` default is not one of its vars"));
            }
            OptionKind::Combo { default, vars }
        }
        _ => OptionKind::Button,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mv(token: &str) -> Move {
        token.parse().unwrap()
    }

    fn parse(line: &str) -> Result<Response, UciParseError> {
        line.parse()
    }

    #[test]
    fn renders_protocol_lines() {
        let cases = [
            (Response::IdName("Voyager".into()), "id name Voyager"),
            (Response::IdAuthor("A B".into()), "id author A B"),
            (Response::UciOk, "uciok"),
            (Response::ReadyOk, "readyok"),
            (Response::info_string("hi there"), "info string hi there"),
            (
                Response::BestMove {
                    best: mv("e2e4"),
                    ponder: None,
                },
                "bestmove e2e4",
            ),
            (
                Response::BestMove {
                    best: mv("g1f3"),
                    ponder: Some(mv("d8f6")),
                },
                "bestmove g1f3 ponder d8f6",
            ),
            (
                Response::BestMove {
                    best: Move::NONE,
                    ponder: None,
                },
                "bestmove 0000",
            ),
            (
                Response::CopyProtection(Status::Checking),
                "copyprotection checking",
            ),
            (Response::CopyProtection(Status::Ok), "copyprotection ok"),
            (Response::Registration(Status::Error), "registration error"),
            (
                Response::PerftDivide {
                    mv: mv("e2e4"),
                    nodes: 20,
                },
                "e2e4: 20",
            ),
            (Response::PerftTotal(400), "Nodes searched: 400"),
        ];
        for (response, line) in cases {
            assert_eq!(response.to_string(), line);
        }
    }

    #[test]
    fn renders_info_lines() {
        let full = Info {
            depth: Some(2),
            seldepth: Some(3),
            score: Some(Score::Cp(-14)),
            nodes: Some(2124),
            nps: Some(34_928),
            hashfull: Some(5),
            time: Some(61),
            pv: vec![mv("e2e4"), mv("e7e5")],
            ..Info::default()
        };
        let cases = [
            (
                full,
                "info depth 2 seldepth 3 score cp -14 nodes 2124 nps 34928 hashfull 5 time 61 pv e2e4 e7e5",
            ),
            (
                Info {
                    score: Some(Score::Mate(-3)),
                    ..Info::default()
                },
                "info score mate -3",
            ),
            (
                Info {
                    depth: Some(4),
                    score: Some(Score::Cp(12)),
                    bound: Some(Bound::Lower),
                    ..Info::default()
                },
                "info depth 4 score cp 12 lowerbound",
            ),
            // A bound without a score, and seldepth without depth, are dropped (§7.7 rule 8).
            (
                Info {
                    seldepth: Some(4),
                    bound: Some(Bound::Upper),
                    nodes: Some(1),
                    ..Info::default()
                },
                "info nodes 1",
            ),
            (
                Info {
                    multipv: Some(2),
                    currmove: Some(mv("e2e4")),
                    currmovenumber: Some(1),
                    tbhits: Some(7),
                    sbhits: Some(8),
                    cpuload: Some(950),
                    refutation: vec![mv("d1h5"), mv("g6h5")],
                    currline: Some(CurrLine {
                        cpu: Some(1),
                        moves: vec![mv("e2e4"), mv("e7e5")],
                    }),
                    string: Some("done".into()),
                    ..Info::default()
                },
                "info multipv 2 currmove e2e4 currmovenumber 1 tbhits 7 sbhits 8 cpuload 950 \
                 refutation d1h5 g6h5 currline 1 e2e4 e7e5 string done",
            ),
            (Info::default(), "info string"),
            (
                Info {
                    string: Some(String::new()),
                    ..Info::default()
                },
                "info string",
            ),
        ];
        for (info, line) in cases {
            assert_eq!(Response::Info(info).to_string(), line);
        }
    }

    #[test]
    fn renders_option_declarations() {
        let cases = [
            (
                OptionKind::Spin {
                    default: 16,
                    min: 1,
                    max: 65536,
                },
                "option name Hash type spin default 16 min 1 max 65536",
            ),
            (
                OptionKind::Check { default: false },
                "option name Hash type check default false",
            ),
            (OptionKind::Button, "option name Hash type button"),
            (
                OptionKind::Combo {
                    default: "Normal".into(),
                    vars: vec!["Solid".into(), "Normal".into()],
                },
                "option name Hash type combo default Normal var Solid var Normal",
            ),
            (
                OptionKind::String {
                    default: String::new(),
                },
                "option name Hash type string default <empty>",
            ),
            (
                OptionKind::String {
                    default: "c:\\tb".into(),
                },
                "option name Hash type string default c:\\tb",
            ),
        ];
        for (kind, line) in cases {
            let decl = OptionDecl {
                name: "Hash".into(),
                kind,
            };
            assert_eq!(Response::Option(decl).to_string(), line);
        }
    }

    #[test]
    fn parses_the_spec_examples() {
        let valid = [
            "id name Shredder X.Y",
            "id author Stefan MK",
            "uciok",
            "readyok",
            "bestmove g1f3",
            "bestmove g1f3 ponder d8f6",
            "bestmove 0000",
            "copyprotection checking",
            "registration ok",
            "info depth 1 seldepth 0",
            "info score cp 13 depth 1 nodes 13 time 15 pv f1b5",
            "info depth 2 score cp 214 time 1242 nodes 2124 nps 34928 pv e2e4 e7e5 g1f3",
            "info currmove e2e4 currmovenumber 1",
            "info score mate -3",
            "info score cp 12 lowerbound depth 4",
            "info refutation d1h5 g6h5",
            "info refutation d1h5",
            "info currline 1 e2e4 e7e5",
            "info currline e2e4",
            "info string any text at all, depth 3 included",
            "info string",
            "option name Nullmove type check default true",
            "option name Nullmove type check default TRUE",
            "option name Selectivity type spin default 2 min 0 max 4",
            "option name Style type combo default Normal var Solid var Normal var Risky",
            "option name Style type combo default normal var Solid var Normal",
            "option name NalimovPath type string default c:\\",
            "option name Clear Hash type button",
            "option name NalimovPath type string default <empty>",
            "option name UCI_EngineAbout type string default Shredder by Stefan Meyer-Kahlen, see www.shredderchess.com",
            "option name Hash type spin default 1 min 1 max 128",
            // Prefix skipping applies in this direction too (§2.5 rule 13).
            "joho readyok",
        ];
        for line in valid {
            assert!(parse(line).is_ok(), "{line}: {:?}", parse(line));
        }
        let invalid = [
            "id name",
            "id Shredder",
            "bestmove",
            "bestmove g1f3 ponder",
            "copyprotection maybe",
            "registration",
            "info",
            "info seldepth 4",
            "info depth",
            "info depth x",
            "info score",
            "info score cp",
            "info score lowerbound 3",
            "info pv",
            "info currline 1",
            "info sideways 3",
            "option name Foo type spin default 2 min 0",
            "option name Foo type spin default 2 min 4 max 0",
            "option name Foo type button default true",
            "option name Foo type combo default Weird var Solid var Risky",
            "option name Foo type combo default Solid",
            "option name Foo type check default maybe",
            "option name Foo type check default true min 1",
            "option name Foo type check default true default false",
            "option name Foo type string",
            "option type check default true",
            "option name type check default true",
            "option name Foo type slider",
        ];
        for line in invalid {
            assert!(
                matches!(parse(line), Err(UciParseError::BadArguments { .. })),
                "{line}: {:?}",
                parse(line)
            );
        }
        assert_eq!(parse(""), Err(UciParseError::Empty));
        assert!(matches!(parse("isready"), Err(UciParseError::Unknown(_))));
        assert!(matches!(parse("e2e4 20"), Err(UciParseError::Unknown(_))));
    }

    #[test]
    fn raw_tails_keep_keywords_and_spacing() {
        assert_eq!(
            parse("info string hello depth 3").unwrap(),
            Response::info_string("hello depth 3")
        );
        assert_eq!(
            parse("info depth 3 string  two  spaces ").unwrap(),
            Response::Info(Info {
                depth: Some(3),
                string: Some(" two  spaces ".into()),
                ..Info::default()
            })
        );
        assert_eq!(
            parse("option name P type string default a  type b").unwrap(),
            Response::Option(OptionDecl {
                name: "P".into(),
                kind: OptionKind::String {
                    default: "a  type b".into()
                },
            })
        );
    }

    #[test]
    fn every_response_round_trips_through_display() {
        let decl = |kind| {
            Response::Option(OptionDecl {
                name: "Move Overhead".into(),
                kind,
            })
        };
        let info = |info: Info| Response::Info(info);
        let responses = [
            Response::IdName("Voyager 0.2.0".into()),
            Response::IdAuthor("Garrett Folks".into()),
            decl(OptionKind::Check { default: true }),
            decl(OptionKind::Spin {
                default: -5,
                min: -100,
                max: 100,
            }),
            decl(OptionKind::Combo {
                default: "Risky".into(),
                vars: vec!["Solid".into(), "Normal".into(), "Risky".into()],
            }),
            decl(OptionKind::Button),
            decl(OptionKind::String {
                default: String::new(),
            }),
            decl(OptionKind::String {
                default: "c:\\chess\\tb  name type x".into(),
            }),
            Response::UciOk,
            Response::ReadyOk,
            info(Info {
                depth: Some(20),
                seldepth: Some(31),
                multipv: Some(1),
                score: Some(Score::Cp(-35)),
                bound: Some(Bound::Upper),
                currmove: Some(mv("g1f3")),
                currmovenumber: Some(3),
                nodes: Some(u64::MAX),
                nps: Some(1_000_000),
                hashfull: Some(999),
                tbhits: Some(4),
                sbhits: Some(5),
                cpuload: Some(1000),
                time: Some(12_345),
                pv: vec![mv("e2e4"), mv("e7e5"), mv("e7e8n")],
                refutation: vec![mv("d1h5")],
                currline: Some(CurrLine {
                    cpu: Some(2),
                    moves: vec![mv("e2e4")],
                }),
                string: Some("  raw   tail  pv e2e4 ".into()),
            }),
            info(Info {
                score: Some(Score::Mate(-3)),
                bound: Some(Bound::Lower),
                ..Info::default()
            }),
            info(Info {
                currline: Some(CurrLine {
                    cpu: None,
                    moves: vec![mv("a2a4"), mv("h7h5")],
                }),
                ..Info::default()
            }),
            info(Info {
                depth: Some(0),
                score: Some(Score::Cp(i32::MIN)),
                ..Info::default()
            }),
            Response::info_string(""),
            Response::info_string("searchmoves: `e2e4` is not legal here; ignored"),
            Response::BestMove {
                best: mv("e1g1"),
                ponder: Some(mv("e8c8")),
            },
            Response::BestMove {
                best: Move::NONE,
                ponder: None,
            },
            Response::CopyProtection(Status::Checking),
            Response::CopyProtection(Status::Ok),
            Response::CopyProtection(Status::Error),
            Response::Registration(Status::Checking),
            Response::Registration(Status::Ok),
            Response::Registration(Status::Error),
            Response::PerftDivide {
                mv: mv("b7b8q"),
                nodes: 0,
            },
            Response::PerftTotal(119_060_324),
        ];
        for response in responses {
            let line = response.to_string();
            assert_eq!(parse(&line).as_ref(), Ok(&response), "{line}");
        }
    }
}
