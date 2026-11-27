//! The search: iterative deepening over a negamax alpha-beta root (D-16, D-17, D-18).
//!
//! Layering: `search` depends on [`board`](crate::board), [`movegen`] and
//! [`eval`]. It never depends on `uci`, which is a codec, or on
//! [`control`](crate::control), which drives it. It takes [`Limits`] in and gives a
//! [`SearchResult`] and a stream of [`Report`]s out.
//!
//! **What is real and what is a stub.** These are real and stay:
//! - the iterative-deepening shell: limits, the soft and hard time checks, the ponder and
//!   infinite wait, and the at-least-one-`info` rule
//! - [`TimeManager`], [`Signals`], [`ThreadData`]'s PV table and [`draw_score`]
//! - the [`TranspositionTable`] (D-19)
//!
//! One stub remains: `root_search` is a STUB(S4.5) that searches nothing. Until it lands,
//! every search answers with the first legal root move (honouring `searchmoves`), or
//! [`Move::NONE`] when the root has none.

mod draw;
mod limits;
mod signals;
mod thread_data;
mod time;
mod tt;

use std::time::{Duration, Instant};

pub use draw::draw_score;
pub use limits::Limits;
pub use signals::{POLL_INTERVAL, Signals, due_to_poll};
pub use thread_data::ThreadData;
pub use time::TimeManager;
pub use tt::{Bound, TranspositionTable, TtHit};

use crate::board::{Key, Position};
use crate::eval::{self, Accumulators, Network, score};
use crate::movegen::{self, Move, MoveList};

/// The deepest a search goes, in plies. It matches D-26's `MAX_PLY` and sizes every per-ply
/// array.
pub const MAX_PLY: usize = 256;
const _: () = assert!(score::MAX_PLY == 256);

/// The deepest iteration iterative deepening starts.
const MAX_DEPTH: u32 = 255;

/// How long the infinite or ponder wait sleeps between looks at the flags.
const WAIT_SLICE: Duration = Duration::from_millis(1);

/// The read-only state a search shares with its caller and with other threads.
#[derive(Clone, Copy)]
pub struct Shared<'a> {
    /// The stop and ponder flags (D-37).
    pub signals: &'a Signals,
    /// The transposition table (D-19).
    pub tt: &'a TranspositionTable,
    /// The embedded net (D-25).
    pub net: &'a Network,
}

/// One iteration's progress, borrowed so that reporting allocates nothing (INVARIANT 20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report<'a> {
    /// The iteration's depth. 0 means no iteration completed.
    pub depth: u32,
    /// The deepest ply reached.
    pub seldepth: u32,
    /// The score in centipawns from the side to move's point of view, or a D-26 mate score.
    pub score: i32,
    /// Nodes searched so far.
    pub nodes: u64,
    /// Time searched so far.
    pub elapsed: Duration,
    /// Transposition-table fill, in permille.
    pub hashfull: u32,
    /// The principal variation.
    pub pv: &'a [Move],
}

/// What a search found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchResult {
    /// The move to play. [`Move::NONE`] when the root has no legal move.
    pub best: Move,
    /// The expected reply, if the principal variation has one.
    pub ponder: Option<Move>,
}

/// Searches `root` within `limits`, calling `report` once per completed iteration (and at
/// least once), and returns the best move.
///
/// `history` is the game's position keys before `root`, oldest first, for repetition
/// detection (S4.8).
///
/// Under `infinite`, and while pondering, this doesn't return before
/// [`Signals::stop`] even if the search finishes early. UCI forbids a `bestmove` before `stop`
/// in those modes. A `ponderhit` ends the wait for a ponder search.
pub fn search(
    root: &Position,
    history: &[Key],
    limits: &Limits,
    shared: Shared<'_>,
    td: &mut ThreadData,
    mut report: impl FnMut(&Report<'_>),
) -> SearchResult {
    let mut clock = TimeManager::new(limits, Instant::now());
    let mut pondering = shared.signals.is_pondering();
    td.new_search();
    shared.tt.new_search();

    let root_moves = root_moves(root, &limits.searchmoves);
    let mut result = SearchResult {
        best: root_moves.as_slice().first().copied().unwrap_or(Move::NONE),
        ponder: None,
    };

    let max_depth = limits.depth.map_or(MAX_DEPTH, |d| d.clamp(1, MAX_DEPTH));
    let mut reported = false;
    for depth in 1..=max_depth {
        if root_moves.is_empty() {
            break;
        }
        // The first iteration always runs to completion, so there is always a root best move.
        let abort_allowed = depth > 1;
        let Some(score) = root_search(
            root,
            history,
            depth,
            &root_moves,
            shared,
            td,
            &clock,
            abort_allowed,
        ) else {
            break;
        };
        let pv = td.pv.line(0);
        if let Some(&best) = pv.first() {
            result = SearchResult {
                best,
                ponder: pv.get(1).copied(),
            };
        }
        report(&Report {
            depth,
            seldepth: td.seldepth,
            score,
            nodes: td.nodes,
            elapsed: clock.elapsed(),
            hashfull: shared.tt.hashfull(),
            pv,
        });
        reported = true;

        if pondering && !shared.signals.is_pondering() {
            // ponderhit: the clock starts now, not at the `go` (D-37).
            pondering = false;
            clock.restart(Instant::now());
        }
        let out_of_nodes = limits.nodes.is_some_and(|n| td.nodes >= n);
        if shared.signals.is_stopped() || out_of_nodes || (!pondering && clock.soft_expired()) {
            break;
        }
    }

    if !reported {
        report(&Report {
            depth: 0,
            seldepth: 0,
            score: static_eval(root, shared.net),
            nodes: td.nodes,
            elapsed: clock.elapsed(),
            hashfull: shared.tt.hashfull(),
            pv: &[],
        });
    }

    // Nothing more to search, but the GUI hasn't released us yet.
    while !shared.signals.is_stopped() && (limits.infinite || shared.signals.is_pondering()) {
        std::thread::sleep(WAIT_SLICE);
    }
    result
}

/// The legal root moves, restricted to `searchmoves` when it isn't empty.
fn root_moves(root: &Position, searchmoves: &[Move]) -> MoveList {
    let check_info = movegen::CheckInfo::new(root);
    let mut generated = MoveList::new();
    movegen::generate(root, &mut generated);
    let mut legal = MoveList::new();
    for &m in generated.as_slice() {
        if movegen::is_legal(root, &check_info, m)
            && (searchmoves.is_empty() || searchmoves.contains(&m))
        {
            legal.push(m);
        }
    }
    legal
}

/// The root's static evaluation, from a fresh accumulator refresh.
fn static_eval(root: &Position, net: &Network) -> i32 {
    let mut accumulators = Accumulators::default();
    accumulators.refresh(net, root);
    eval::evaluate(net, root, &accumulators)
}

/// One iteration at `depth`: searches `root_moves`, leaves the principal variation in
/// `td.pv`'s root row, and returns the score. Returns `None` if the iteration was aborted
/// before it produced a root best move.
///
/// `abort_allowed` is false for the first iteration, which must finish.
///
/// **STUB(S4.5):** searches nothing and returns `None`. The real version is negamax PVS with
/// fail-soft bounds and aspiration windows (D-16, D-17, D-18). It polls
/// [`due_to_poll`]/[`Signals`]/[`TimeManager::hard_expired`] every [`POLL_INTERVAL`] nodes,
/// and it checks the abort flag before every transposition-table store (INVARIANT 29).
#[expect(
    clippy::too_many_arguments,
    reason = "the seam's final shape; S4.5 may fold these into a per-search context"
)]
fn root_search(
    root: &Position,
    history: &[Key],
    depth: u32,
    root_moves: &MoveList,
    shared: Shared<'_>,
    td: &mut ThreadData,
    clock: &TimeManager,
    abort_allowed: bool,
) -> Option<i32> {
    let _ = (
        root,
        history,
        depth,
        root_moves,
        shared,
        td,
        clock,
        abort_allowed,
    );
    None
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use super::*;

    static NET: LazyLock<Network> = LazyLock::new(|| eval::net::load().unwrap());

    fn run(limits: &Limits, signals: &Signals) -> (SearchResult, Vec<u32>) {
        let tt = TranspositionTable::default();
        let shared = Shared {
            signals,
            tt: &tt,
            net: &NET,
        };
        let mut td = ThreadData::new();
        let mut depths = Vec::new();
        let result = search(&Position::startpos(), &[], limits, shared, &mut td, |r| {
            depths.push(r.depth);
        });
        (result, depths)
    }

    #[test]
    fn the_stub_search_returns_a_legal_root_move_and_reports_once() {
        // STUB(S4.5): the root search searches nothing, so the answer is the first legal root
        // move. Replace with a real best-move assertion once the search exists.
        let (result, depths) = run(&Limits::default(), &Signals::new());
        assert_eq!(
            result.best,
            root_moves(&Position::startpos(), &[]).as_slice()[0]
        );
        assert!(crate::uci::resolve(&Position::startpos(), result.best).is_some());
        assert_eq!(result.ponder, None);
        assert_eq!(depths, vec![0]);
    }

    #[test]
    fn the_root_moves_are_the_legal_moves_restricted_to_searchmoves() {
        let start = Position::startpos();
        assert_eq!(root_moves(&start, &[]).len(), 20);
        let restricted = [
            "g1f3".parse::<Move>().unwrap(),
            crate::uci::resolve(&start, "e2e4".parse().unwrap()).unwrap(),
        ];
        let moves = root_moves(&start, &restricted);
        assert_eq!(moves.len(), 2);
        assert!(restricted.iter().all(|m| moves.as_slice().contains(m)));
        // A checkmated position has no root moves.
        let mated = crate::notation::fen::parse("R5k1/5ppp/8/8/8/8/8/6K1 b - - 0 1").unwrap();
        assert!(root_moves(&mated, &[]).is_empty());
    }

    #[test]
    fn an_infinite_search_waits_for_stop() {
        let signals = Signals::new();
        let limits = Limits {
            infinite: true,
            ..Limits::default()
        };
        std::thread::scope(|scope| {
            let handle = scope.spawn(|| run(&limits, &signals));
            std::thread::sleep(Duration::from_millis(20));
            assert!(!handle.is_finished(), "returned before stop");
            signals.stop();
            let (result, _) = handle.join().unwrap();
            // STUB(S4.5): the first legal root move until the root search exists.
            assert_eq!(
                result.best,
                root_moves(&Position::startpos(), &[]).as_slice()[0]
            );
        });
    }

    #[test]
    fn a_ponder_search_waits_for_ponderhit() {
        let signals = Signals::new();
        signals.reset(true);
        let limits = Limits {
            ponder: true,
            ..Limits::default()
        };
        std::thread::scope(|scope| {
            let handle = scope.spawn(|| run(&limits, &signals));
            std::thread::sleep(Duration::from_millis(20));
            assert!(!handle.is_finished(), "returned before ponderhit");
            signals.ponder_hit();
            handle.join().unwrap();
        });
    }
}
