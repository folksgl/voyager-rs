//! The control state shared between the protocol thread and the search (D-37).
//!
//! D-37's stop flag is the shared control state INVARIANT 19 names. The ponder flag sits next
//! to it because D-37 also requires `go ponder` to become a normal search on `ponderhit`
//! without restarting, and the search has to learn that somehow. Both are plain `AtomicBool`s.
//! They carry no data, only a signal, so `Relaxed` ordering is enough.

use std::sync::atomic::{AtomicBool, Ordering};

/// How often, in nodes, the search polls the stop flag and the hard time limit (D-37). A
/// power of two, so the test is a mask.
pub const POLL_INTERVAL: u64 = 1024;

/// Whether a search that has visited `nodes` nodes is due to poll. Polling can end a search
/// earlier. It never changes what is searched at a fixed depth (INVARIANT 33).
#[must_use]
pub const fn due_to_poll(nodes: u64) -> bool {
    nodes & (POLL_INTERVAL - 1) == 0
}

/// The flags one search reads and the protocol thread writes.
#[derive(Debug, Default)]
pub struct Signals {
    /// Set by `stop`, `quit` or `ucinewgame`. The search unwinds and reports its best move.
    stop: AtomicBool,
    /// Set by `go ponder` and cleared by `ponderhit`. No time limit applies while it is set.
    pondering: AtomicBool,
}

impl Signals {
    /// Fresh flags: not stopped, not pondering.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            stop: AtomicBool::new(false),
            pondering: AtomicBool::new(false),
        }
    }

    /// Asks the search to stop.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Whether the search has been asked to stop.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Re-arms the flags for a new search.
    pub fn reset(&self, pondering: bool) {
        self.stop.store(false, Ordering::Relaxed);
        self.pondering.store(pondering, Ordering::Relaxed);
    }

    /// `ponderhit`: the ponder search becomes a timed one.
    pub fn ponder_hit(&self) {
        self.pondering.store(false, Ordering::Relaxed);
    }

    /// Whether the search is still pondering.
    #[must_use]
    pub fn is_pondering(&self) -> bool {
        self.pondering.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polls_every_interval() {
        let polled: Vec<u64> = (1..=4096).filter(|&n| due_to_poll(n)).collect();
        assert_eq!(polled, vec![1024, 2048, 3072, 4096]);
    }

    #[test]
    fn flags_round_trip() {
        let signals = Signals::new();
        assert!(!signals.is_stopped() && !signals.is_pondering());
        signals.reset(true);
        assert!(signals.is_pondering());
        signals.ponder_hit();
        signals.stop();
        assert!(signals.is_stopped() && !signals.is_pondering());
        signals.reset(false);
        assert!(!signals.is_stopped());
    }
}
