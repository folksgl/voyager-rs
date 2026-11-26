//! Time management (D-31): the simple cap, as a soft and a hard limit.
//!
//! The cap is `remaining / 20 + increment / 2` (CONSTANTS). The two limits are checked in
//! different places:
//! - **soft:** checked between iterations. Never *start* an iteration past it.
//! - **hard:** checked inside the search through the 1024-node poll. It subtracts
//!   `Move Overhead`.
//!
//! The stability multiplier is fixed at 1.0. Later improvements change it, and the structure
//! stays as it is.

use std::time::{Duration, Instant};

use super::Limits;

/// D-31's stability multiplier on the soft limit. Fixed at 1.0 in v1.
const STABILITY: f64 = 1.0;

/// The divisor applied to the remaining time when the GUI sends no `movestogo`.
const DEFAULT_MOVES_TO_GO: u64 = 20;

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
    /// The limits for a search that starts at `start`. With `infinite`, or with neither a
    /// clock nor `movetime`, there is no time limit.
    #[must_use]
    pub fn new(limits: &Limits, start: Instant) -> Self {
        let (soft, hard) = if limits.infinite {
            (None, None)
        } else if let Some(move_time) = limits.move_time {
            let hard = move_time.saturating_sub(limits.move_overhead);
            (Some(hard), Some(hard))
        } else if let Some(remaining) = limits.time {
            let moves_to_go = limits
                .moves_to_go
                .map_or(DEFAULT_MOVES_TO_GO, |m| m.clamp(1, DEFAULT_MOVES_TO_GO));
            let divisor = u32::try_from(moves_to_go).unwrap_or(1);
            let cap = (remaining / divisor + limits.increment / 2).min(remaining);
            let hard = cap.saturating_sub(limits.move_overhead);
            // The soft limit never exceeds the hard one. D-31 doesn't say what the hard limit
            // becomes once the multiplier can go above 1.0. Decide that when it is unstubbed.
            let soft = hard.mul_f64(STABILITY).min(hard);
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
        let cases: [(Limits, Option<Duration>); 7] = [
            // remaining/20 + inc/2 - overhead
            (clock(60_000, 0, None), Some(ms(2990))),
            (clock(60_000, 1000, None), Some(ms(3490))),
            // movestogo divides instead, capped at 20 and floored at 1.
            (clock(60_000, 0, Some(10)), Some(ms(5990))),
            (clock(60_000, 0, Some(40)), Some(ms(2990))),
            // A cap is never larger than the time left.
            (clock(100, 1000, Some(1)), Some(ms(90))),
            // movetime, less the overhead.
            (
                Limits {
                    move_time: Some(ms(500)),
                    move_overhead: ms(10),
                    ..Limits::default()
                },
                Some(ms(490)),
            ),
            // Overhead larger than the cap saturates to zero.
            (clock(100, 0, None), Some(ms(0))),
        ];
        let start = Instant::now();
        for (limits, expected) in cases {
            let tm = TimeManager::new(&limits, start);
            assert_eq!(tm.hard(), expected, "{limits:?}");
            assert_eq!(tm.soft(), expected, "{limits:?}");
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
