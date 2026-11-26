//! The UCI option surface (D-36): `Hash`, `Threads`, `Move Overhead`, `Ponder`.
//!
//! Defaults come from CONSTANTS. Names are matched case-insensitively (`docs/uci.md` §2.4
//! rule 11). The `tune` parameter registry lands with S6.9 and never appears in a release
//! build's option list (INVARIANT 31).

use thiserror::Error;

use crate::search::TranspositionTable;
use crate::uci::{OptionDecl, OptionKind};

/// A spin option's name and range.
struct Spin {
    /// The name as declared.
    name: &'static str,
    /// The default value.
    default: i64,
    /// The smallest accepted value.
    min: i64,
    /// The largest accepted value.
    max: i64,
}

/// `Hash`, in mebibytes: 16 by default, 1 to 65536 (D-36).
const HASH: Spin = Spin {
    name: "Hash",
    default: 16,
    min: 1,
    max: 65_536,
};
const _: () = assert!(HASH.default == 16 && TranspositionTable::DEFAULT_MEGABYTES == 16);

/// `Threads`: declared now and capped at 1 until Lazy SMP ships (D-24, D-36), so the option
/// surface doesn't change when it does.
const THREADS: Spin = Spin {
    name: "Threads",
    default: 1,
    min: 1,
    max: 1,
};

/// `Move Overhead`, in milliseconds, subtracted from the hard time limit (D-31). CONSTANTS
/// fixes the default of 10. The upper bound of 5000 is this module's choice.
const MOVE_OVERHEAD: Spin = Spin {
    name: "Move Overhead",
    default: 10,
    min: 0,
    max: 5000,
};

/// `Ponder`, a predefined check option (`docs/uci.md` §8). It tells the engine the GUI may
/// send `go ponder`.
const PONDER: &str = "Ponder";

/// Why a `setoption` was refused.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum OptionError {
    /// No option has that name.
    #[error("no such option: `{0}`")]
    Unknown(String),
    /// The option takes a value and none was given.
    #[error("option `{0}` needs a value")]
    MissingValue(&'static str),
    /// A spin value that isn't an integer in range.
    #[error("option `{name}`: `{value}` is not an integer in {min}..={max}")]
    OutOfRange {
        /// The option.
        name: &'static str,
        /// The value as given.
        value: String,
        /// The smallest accepted value.
        min: i64,
        /// The largest accepted value.
        max: i64,
    },
    /// A check value that isn't `true` or `false`.
    #[error("option `{name}`: `{value}` is not `true` or `false`")]
    NotABool {
        /// The option.
        name: &'static str,
        /// The value as given.
        value: String,
    },
}

/// Which option a successful `setoption` changed, for the side effects the engine applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changed {
    /// `Hash`, now this many mebibytes. The transposition table must be rebuilt.
    Hash(usize),
    /// `Threads`.
    Threads,
    /// `Move Overhead`.
    MoveOverhead,
    /// `Ponder`.
    Ponder,
}

/// The current option values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// `Hash`, in mebibytes.
    hash: usize,
    /// `Threads`.
    threads: usize,
    /// `Move Overhead`, in milliseconds.
    move_overhead: u64,
    /// `Ponder`.
    ponder: bool,
}

impl Options {
    /// Every option at its default.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            hash: TranspositionTable::DEFAULT_MEGABYTES,
            threads: 1,
            move_overhead: 10,
            ponder: false,
        }
    }

    /// The declarations `uci` lists, in a fixed order.
    #[must_use]
    pub fn declarations() -> Vec<OptionDecl> {
        let spin = |s: &Spin| OptionDecl {
            name: s.name.to_owned(),
            kind: OptionKind::Spin {
                default: s.default,
                min: s.min,
                max: s.max,
            },
        };
        vec![
            spin(&HASH),
            spin(&THREADS),
            spin(&MOVE_OVERHEAD),
            OptionDecl {
                name: PONDER.to_owned(),
                kind: OptionKind::Check { default: false },
            },
        ]
    }

    /// Applies `setoption name <name> [value <value>]`.
    ///
    /// # Errors
    ///
    /// Returns an [`OptionError`] when the name is unknown or the value is missing or out of
    /// range. The options are unchanged in that case.
    pub fn set(&mut self, name: &str, value: Option<&str>) -> Result<Changed, OptionError> {
        if name.eq_ignore_ascii_case(HASH.name) {
            let mb = spin_value(&HASH, value)?;
            self.hash = mb;
            Ok(Changed::Hash(mb))
        } else if name.eq_ignore_ascii_case(THREADS.name) {
            self.threads = spin_value(&THREADS, value)?;
            Ok(Changed::Threads)
        } else if name.eq_ignore_ascii_case(MOVE_OVERHEAD.name) {
            self.move_overhead = spin_value(&MOVE_OVERHEAD, value)?;
            Ok(Changed::MoveOverhead)
        } else if name.eq_ignore_ascii_case(PONDER) {
            let value = value.ok_or(OptionError::MissingValue(PONDER))?;
            self.ponder = match value.trim().to_ascii_lowercase().as_str() {
                "true" => true,
                "false" => false,
                _ => {
                    return Err(OptionError::NotABool {
                        name: PONDER,
                        value: value.to_owned(),
                    });
                }
            };
            Ok(Changed::Ponder)
        } else {
            Err(OptionError::Unknown(name.to_owned()))
        }
    }

    /// `Hash`, in mebibytes.
    #[must_use]
    pub const fn hash(&self) -> usize {
        self.hash
    }

    /// `Threads`.
    #[must_use]
    pub const fn threads(&self) -> usize {
        self.threads
    }

    /// `Move Overhead`, in milliseconds.
    #[must_use]
    pub const fn move_overhead(&self) -> u64 {
        self.move_overhead
    }

    /// `Ponder`.
    #[must_use]
    pub const fn ponder(&self) -> bool {
        self.ponder
    }
}

impl Default for Options {
    fn default() -> Self {
        Self::new()
    }
}

/// Parses a spin value and checks its range.
fn spin_value<T: TryFrom<i64>>(spin: &Spin, value: Option<&str>) -> Result<T, OptionError> {
    let value = value.ok_or(OptionError::MissingValue(spin.name))?;
    value
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|v| (spin.min..=spin.max).contains(v))
        .and_then(|v| T::try_from(v).ok())
        .ok_or_else(|| OptionError::OutOfRange {
            name: spin.name,
            value: value.to_owned(),
            min: spin.min,
            max: spin.max,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declares_the_d36_surface() {
        let lines: Vec<String> = Options::declarations()
            .into_iter()
            .map(|d| crate::uci::Response::Option(d).to_string())
            .collect();
        assert_eq!(
            lines,
            [
                "option name Hash type spin default 16 min 1 max 65536",
                "option name Threads type spin default 1 min 1 max 1",
                "option name Move Overhead type spin default 10 min 0 max 5000",
                "option name Ponder type check default false",
            ]
        );
    }

    #[test]
    fn sets_options_case_insensitively() {
        let mut options = Options::new();
        let cases = [
            ("hash", Some("32"), Changed::Hash(32)),
            ("THREADS", Some("1"), Changed::Threads),
            ("move overhead", Some(" 50 "), Changed::MoveOverhead),
            ("Ponder", Some("TRUE"), Changed::Ponder),
        ];
        for (name, value, changed) in cases {
            assert_eq!(options.set(name, value), Ok(changed), "{name}");
        }
        assert_eq!(options.hash(), 32);
        assert_eq!(options.threads(), 1);
        assert_eq!(options.move_overhead(), 50);
        assert!(options.ponder());
    }

    #[test]
    fn rejects_bad_options_and_keeps_the_old_value() {
        let mut options = Options::new();
        let cases = [
            ("Hash", Some("0")),
            ("Hash", Some("65537")),
            ("Hash", Some("lots")),
            ("Hash", None),
            ("Threads", Some("4")),
            ("Move Overhead", Some("-1")),
            ("Ponder", Some("maybe")),
            ("Ponder", None),
            ("Nullmove", Some("true")),
        ];
        for (name, value) in cases {
            assert!(options.set(name, value).is_err(), "{name} {value:?}");
        }
        assert_eq!(options, Options::new());
    }
}
