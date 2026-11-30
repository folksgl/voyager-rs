//! Time management (D-31): a soft and a hard limit around one base allocation.
//!
//! The base allocation is `remaining / 20 + increment / 2` (CONSTANTS), and the two limits are
//! fractions of it, set by D-36's registry (amended 2026-11-30, S1):
//! - **soft:** `TmSoftPct`% of the base. Checked between iterations: never *start* an
//!   iteration past it.
//! - **hard:** `TmHardPct`% of the base, but at most `TmMaxPct`% of the remaining time.
//!   Checked inside the search through the 1024-node poll. It subtracts `Move Overhead`.
//!
//! The soft limit stops starting iterations well before the hard one, so an iteration begun near
//! the soft limit usually finishes instead of being aborted.
//!
//! After every completed iteration two factors rescale the soft limit:
//! - **best-move stability** (S1.2): `TmStabMax`% when the best move just changed, `TmStabStep`
//!   points less for each iteration it has held since, down to `TmStabMin`%;
//! - **node fraction** (S1.3): `(TmNodeBase% − share) × TmNodeMul%`, where the share is the
//!   part of the last root search's nodes the best move took. A move that needed most of the
//!   effort is settled; one that took little, beside alternatives that took a lot, is not.
//!
//! A `movetime` search is never scaled: it searches exactly that long.

use std::time::{Duration, Instant};

use super::Limits;
use super::params::Params;

/// The divisor applied to the remaining time when the GUI sends no `movestogo`.
const DEFAULT_MOVES_TO_GO: u64 = 20;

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
    /// The soft limit before stability scaling, or `None` when it is never scaled (no clock,
    /// or `movetime`).
    base_soft: Option<Duration>,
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
        let (soft, hard, scaled) = if limits.infinite {
            (None, None, false)
        } else if let Some(move_time) = limits.move_time {
            let hard = move_time.saturating_sub(limits.move_overhead);
            (Some(hard), Some(hard), false)
        } else if let Some(remaining) = limits.time {
            let moves_to_go = limits
                .moves_to_go
                .map_or(DEFAULT_MOVES_TO_GO, |m| m.clamp(1, DEFAULT_MOVES_TO_GO));
            let divisor = u32::try_from(moves_to_go).unwrap_or(1);
            let base = (remaining / divisor + limits.increment / 2).min(remaining);
            let hard = percent(base, params.tm_hard_pct())
                .min(percent(remaining, params.tm_max_pct()))
                .saturating_sub(limits.move_overhead);
            // The soft limit never exceeds the hard one, scaled or not.
            let soft = percent(base, params.tm_soft_pct())
                .saturating_sub(limits.move_overhead)
                .min(hard);
            (Some(soft), Some(hard), true)
        } else {
            (None, None, false)
        };
        Self {
            start,
            soft,
            base_soft: if scaled { soft } else { None },
            hard,
        }
    }

    /// Rescales the soft limit after a completed iteration, for a best move that has held for
    /// `stability` completed iterations in a row (0: it just changed) and took `best_permille`
    /// of the root's nodes. Never past the hard limit; no effect without a clock, or with
    /// `movetime`.
    pub(crate) fn rescale(&mut self, stability: u32, best_permille: u32, params: Params) {
        if let Some(base_soft) = self.base_soft {
            let step = i32::try_from(stability)
                .unwrap_or(i32::MAX)
                .saturating_mul(params.tm_stab_step());
            let stability_pct = params
                .tm_stab_max()
                .saturating_sub(step)
                .max(params.tm_stab_min());
            // (TmNodeBase% - share) × TmNodeMul%, with the share in permille: 81% when the best
            // move took 90% of the nodes, 135% at half, 162% at 30%.
            let share = i32::try_from(best_permille.min(1000)).unwrap_or(1000);
            let node_pct =
                (params.tm_node_base() * 10 - share).max(0) * params.tm_node_mul() / 1000;
            let soft = percent(percent(base_soft, stability_pct), node_pct);
            self.soft = Some(soft.min(self.hard.unwrap_or(Duration::MAX)));
        }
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
            // movestogo divides instead, capped at 20 and floored at 1. Base 6000.
            (clock(60_000, 0, Some(10)), Some(ms(3590)), Some(ms(11_990))),
            (clock(60_000, 0, Some(40)), Some(ms(1790)), Some(ms(5990))),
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
    fn stability_and_node_share_scale_the_soft_limit_only() {
        let clock = Limits {
            time: Some(ms(60_000)),
            move_overhead: ms(10),
            ..Limits::default()
        };
        let start = Instant::now();
        let soft_after = |stability, permille| {
            let mut tm = TimeManager::new(&clock, start);
            tm.rescale(stability, permille, Params::DEFAULT);
            assert_eq!(tm.hard(), Some(ms(5990)), "the hard limit never moves");
            tm.soft()
        };
        // Soft 1790 ms before scaling. Stability: 140% just after a change, 15 points less per
        // iteration held, 70% at the least. At a node share of 500‰ the node factor is
        // (150 - 50) × 1.35 = 135%.
        let stability_cases = [
            (0, 3_383_100),
            (1, 3_020_625),
            (2, 2_658_150),
            (4, 1_933_200),
            (5, 1_691_550),
            (40, 1_691_550),
        ];
        for (stability, micros) in stability_cases {
            let soft = Some(Duration::from_micros(micros));
            assert_eq!(soft_after(stability, 500), soft, "stability {stability}");
        }
        // Node share at stability 2 (110%, 1969 ms): 81% at 900‰, 162% at 300‰, 67% (from
        // 67.5) at 1000‰, 202% (from 202.5) at 0‰.
        let share_cases = [
            (900, 1_594_890),
            (300, 3_189_780),
            (1000, 1_319_230),
            (0, 3_977_380),
        ];
        for (permille, micros) in share_cases {
            let soft = Some(Duration::from_micros(micros));
            assert_eq!(soft_after(2, permille), soft, "share {permille}");
        }
        // Scaling never passes the hard limit.
        let short = Limits {
            time: Some(ms(100)),
            increment: ms(1000),
            moves_to_go: Some(1),
            move_overhead: ms(10),
            ..Limits::default()
        };
        let mut tm = TimeManager::new(&short, start);
        tm.rescale(0, 0, Params::DEFAULT);
        assert!(tm.soft() <= tm.hard());
        // movetime and unlimited searches are never scaled.
        let fixed = Limits {
            move_time: Some(ms(500)),
            move_overhead: ms(10),
            ..Limits::default()
        };
        for limits in [fixed, Limits::default()] {
            let mut tm = TimeManager::new(&limits, start);
            let before = tm.soft();
            tm.rescale(5, 100, Params::DEFAULT);
            assert_eq!(tm.soft(), before, "{limits:?}");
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
