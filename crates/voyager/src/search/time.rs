//! Time management (D-31): a soft and a hard limit around one base allocation.
//!
//! The base allocation is `remaining / 20 + increment / 2` (CONSTANTS); with a GUI-supplied
//! `movestogo`, `remaining / (movestogo + 2)` takes the place of `remaining / 20`, with
//! `movestogo` capped at 50 (S1.5). The two limits are
//! fractions of it, set by D-36's registry (amended 2026-11-30, S1):
//! - **soft:** `TmSoftPct`% of the base. Checked between iterations: never *start* an
//!   iteration past it.
//! - **hard:** `TmHardPct`% of the base, but at most `TmMaxPct`% of the remaining time.
//!   Checked inside the search through the 1024-node poll. It subtracts `Move Overhead`.
//!
//! The soft limit stops starting iterations well before the hard one, so an iteration begun near
//! the soft limit usually finishes instead of being aborted. The stability multiplier is fixed
//! at 1.0. Later improvements change it, and the structure stays as it is.

use std::time::{Duration, Instant};

use super::Limits;
use super::params::Params;

/// D-31's stability multiplier on the soft limit. Fixed at 1.0 in v1.
const STABILITY: f64 = 1.0;

/// The divisor applied to the remaining time when the GUI sends no `movestogo`.
const DEFAULT_MOVES_TO_GO: u64 = 20;

/// The largest `movestogo` taken at face value (S1.5). A repeating control's 40 divides the
/// remaining time by 40, plus the margin below, not by 20 as before.
const MAX_MOVES_TO_GO: u64 = 50;

/// Moves added to a GUI-supplied `movestogo` before dividing (S1.5), so the last moves before
/// a time control don't get the whole remaining bank: with one move to go, the base is a third
/// of the remaining time.
const MOVES_TO_GO_MARGIN: u64 = 2;

/// `pct`% of `duration`. A registry range keeps `pct` non-negative.
fn percent(duration: Duration, pct: i32) -> Duration {
    duration * u32::try_from(pct).unwrap_or(0) / 100
}

/// When the current search must stop, measured from a start instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeManager {
    /// When the clock started: the `go`, or the `ponderhit` that turned a ponder search into a
    /// timed one.
    start: Instant,
    /// Don't start a new iteration once this much time has passed.
    soft: Option<Duration>,
    /// Abort the search once this much time has passed.
    hard: Option<Duration>,
}

impl TimeManager {
    /// The limits for a search that starts at `start`, with the registry's default time
    /// parameters. With `infinite`, or with neither a clock nor `movetime`, there is no time
    /// limit.
    #[must_use]
    pub fn new(limits: &Limits, start: Instant) -> Self {
        Self::with_params(limits, start, Params::DEFAULT)
    }

    /// [`TimeManager::new`] with the time parameters of `params`, which a `tune` build can set.
    pub(crate) fn with_params(limits: &Limits, start: Instant, params: Params) -> Self {
        let (soft, hard) = if limits.infinite {
            (None, None)
        } else if let Some(move_time) = limits.move_time {
            let hard = move_time.saturating_sub(limits.move_overhead);
            (Some(hard), Some(hard))
        } else if let Some(remaining) = limits.time {
            let moves_to_go = limits.moves_to_go.map_or(DEFAULT_MOVES_TO_GO, |m| {
                m.clamp(1, MAX_MOVES_TO_GO) + MOVES_TO_GO_MARGIN
            });
            let divisor = u32::try_from(moves_to_go).unwrap_or(1);
            let base = (remaining / divisor + limits.increment / 2).min(remaining);
            let hard = percent(base, params.tm_hard_pct())
                .min(percent(remaining, params.tm_max_pct()))
                .saturating_sub(limits.move_overhead);
            // The soft limit never exceeds the hard one, even once the stability multiplier can
            // go above 1.0.
            let soft = percent(base, params.tm_soft_pct())
                .saturating_sub(limits.move_overhead)
                .mul_f64(STABILITY)
                .min(hard);
            (Some(soft), Some(hard))
        } else {
            (None, None)
        };
        Self { start, soft, hard }
    }

    /// Restarts the clock at `now`. `ponderhit` uses this: D-37 starts the clock at the
    /// ponderhit, not at the `go`.
    pub const fn restart(&mut self, now: Instant) {
        self.start = now;
    }

    /// Time since the clock started.
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    /// The soft limit, if any.
    #[must_use]
    pub const fn soft(&self) -> Option<Duration> {
        self.soft
    }

    /// The hard limit, if any.
    #[must_use]
    pub const fn hard(&self) -> Option<Duration> {
        self.hard
    }

    /// Whether the soft limit has passed, so no new iteration should start.
    #[must_use]
    pub fn soft_expired(&self) -> bool {
        self.soft.is_some_and(|soft| self.elapsed() >= soft)
    }

    /// Whether the hard limit has passed, so the search must abort.
    #[must_use]
    pub fn hard_expired(&self) -> bool {
        self.hard.is_some_and(|hard| self.elapsed() >= hard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn computes_soft_and_hard_limits() {
        let clock = |time, inc, mtg| Limits {
            time: Some(ms(time)),
            increment: ms(inc),
            moves_to_go: mtg,
            move_overhead: ms(10),
            ..Limits::default()
        };
        // (limits, soft, hard). The base is remaining/20 + inc/2; at the defaults the soft
        // limit is 60% of it and the hard one 200%, at most 80% of the remaining time. Both
        // subtract the overhead.
        let cases: [(Limits, Option<Duration>, Option<Duration>); 7] = [
            // Base 3000.
            (clock(60_000, 0, None), Some(ms(1790)), Some(ms(5990))),
            // Base 3500.
            (clock(60_000, 1000, None), Some(ms(2090)), Some(ms(6990))),
            // movestogo + 2 divides instead, movestogo capped at 50 and floored at 1. Base 5000.
            (clock(60_000, 0, Some(10)), Some(ms(2990)), Some(ms(9990))),
            // A repeating control's movestogo at face value: base 104000 / 52 = 2000.
            (clock(104_000, 0, Some(80)), Some(ms(1190)), Some(ms(3990))),
            // The base never exceeds the time left (100), and the hard limit takes at most 80%
            // of it.
            (clock(100, 1000, Some(1)), Some(ms(50)), Some(ms(70))),
            // movetime, less the overhead, for both.
            (
                Limits {
                    move_time: Some(ms(500)),
                    move_overhead: ms(10),
                    ..Limits::default()
                },
                Some(ms(490)),
                Some(ms(490)),
            ),
            // Overhead larger than either limit saturates to zero.
            (clock(100, 0, None), Some(ms(0)), Some(ms(0))),
        ];
        let start = Instant::now();
        for (limits, soft, hard) in cases {
            let tm = TimeManager::new(&limits, start);
            assert_eq!(tm.soft(), soft, "{limits:?}");
            assert_eq!(tm.hard(), hard, "{limits:?}");
        }
    }

    #[test]
    fn the_soft_limit_never_exceeds_the_hard_one() {
        let start = Instant::now();
        for time in [1, 50, 100, 1_000, 10_000, 600_000] {
            for inc in [0, 100, 5_000] {
                for mtg in [None, Some(1), Some(2), Some(5), Some(40)] {
                    let limits = Limits {
                        time: Some(ms(time)),
                        increment: ms(inc),
                        moves_to_go: mtg,
                        move_overhead: ms(10),
                        ..Limits::default()
                    };
                    let tm = TimeManager::new(&limits, start);
                    assert!(tm.soft() <= tm.hard(), "{limits:?}");
                    assert!(tm.hard() <= Some(ms(time)), "{limits:?}");
                }
            }
        }
    }

    #[test]
    fn unlimited_searches_have_no_time_limit() {
        let start = Instant::now();
        let cases = [
            Limits::default(),
            Limits {
                depth: Some(5),
                ..Limits::default()
            },
            Limits {
                infinite: true,
                time: Some(ms(1000)),
                ..Limits::default()
            },
        ];
        for limits in cases {
            let tm = TimeManager::new(&limits, start);
            assert_eq!((tm.soft(), tm.hard()), (None, None), "{limits:?}");
            assert!(!tm.soft_expired() && !tm.hard_expired());
        }
    }

    #[test]
    fn a_zero_limit_has_expired_immediately() {
        let limits = Limits {
            move_time: Some(ms(5)),
            move_overhead: ms(10),
            ..Limits::default()
        };
        let tm = TimeManager::new(&limits, Instant::now());
        assert!(tm.soft_expired() && tm.hard_expired());
    }
}
