//! The UCI option surface (D-36): `Hash`, `Threads`, `Move Overhead`, `Ponder`, `SyzygyPath`,
//! `UCI_LimitStrength` and `UCI_Elo`, and in a `tune` build one spin option per search
//! parameter in the registry.
//!
//! Defaults come from CONSTANTS. Names are matched case-insensitively (`docs/uci.md` §2.4
//! rule 11). A release build's registry is empty, so its option list is the seven fixed
//! options and nothing else (INVARIANT 31).

use thiserror::Error;

use crate::search::strength::{ELO_DEFAULT, ELO_MAX, ELO_MIN};
use crate::search::{Param, Params, REGISTRY, TranspositionTable};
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

/// `Threads`: how many threads a search runs, Lazy SMP (D-24, D-36). The default of 1 is
/// CONSTANTS', and the upper bound of 1024 is this module's choice.
const THREADS: Spin = Spin {
    name: "Threads",
    default: 1,
    min: 1,
    max: 1024,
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

/// `SyzygyPath`, a predefined string option (`docs/uci.md` §8): where the Syzygy tables are, as
/// a list of directories separated by [`crate::search::syzygy::PATH_SEPARATOR`] (`;` on
/// Windows, `:` elsewhere). Empty by default, which means no tables (D-33).
const SYZYGY_PATH: &str = "SyzygyPath";

/// `UCI_LimitStrength`, a predefined check option (`docs/uci.md` §8): play at `UCI_Elo`
/// (D-46). Off by default, so the engine plays at full strength.
const LIMIT_STRENGTH: &str = "UCI_LimitStrength";

/// `UCI_Elo`, a predefined spin option (`docs/uci.md` §8): the Lichess Rapid rating a
/// strength-limited search plays at, over the fitted table's range (D-46). The default is
/// Lichess's starting rating.
const ELO: Spin = Spin {
    name: "UCI_Elo",
    default: ELO_DEFAULT as i64,
    min: ELO_MIN as i64,
    max: ELO_MAX as i64,
};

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
    /// `SyzygyPath`. The tables must be reopened from [`Options::syzygy_path`].
    SyzygyPath,
    /// `UCI_LimitStrength`. It takes effect at the next search.
    LimitStrength,
    /// `UCI_Elo`. It takes effect at the next search.
    Elo,
    /// A search parameter, in a `tune` build. It takes effect at the next search.
    Param,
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
    /// `SyzygyPath`, empty for none.
    syzygy_path: String,
    /// `UCI_LimitStrength`.
    limit_strength: bool,
    /// `UCI_Elo`.
    elo: u32,
    /// The search parameters: their defaults, unless a `tune` build set them.
    params: Params,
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
            syzygy_path: String::new(),
            limit_strength: false,
            elo: ELO_DEFAULT,
            params: Params::DEFAULT,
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
        let mut declarations = vec![
            spin(&HASH),
            spin(&THREADS),
            spin(&MOVE_OVERHEAD),
            OptionDecl {
                name: PONDER.to_owned(),
                kind: OptionKind::Check { default: false },
            },
            OptionDecl {
                name: SYZYGY_PATH.to_owned(),
                kind: OptionKind::String {
                    default: String::new(),
                },
            },
            OptionDecl {
                name: LIMIT_STRENGTH.to_owned(),
                kind: OptionKind::Check { default: false },
            },
            spin(&ELO),
        ];
        declarations.extend(REGISTRY.iter().map(|p| spin(&Spin::from(p))));
        declarations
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
            self.ponder = check_value(PONDER, value)?;
            Ok(Changed::Ponder)
        } else if name.eq_ignore_ascii_case(LIMIT_STRENGTH) {
            self.limit_strength = check_value(LIMIT_STRENGTH, value)?;
            Ok(Changed::LimitStrength)
        } else if name.eq_ignore_ascii_case(ELO.name) {
            self.elo = spin_value(&ELO, value)?;
            Ok(Changed::Elo)
        } else if name.eq_ignore_ascii_case(SYZYGY_PATH) {
            // No value, or the conventional `<empty>` (§6.4 rule 5), clears it.
            let value = value.unwrap_or_default().trim();
            self.syzygy_path = if value == "<empty>" {
                String::new()
            } else {
                value.to_owned()
            };
            Ok(Changed::SyzygyPath)
        } else if let Some(index) = REGISTRY
            .iter()
            .position(|p| name.eq_ignore_ascii_case(p.name))
        {
            self.set_param(index, value)
        } else {
            Err(OptionError::Unknown(name.to_owned()))
        }
    }

    /// Sets the search parameter at `index` in the registry.
    #[cfg(feature = "tune")]
    fn set_param(&mut self, index: usize, value: Option<&str>) -> Result<Changed, OptionError> {
        let value = spin_value(&Spin::from(&REGISTRY[index]), value)?;
        self.params.set(index, value);
        Ok(Changed::Param)
    }

    /// A release build's registry is empty, so there is never a parameter to set.
    #[cfg(not(feature = "tune"))]
    #[allow(
        clippy::unused_self,
        clippy::unnecessary_wraps,
        reason = "the `tune` build's signature; unreachable with an empty registry"
    )]
    fn set_param(&mut self, index: usize, _value: Option<&str>) -> Result<Changed, OptionError> {
        Err(OptionError::Unknown(REGISTRY[index].name.to_owned()))
    }

    /// `SyzygyPath`, empty when no tables are wanted.
    #[must_use]
    pub fn syzygy_path(&self) -> &str {
        &self.syzygy_path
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

    /// `UCI_LimitStrength`.
    #[must_use]
    pub const fn limit_strength(&self) -> bool {
        self.limit_strength
    }

    /// `UCI_Elo`.
    #[must_use]
    pub const fn elo(&self) -> u32 {
        self.elo
    }

    /// The search parameters.
    pub(crate) const fn params(&self) -> Params {
        self.params
    }
}

impl Default for Options {
    fn default() -> Self {
        Self::new()
    }
}

impl From<&Param> for Spin {
    fn from(param: &Param) -> Self {
        Self {
            name: param.name,
            default: i64::from(param.default),
            min: i64::from(param.min),
            max: i64::from(param.max),
        }
    }
}

/// Parses a check value: `true` or `false`, in any case.
fn check_value(name: &'static str, value: Option<&str>) -> Result<bool, OptionError> {
    let value = value.ok_or(OptionError::MissingValue(name))?;
    match value.trim().to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(OptionError::NotABool {
            name,
            value: value.to_owned(),
        }),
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

    /// INVARIANT 31: a release build declares the seven fixed options and nothing else.
    #[cfg(not(feature = "tune"))]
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
                "option name Threads type spin default 1 min 1 max 1024",
                "option name Move Overhead type spin default 10 min 0 max 5000",
                "option name Ponder type check default false",
                "option name SyzygyPath type string default <empty>",
                "option name UCI_LimitStrength type check default false",
                "option name UCI_Elo type spin default 1500 min 853 max 2629",
            ]
        );
    }

    #[test]
    fn sets_options_case_insensitively() {
        let mut options = Options::new();
        let cases = [
            ("hash", Some("32"), Changed::Hash(32)),
            ("THREADS", Some("4"), Changed::Threads),
            ("move overhead", Some(" 50 "), Changed::MoveOverhead),
            ("Ponder", Some("TRUE"), Changed::Ponder),
            ("uci_limitstrength", Some("true"), Changed::LimitStrength),
            ("UCI_ELO", Some("1200"), Changed::Elo),
        ];
        for (name, value, changed) in cases {
            assert_eq!(options.set(name, value), Ok(changed), "{name}");
        }
        assert_eq!(options.hash(), 32);
        assert_eq!(options.threads(), 4);
        assert_eq!(options.move_overhead(), 50);
        assert!(options.ponder());
        assert!(options.limit_strength());
        assert_eq!(options.elo(), 1200);
    }

    #[test]
    fn rejects_bad_options_and_keeps_the_old_value() {
        let mut options = Options::new();
        let cases = [
            ("Hash", Some("0")),
            ("Hash", Some("65537")),
            ("Hash", Some("lots")),
            ("Hash", None),
            ("Threads", Some("0")),
            ("Threads", Some("1025")),
            ("Move Overhead", Some("-1")),
            ("Ponder", Some("maybe")),
            ("Ponder", None),
            ("UCI_LimitStrength", Some("yes")),
            ("UCI_Elo", Some("852")),
            ("UCI_Elo", Some("2630")),
            ("UCI_Elo", None),
            ("Nullmove", Some("true")),
        ];
        for (name, value) in cases {
            assert!(options.set(name, value).is_err(), "{name} {value:?}");
        }
        assert_eq!(options, Options::new());
    }

    #[cfg(feature = "tune")]
    #[test]
    fn a_tune_build_declares_and_sets_the_registry() {
        let declarations = Options::declarations();
        let names: Vec<&str> = declarations.iter().map(|d| d.name.as_str()).collect();
        let registered: Vec<&str> = REGISTRY.iter().map(|p| p.name).collect();
        assert_eq!(
            names[..7],
            [
                "Hash",
                "Threads",
                "Move Overhead",
                "Ponder",
                "SyzygyPath",
                "UCI_LimitStrength",
                "UCI_Elo"
            ]
        );
        assert_eq!(names[7..], registered[..]);

        let mut options = Options::new();
        let param = REGISTRY[0];
        let lowered = param.name.to_ascii_lowercase();
        for bad in [param.min - 1, param.max + 1] {
            let value = bad.to_string();
            assert!(options.set(&lowered, Some(&value)).is_err(), "{value}");
        }
        assert_eq!(options, Options::new());

        let value = if param.default == param.max {
            param.min
        } else {
            param.max
        };
        assert_eq!(
            options.set(&lowered, Some(&value.to_string())),
            Ok(Changed::Param)
        );
        assert_ne!(options.params(), Params::DEFAULT);
    }
}
