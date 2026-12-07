//! Lazy SMP (D-24): several threads search the same root, and they communicate only through
//! the transposition table.
//!
//! [`search_threads`] runs one `go` on a [`ThreadSet`]:
//! - The **main** thread is the caller's. It alone keeps the clock, sends the [`Report`]s and
//!   chooses the [`SearchResult`]. It is [`super::search`] with one difference: its node count
//!   includes the helpers'.
//! - Each **helper** runs the same iterative-deepening loop over its own [`ThreadData`], with no
//!   clock, no node limit and no reports. Nothing makes the threads differ on purpose. Their
//!   timing and the entries they find in the shared table spread them across depths and move
//!   orders.
//! - When the main thread finishes, it raises the stop flag. The helpers abort at their next
//!   poll, and the call returns once they are all joined.
//!
//! One thread is exactly [`super::search`], so a `Threads=1` search and `bench` are unchanged.
//!
//! Each thread publishes its node count in its own [`NodeCounter`] at every poll (D-24, amended
//! 2026-11-28). These counters are the one piece of shared state other than the table and the
//! stop flag. A thread writes only its own counter, and only the main thread reads them, for
//! `info nodes` and the node limit. They carry no search data.

use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use super::{Limits, Report, SearchResult, Shared, Signals, ThreadData, iterative_deepening};
use crate::board::{Key, Position};
use crate::search::Params;

/// A search thread's stack: 8 MiB rather than Rust's 2 MiB default (D-24, CONSTANTS,
/// INVARIANT 21).
pub(crate) const SEARCH_STACK: usize = 8 * 1024 * 1024;

/// One helper's published node and tablebase-hit counts, alone on a cache line so that no two
/// threads' writes contend.
#[derive(Debug, Default)]
#[repr(align(64))]
pub(crate) struct NodeCounter {
    /// Nodes searched.
    nodes: AtomicU64,
    /// Successful tablebase probes (S7.4).
    tbhits: AtomicU64,
}

impl NodeCounter {
    /// Publishes `nodes` as the thread's count so far.
    pub(crate) fn publish(&self, nodes: u64) {
        self.nodes.store(nodes, Ordering::Relaxed);
    }

    /// Publishes `tbhits` as the thread's count so far.
    pub(crate) fn publish_tbhits(&self, tbhits: u64) {
        self.tbhits.store(tbhits, Ordering::Relaxed);
    }

    /// The node count last published.
    fn get(&self) -> u64 {
        self.nodes.load(Ordering::Relaxed)
    }
}

/// The sum of the helpers' published node counts.
pub(crate) fn published(counters: &[NodeCounter]) -> u64 {
    counters
        .iter()
        .fold(0, |sum, counter| sum.saturating_add(counter.get()))
}

/// The sum of the helpers' published tablebase hits.
pub(crate) fn published_tbhits(counters: &[NodeCounter]) -> u64 {
    counters.iter().fold(0, |sum, counter| {
        sum.saturating_add(counter.tbhits.load(Ordering::Relaxed))
    })
}

/// What one thread does in a search.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Role<'a> {
    /// The only thread: [`super::search`].
    Single,
    /// The main thread of several. It counts the helpers' nodes too.
    Main(&'a [NodeCounter]),
    /// A helper. It publishes its node count here.
    Helper(&'a NodeCounter),
}

/// The per-thread state of every search thread: the main thread's first, then the helpers'.
/// It persists between searches, so each thread keeps its learned history until `ucinewgame`.
pub struct ThreadSet {
    /// The main thread's.
    main: Box<ThreadData>,
    /// One per helper.
    helpers: Vec<Box<ThreadData>>,
    /// One per helper, in the same order.
    counters: Box<[NodeCounter]>,
    /// Makes every helper panic as it starts, to test that the main thread's result survives.
    #[cfg(test)]
    panic_helpers: bool,
}

impl ThreadSet {
    /// State for `threads` threads. Zero counts as one.
    #[must_use]
    pub fn new(threads: usize) -> Self {
        let mut set = Self {
            main: ThreadData::new(),
            helpers: Vec::new(),
            counters: Box::new([]),
            #[cfg(test)]
            panic_helpers: false,
        };
        set.resize(threads);
        set
    }

    /// Grows or shrinks the set to `threads` threads (zero counts as one). The threads that
    /// remain keep what they have learned. New ones start fresh.
    pub fn resize(&mut self, threads: usize) {
        let helpers = threads.saturating_sub(1);
        if helpers == self.helpers.len() {
            return;
        }
        self.helpers.truncate(helpers);
        while self.helpers.len() < helpers {
            self.helpers.push(ThreadData::new());
        }
        self.counters = (0..helpers).map(|_| NodeCounter::default()).collect();
    }

    /// How many threads a search runs.
    #[must_use]
    pub fn threads(&self) -> usize {
        1 + self.helpers.len()
    }

    /// The main thread's state.
    #[must_use]
    pub fn main(&self) -> &ThreadData {
        &self.main
    }

    /// Forgets everything every thread has learned. `ucinewgame` does this (INVARIANT 30).
    pub fn clear(&mut self) {
        for td in self.all() {
            td.clear();
        }
    }

    /// Sets every thread's search parameters (D-36).
    pub(crate) fn set_params(&mut self, params: Params) {
        for td in self.all() {
            td.params = params;
        }
    }

    /// Every thread's state, the main thread's first.
    fn all(&mut self) -> impl Iterator<Item = &mut ThreadData> {
        std::iter::once(&mut *self.main).chain(self.helpers.iter_mut().map(|td| &mut **td))
    }
}

/// Raises the stop flag when dropped. The main thread holds one while the helpers run, so that
/// they stop even if it panics, and the scope that joins them can't wait forever.
struct StopOnDrop<'a>(&'a Signals);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// [`super::search`] on every thread of `set` (Lazy SMP). The calling thread is the main
/// thread: it sends the reports, and its result is the one returned. Returns once every
/// helper has been joined.
///
/// With one thread, this is exactly [`super::search`]. With more, it raises the stop flag
/// when the main thread finishes, which is what stops the helpers. A helper that can't be
/// spawned is left out, and the search runs with the others. A helper that panics is dropped
/// the same way: the main thread's result is still returned.
pub fn search_threads(
    root: &Position,
    history: &[Key],
    limits: &Limits,
    shared: Shared<'_>,
    set: &mut ThreadSet,
    report: impl FnMut(&Report<'_>),
) -> SearchResult {
    #[cfg(test)]
    let panic_helpers = set.panic_helpers;
    let ThreadSet {
        main,
        helpers,
        counters,
        ..
    } = set;
    // A tablebase root is answered from the tables alone, so it needs no helpers. A strength
    // search is single-threaded by definition (D-46): its move must depend on the root alone.
    if helpers.is_empty()
        || limits.strength.is_some()
        || super::tablebase_root(root, limits, shared).is_some()
    {
        return super::search(root, history, limits, shared, main, report);
    }

    // Once, before any thread probes, so that every thread stores under the new generation.
    shared.tt.new_search();
    for counter in counters.iter() {
        counter.publish(0);
        counter.publish_tbhits(0);
    }
    let counters = &**counters;
    thread::scope(|scope| {
        let stop = StopOnDrop(shared.signals);
        let mut handles = Vec::with_capacity(helpers.len());
        for (td, counter) in helpers.iter_mut().zip(counters) {
            let td: &mut ThreadData = td;
            // A helper that won't start is left out: the search is still correct without it.
            let spawned = thread::Builder::new()
                .name("helper".to_owned())
                .stack_size(SEARCH_STACK)
                .spawn_scoped(scope, move || {
                    #[cfg(test)]
                    tests::panic_if(panic_helpers);
                    iterative_deepening(
                        root,
                        history,
                        limits,
                        shared,
                        td,
                        Role::Helper(counter),
                        |_| {},
                    );
                });
            if let Ok(handle) = spawned {
                handles.push(handle);
            }
        }
        let result = iterative_deepening(
            root,
            history,
            limits,
            shared,
            main,
            Role::Main(counters),
            report,
        );
        drop(stop);
        // Joined by hand, so that a helper's panic is dropped here. Left to the scope, it
        // would panic again and lose the main thread's result: the search is still correct
        // without that helper. Its state is reset at the next search like any other's.
        for handle in handles {
            let _ = handle.join();
        }
        result
    })
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;
    use std::time::Duration;

    use super::*;
    use crate::board::Color;
    use crate::eval::{self, Network};
    use crate::movegen::Move;
    use crate::search::{TranspositionTable, search};

    static NET: LazyLock<Network> = LazyLock::new(|| eval::net::load().unwrap());

    /// What a helper runs first when its [`ThreadSet`] asks it to panic.
    pub(super) fn panic_if(asked: bool) {
        assert!(!asked, "a helper panicked, as the test asked");
    }

    /// What one search reported.
    struct Run {
        result: SearchResult,
        depths: Vec<u32>,
        pvs: Vec<Vec<Move>>,
        /// The last report's node count.
        nodes: u64,
    }

    fn run(set: &mut ThreadSet, limits: &Limits, signals: &Signals) -> Run {
        let tt = TranspositionTable::new(4);
        let shared = Shared {
            signals,
            tt: &tt,
            net: &NET,
            syzygy: None,
        };
        let (mut depths, mut pvs, mut nodes) = (Vec::new(), Vec::new(), 0);
        let result = search_threads(&Position::startpos(), &[], limits, shared, set, |r| {
            depths.push(r.depth);
            pvs.push(r.pv.to_vec());
            nodes = r.nodes;
        });
        Run {
            result,
            depths,
            pvs,
            nodes,
        }
    }

    fn to_depth(depth: u32) -> Limits {
        Limits {
            depth: Some(depth),
            ..Limits::default()
        }
    }

    fn is_legal_at_start(m: Move) -> bool {
        crate::uci::resolve(&Position::startpos(), m) == Some(m)
    }

    #[test]
    fn one_thread_is_the_single_threaded_search() {
        let limits = to_depth(6);
        let threaded = run(&mut ThreadSet::new(1), &limits, &Signals::new());

        let tt = TranspositionTable::new(4);
        let signals = Signals::new();
        let shared = Shared {
            signals: &signals,
            tt: &tt,
            net: &NET,
            syzygy: None,
        };
        let mut td = ThreadData::new();
        let mut pvs = Vec::new();
        let result = search(&Position::startpos(), &[], &limits, shared, &mut td, |r| {
            pvs.push(r.pv.to_vec());
        });
        assert_eq!(threaded.result, result);
        assert_eq!(threaded.pvs, pvs);
        assert_eq!(threaded.nodes, td.nodes());
        // The single-threaded search leaves the stop flag alone.
        assert!(!signals.is_stopped());
    }

    #[test]
    fn a_strength_search_ignores_extra_threads() {
        use crate::search::strength::{Level, Settings, Strength};
        let limits = Limits {
            strength: Some(Strength {
                level: Level::Fixed(Settings {
                    nodes: 5_000,
                    temperature: 30_000,
                    book: None,
                }),
                seed: 11,
            }),
            ..Limits::default()
        };
        let one = run(&mut ThreadSet::new(1), &limits, &Signals::new());
        let four = run(&mut ThreadSet::new(4), &limits, &Signals::new());
        assert_eq!(
            (four.result, four.depths, four.pvs, four.nodes),
            (one.result, one.depths, one.pvs, one.nodes)
        );
    }

    #[test]
    fn several_threads_finish_a_fixed_depth_and_count_every_thread() {
        let mut set = ThreadSet::new(4);
        let signals = Signals::new();
        let run = run(&mut set, &to_depth(8), &signals);
        assert_eq!(run.depths, (1..=8).collect::<Vec<_>>());
        assert!(is_legal_at_start(run.result.best));
        assert_eq!(run.pvs.last().unwrap().first(), Some(&run.result.best));
        // The last report counted the helpers' published nodes as well as the main thread's.
        assert!(run.nodes > set.main().nodes(), "{}", run.nodes);
        // The main thread stopped the helpers on its way out.
        assert!(signals.is_stopped());
    }

    #[test]
    fn several_threads_wait_for_stop_under_infinite() {
        let mut set = ThreadSet::new(3);
        let signals = Signals::new();
        let limits = Limits {
            infinite: true,
            ..Limits::default()
        };
        thread::scope(|scope| {
            let handle = scope.spawn(|| run(&mut set, &limits, &signals));
            thread::sleep(Duration::from_millis(50));
            assert!(!handle.is_finished(), "returned before stop");
            signals.stop();
            let run = handle.join().unwrap();
            assert!(is_legal_at_start(run.result.best));
        });
    }

    #[test]
    fn the_main_thread_counts_the_helpers_nodes_towards_the_limit() {
        const LIMIT: u64 = 1_000_000;
        let limits = Limits {
            nodes: Some(LIMIT),
            ..Limits::default()
        };
        let tt = TranspositionTable::new(1);
        let signals = Signals::new();
        let shared = Shared {
            signals: &signals,
            tt: &tt,
            net: &NET,
            syzygy: None,
        };
        let root = Position::startpos();
        // Helpers that have already searched the whole budget between them.
        let counters = [NodeCounter::default(), NodeCounter::default()];
        counters[0].publish(LIMIT / 2);
        counters[1].publish(LIMIT / 2);
        let mut td = ThreadData::new();
        let (mut depths, mut nodes) = (Vec::new(), Vec::new());
        let result = iterative_deepening(
            &root,
            &[],
            &limits,
            shared,
            &mut td,
            Role::Main(&counters),
            |r| {
                depths.push(r.depth);
                nodes.push(r.nodes);
            },
        );
        // The first iteration always finishes, and then the budget is spent.
        assert_eq!(depths, vec![1]);
        assert_eq!(nodes, vec![td.nodes() + LIMIT]);
        assert!(is_legal_at_start(result.best));
    }

    #[test]
    fn a_helper_publishes_its_nodes_and_ignores_the_node_limit() {
        let limits = Limits {
            nodes: Some(1),
            depth: Some(4),
            ..Limits::default()
        };
        let tt = TranspositionTable::new(1);
        let signals = Signals::new();
        let shared = Shared {
            signals: &signals,
            tt: &tt,
            net: &NET,
            syzygy: None,
        };
        let counter = NodeCounter::default();
        let mut td = ThreadData::new();
        let mut reports = 0;
        iterative_deepening(
            &Position::startpos(),
            &[],
            &limits,
            shared,
            &mut td,
            Role::Helper(&counter),
            |_| reports += 1,
        );
        // It searched every iteration, past the main thread's node limit, and its final
        // count is published.
        assert!(td.nodes() > 1);
        assert_eq!(counter.get(), td.nodes());
        assert_eq!(reports, 0);
    }

    #[test]
    fn a_helper_panic_keeps_the_main_threads_result() {
        let mut set = ThreadSet::new(3);
        set.panic_helpers = true;
        let signals = Signals::new();
        let run = run(&mut set, &to_depth(5), &signals);
        assert_eq!(run.depths, (1..=5).collect::<Vec<_>>());
        assert!(is_legal_at_start(run.result.best));
        assert!(signals.is_stopped());
        // The set survives, and the next search runs every thread again.
        set.panic_helpers = false;
        let again = self::run(&mut set, &to_depth(5), &Signals::new());
        assert!(is_legal_at_start(again.result.best));
    }

    #[test]
    fn resizing_keeps_what_the_remaining_threads_learned() {
        let quiet: Move = "g1f3".parse().unwrap();
        let mut set = ThreadSet::new(2);
        for td in set.all() {
            td.history.update(Color::White, quiet, &[], 5);
        }
        let learned = set.helpers[0].history.get(Color::White, quiet);
        assert!(learned > 0);

        set.resize(3);
        assert_eq!((set.threads(), set.counters.len()), (3, 2));
        assert_eq!(set.helpers[0].history.get(Color::White, quiet), learned);
        assert_eq!(set.helpers[1].history.get(Color::White, quiet), 0);

        set.resize(0);
        assert_eq!((set.threads(), set.counters.len()), (1, 0));
        assert_eq!(set.main().history.get(Color::White, quiet), learned);

        set.resize(2);
        set.clear();
        assert!(set.all().all(|td| td.history.get(Color::White, quiet) == 0));
    }
}
