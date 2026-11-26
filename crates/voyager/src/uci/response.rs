//! Engine-to-GUI responses (`docs/uci.md` §7).

use std::fmt;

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
    /// Search progress.
    Info(Info),
    /// Free text: `info string <text>`.
    InfoString(String),
    /// The result of a search. Exactly one follows every `go` (INVARIANT 32).
    BestMove {
        /// The move to play. [`Move::NONE`] (`0000`) means no move was found.
        best: Move,
        /// The expected reply, to ponder on.
        ponder: Option<Move>,
    },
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

/// A search score as `info score` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Score {
    /// Centipawns from the engine's point of view.
    Cp(i32),
    /// Mate in this many moves. Negative when the engine is being mated.
    Mate(i32),
}

/// The fields of one `info` line (§7.7), covering D-39's full set. Fields that are `None` are
/// left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Info {
    /// Search depth in plies.
    pub depth: Option<u32>,
    /// Selective search depth. Written only when `depth` is set too (§7.7 rule 8).
    pub seldepth: Option<u32>,
    /// The score.
    pub score: Option<Score>,
    /// Nodes searched.
    pub nodes: Option<u64>,
    /// Nodes per second.
    pub nps: Option<u64>,
    /// Transposition-table fill, in permille.
    pub hashfull: Option<u32>,
    /// Time searched, in milliseconds.
    pub time: Option<u64>,
    /// The principal variation. Left out when empty.
    pub pv: Vec<Move>,
}

/// An `option` declaration (§7.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionDecl {
    /// The option's name, which may contain spaces.
    pub name: String,
    /// Its type and the values that go with it.
    pub kind: OptionKind,
}

/// The option types Voyager declares. `combo` is left out until an option needs it.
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
            Self::InfoString(text) => write!(f, "info string {text}"),
            Self::BestMove { best, ponder } => {
                write!(f, "bestmove {best}")?;
                if let Some(ponder) = ponder {
                    write!(f, " ponder {ponder}")?;
                }
                Ok(())
            }
            Self::PerftDivide { mv, nodes } => write!(f, "{mv}: {nodes}"),
            Self::PerftTotal(nodes) => write!(f, "Nodes searched: {nodes}"),
        }
    }
}

impl fmt::Display for Info {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("info")?;
        let mut empty = true;
        if let Some(depth) = self.depth {
            write!(f, " depth {depth}")?;
            if let Some(seldepth) = self.seldepth {
                write!(f, " seldepth {seldepth}")?;
            }
            empty = false;
        }
        match self.score {
            Some(Score::Cp(cp)) => write!(f, " score cp {cp}")?,
            Some(Score::Mate(moves)) => write!(f, " score mate {moves}")?,
            None => {}
        }
        let counters = [
            ("nodes", self.nodes),
            ("nps", self.nps),
            ("hashfull", self.hashfull.map(u64::from)),
            ("time", self.time),
        ];
        for (key, value) in counters {
            if let Some(value) = value {
                write!(f, " {key} {value}")?;
                empty = false;
            }
        }
        empty &= self.score.is_none();
        if !self.pv.is_empty() {
            f.write_str(" pv")?;
            for m in &self.pv {
                write!(f, " {m}")?;
            }
            empty = false;
        }
        // Bare `info` is invalid (§7.7 rule 1), and an empty string is a valid sub-key.
        if empty {
            f.write_str(" string")?;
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
            OptionKind::Button => f.write_str("button"),
            OptionKind::String { default } if default.is_empty() => {
                f.write_str("string default <empty>")
            }
            OptionKind::String { default } => write!(f, "string default {default}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mv(token: &str) -> Move {
        token.parse().unwrap()
    }

    #[test]
    fn renders_protocol_lines() {
        let cases = [
            (Response::IdName("Voyager".into()), "id name Voyager"),
            (Response::IdAuthor("A B".into()), "id author A B"),
            (Response::UciOk, "uciok"),
            (Response::ReadyOk, "readyok"),
            (
                Response::InfoString("hi there".into()),
                "info string hi there",
            ),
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
            // seldepth without depth is dropped (§7.7 rule 8).
            (
                Info {
                    seldepth: Some(4),
                    nodes: Some(1),
                    ..Info::default()
                },
                "info nodes 1",
            ),
            (Info::default(), "info string"),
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
}
