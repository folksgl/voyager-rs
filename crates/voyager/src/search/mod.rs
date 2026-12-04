//! The search: iterative deepening over a negamax alpha-beta root (D-16, D-17, D-18).
//!
//! Layering: `search` depends on [`board`](crate::board), [`movegen`] and
//! [`eval`]. It never depends on `uci`, which is a codec, or on
//! [`control`](crate::control), which drives it. It takes [`Limits`] in and gives a
//! [`SearchResult`] and a stream of [`Report`]s out.
//!
//! The pieces:
//! - the iterative-deepening shell here: limits, the soft time check between iterations, the
//!   ponder and infinite wait, and the at-least-one-`info` rule
//! - the search core in `negamax`: fail-soft PVS under an aspiration window at the root,
//!   quiescence at the horizon (D-20), with the hard time limit, the node limit and the stop
//!   flag polled inside it
//! - move ordering in `ordering` (D-21): the table move, winning captures, killers, quiets by
//!   butterfly history, losing captures, then under-promotions
//! - [`TimeManager`], [`Signals`], [`ThreadData`] (the PV table, the NNUE accumulator
//!   stack, history and killers) and [`draw_score`]
//! - the [`TranspositionTable`] (D-19)
//! - repetition detection in `repetition` (D-23): one key stack over the game's history and the
//!   search path, twofold inside the search and threefold with the game
//! - D-36's parameter registry in `params`: every pruning margin and threshold, constant in a
//!   release build and a UCI spin option in a `tune` build
//! - late move reductions' table in `reductions` (D-22), built from those parameters
//! - Lazy SMP in `smp` (D-24): [`search_threads`] runs the same search on every thread of a
//!   [`ThreadSet`], and the threads share only the table
//! - D-33's KPK bitbase in [`kpk`]: a drawn king-and-pawn ending below the root is a draw
//!   without a search
//! - search statistics in `stats`: write-only counters a `stats` build's `bench` prints, and a
//!   release build compiles away (D-39, INVARIANT 40)

mod correction;
mod draw;
pub mod kpk;
mod limits;
mod negamax;
mod ordering;
mod params;
mod reductions;
mod repetition;
mod signals;
mod smp;
mod stats;
pub mod syzygy;
mod thread_data;
mod time;
mod tt;

use std::cmp::Reverse;
use std::time::Duration;

pub use draw::draw_score;
pub use limits::Limits;
pub(crate) use params::{Param, Params, REGISTRY};
pub use signals::{POLL_INTERVAL, Signals, due_to_poll};
pub(crate) use smp::SEARCH_STACK;
pub use smp::{ThreadSet, search_threads};
#[cfg(feature = "stats")]
pub use stats::Stats;
#[cfg(all(test, feature = "stats"))]
pub(crate) use stats::{Context, Event};
pub use thread_data::ThreadData;
pub use time::TimeManager;
pub use tt::{Bound, TranspositionTable, TtHit};

use crate::board::{Key, Position};
use crate::eval::{self, Accumulators, Network, score};
use crate::movegen::{self, Move, MoveList};
use negamax::{Iteration, Searcher};
use smp::Role;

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
    /// Open Syzygy tables, if `SyzygyPath` names any (D-33, S7.4). Shared by reference like the
    /// table: never cloned, which is what keeps the root's DTZ probe available.
    pub syzygy: Option<&'a syzygy::Syzygy>,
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
    /// Successful tablebase probes so far.
    pub tbhits: u64,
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
/// detection (D-23). Below the root, a position seen once before inside the search is a draw,
/// and so is one seen twice at or before the root. Only the keys the root's halfmove clock can
/// reach are read, so a FEN root's clock may exceed `history.len()`.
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
    report: impl FnMut(&Report<'_>),
) -> SearchResult {
    iterative_deepening(root, history, limits, shared, td, Role::Single, report)
}

/// [`search`] as one thread of a search plays `role` in it. Only [`Role::Single`] starts a new
/// table generation: [`search_threads`] does that once for all of its threads. A helper never
/// calls `report`.
fn iterative_deepening(
    root: &Position,
    history: &[Key],
    limits: &Limits,
    shared: Shared<'_>,
    td: &mut ThreadData,
    role: Role<'_>,
    mut report: impl FnMut(&Report<'_>),
) -> SearchResult {
    td.new_search();
    if matches!(role, Role::Single) {
        shared.tt.new_search();
    }
    let helper = matches!(role, Role::Helper(_));
    let mut report = |r: &Report<'_>| {
        if !helper {
            report(r);
        }
    };

    // Only a single-threaded search probes the root: the DTZ probe must not run beside other
    // threads' probes, and `search_threads` sends every root the tables cover down this path.
    if matches!(role, Role::Single)
        && let Some((best, wdl)) = tablebase_root(root, limits, shared)
    {
        // D-33: the root is in the tables, so its move comes from them, by distance to
        // zeroing, without a search. It converts, and the fifty-move rule can't intervene.
        td.tbhits = 1;
        report(&Report {
            depth: 1,
            seldepth: 1,
            score: syzygy::score(wdl, 0),
            nodes: 0,
            elapsed: Duration::ZERO,
            hashfull: shared.tt.hashfull(),
            tbhits: 1,
            pv: &[best],
        });
        wait_for_release(limits, shared);
        return SearchResult { best, ponder: None };
    }

    let mut root_moves = root_moves(root, &limits.searchmoves);
    let mut result = SearchResult {
        best: root_moves.as_slice().first().copied().unwrap_or(Move::NONE),
        ponder: None,
    };

    let mut searcher = Searcher::new(root, history, limits, shared, td, role);
    let max_depth = limits.depth.map_or(MAX_DEPTH, |d| d.clamp(1, MAX_DEPTH));
    let mut previous = None;
    let mut reported = false;
    for depth in 1..=max_depth {
        if root_moves.is_empty() {
            break;
        }
        // The first iteration always runs to completion, so there is always a root best move.
        let score = match searcher.iterate(depth, &root_moves, previous) {
            Iteration::Complete(score) => score,
            Iteration::Aborted => {
                // D-31: the aborted iteration is discarded, except for a root best move it
                // proved.
                if let Some((best, ponder)) = searcher.root_best() {
                    result = SearchResult { best, ponder };
                }
                break;
            }
        };
        previous = Some(score);
        let nodes = searcher.nodes();
        let td = searcher.td();
        let pv = td.pv.line(0);
        if let Some(&best) = pv.first() {
            result = SearchResult {
                best,
                ponder: pv.get(1).copied(),
            };
            order_root(&mut root_moves, &td.root_move_nodes, best);
        }
        report(&Report {
            depth,
            seldepth: td.seldepth,
            score,
            nodes,
            elapsed: searcher.clock().elapsed(),
            hashfull: shared.tt.hashfull(),
            tbhits: searcher.tbhits(),
            pv,
        });
        reported = true;
        searcher.note_best_move(result.best);

        let out_of_nodes = searcher.out_of_nodes();
        let pondering = searcher.pondering();
        if shared.signals.is_stopped()
            || out_of_nodes
            || (!pondering && searcher.clock().soft_expired())
        {
            break;
        }
    }

    if !reported {
        report(&Report {
            depth: 0,
            seldepth: 0,
            score: unsearched_score(root, shared.net),
            nodes: searcher.nodes(),
            elapsed: searcher.clock().elapsed(),
            hashfull: shared.tt.hashfull(),
            tbhits: searcher.tbhits(),
            pv: &[],
        });
    }

    if let Role::Helper(counter) = role {
        // A helper has nothing to wait for, and the main thread stops it in any case.
        counter.publish(searcher.td().nodes);
        counter.publish_tbhits(searcher.td().tbhits);
        return result;
    }
    wait_for_release(limits, shared);
    result
}

/// Waits, when there is nothing more to search, until the GUI releases the search: under
/// `infinite` or while pondering, UCI allows no `bestmove` before `stop` (or `ponderhit`).
fn wait_for_release(limits: &Limits, shared: Shared<'_>) {
    while !shared.signals.is_stopped() && (limits.infinite || shared.signals.is_pondering()) {
        std::thread::sleep(WAIT_SLICE);
    }
}

/// The root's tablebase move and result, when tables are open, cover the root, and
/// `searchmoves` doesn't restrict it (D-33).
fn tablebase_root(
    root: &Position,
    limits: &Limits,
    shared: Shared<'_>,
) -> Option<(Move, syzygy::Wdl)> {
    if !limits.searchmoves.is_empty() {
        return None;
    }
    shared.syzygy?.probe_root(root)
}

/// Orders `moves` for the next iteration (D-18): `best`, the last one's best move, then the others
/// by the nodes it searched under each, most first. `nodes` is indexed as `moves` is. Moves with
/// equal counts keep their order.
fn order_root(moves: &mut MoveList, nodes: &[u64; MoveList::CAPACITY], best: Move) {
    let searched = moves.as_slice();
    let mut order: [usize; MoveList::CAPACITY] = std::array::from_fn(|i| i);
    let order = &mut order[..searched.len()];
    // The index makes every key distinct, so the unstable sort, which allocates nothing, is stable.
    order.sort_unstable_by_key(|&i| (searched[i] != best, Reverse(nodes[i]), i));
    let mut reordered = MoveList::new();
    for &i in order.iter() {
        reordered.push(searched[i]);
    }
    *moves = reordered;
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

/// The score reported when no root move was searched. With no legal move at all, the root is
/// checkmated or stalemated, and a stalemate goes through [`draw_score`] like every other draw
/// (INVARIANT 18). When `searchmoves` excluded every legal move, it is the static evaluation.
fn unsearched_score(root: &Position, net: &Network) -> i32 {
    if !root_moves(root, &[]).is_empty() {
        static_eval(root, net)
    } else if movegen::CheckInfo::new(root).in_check() {
        -score::MATE
    } else {
        draw_score(0)
    }
}

/// The root's static evaluation, from a fresh accumulator refresh.
fn static_eval(root: &Position, net: &Network) -> i32 {
    let mut accumulators = Accumulators::default();
    accumulators.refresh(net, root);
    eval::evaluate(net, root, &accumulators)
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use super::*;
    use crate::board::Color;
    use crate::eval::score::MATE;
    use crate::notation::fen;

    static NET: LazyLock<Network> = LazyLock::new(|| eval::net::load().unwrap());

    /// What one search reported, iteration by iteration.
    struct Run {
        result: SearchResult,
        depths: Vec<u32>,
        scores: Vec<i32>,
        pvs: Vec<Vec<Move>>,
        nodes: u64,
    }

    fn run_from(root: &Position, limits: &Limits, signals: &Signals) -> Run {
        run_with(root, limits, signals, ThreadData::new())
    }

    /// [`run_from`] over the given thread state.
    fn run_with(root: &Position, limits: &Limits, signals: &Signals, td: Box<ThreadData>) -> Run {
        run_after(root, &[], limits, signals, td)
    }

    /// [`run_with`] after the game whose keys are `history`.
    fn run_after(
        root: &Position,
        history: &[Key],
        limits: &Limits,
        signals: &Signals,
        mut td: Box<ThreadData>,
    ) -> Run {
        let tt = TranspositionTable::new(1);
        let shared = Shared {
            signals,
            tt: &tt,
            net: &NET,
            syzygy: None,
        };
        let (mut depths, mut scores, mut pvs) = (Vec::new(), Vec::new(), Vec::new());
        let result = search(root, history, limits, shared, &mut td, |r| {
            depths.push(r.depth);
            scores.push(r.score);
            pvs.push(r.pv.to_vec());
        });
        Run {
            result,
            depths,
            scores,
            pvs,
            nodes: td.nodes(),
        }
    }

    fn run(limits: &Limits, signals: &Signals) -> Run {
        run_from(&Position::startpos(), limits, signals)
    }

    fn to_depth(depth: u32) -> Limits {
        Limits {
            depth: Some(depth),
            ..Limits::default()
        }
    }

    /// The legal moves of `position`, by the full generator and the legality filter.
    fn legal_moves(position: &Position, check_info: &movegen::CheckInfo) -> Vec<Move> {
        let mut generated = MoveList::new();
        movegen::generate(position, &mut generated);
        generated
            .as_slice()
            .iter()
            .copied()
            .filter(|&m| movegen::is_legal(position, check_info, m))
            .collect()
    }

    /// The draws a node below the root is scored by before it searches: the fifty-move draw
    /// unless the side to move is checkmated, then insufficient material.
    ///
    /// Repetition is left out. The reference memoizes quiescence by position, which a
    /// path-dependent draw would break, and at the depth it runs a repetition can't arise. A
    /// twofold strictly after the root needs four reversible plies from ply 2 on, which out of
    /// check quiescence never plays (it plays only captures and promotions), so only a chain
    /// of four quiet evasions, each giving check, could produce one.
    fn draw_rules(position: &Position, ply: usize, legal: &[Move], in_check: bool) -> Option<i32> {
        if ply == 0 {
            return None;
        }
        if position.halfmove_clock() >= 100 {
            return Some(if in_check && legal.is_empty() {
                -MATE + i32::try_from(ply).unwrap()
            } else {
                draw_score(ply)
            });
        }
        draw::insufficient_material(position).then(|| draw_score(ply))
    }

    /// Plain full-width negamax: no window, no table, a fresh refresh at every leaf, and the
    /// full generator everywhere. It follows the engine's node semantics exactly: below the
    /// root, [`draw_rules`]; [`reference_qsearch`]
    /// at depth 0; mate and stalemate at interior nodes.
    fn minimax(position: &mut Position, depth: i32, ply: usize, memo: &mut QsearchMemo) -> i32 {
        if depth == 0 {
            return reference_qsearch(position, ply, memo);
        }
        let check_info = movegen::CheckInfo::new(position);
        let legal = legal_moves(position, &check_info);
        let mated = -MATE + i32::try_from(ply).unwrap();
        if let Some(score) = draw_rules(position, ply, &legal, check_info.in_check()) {
            return score;
        }
        let mut best = None;
        for m in legal {
            let undo = movegen::make_move(position, m);
            let score = -minimax(position, depth - 1, ply + 1, memo);
            movegen::unmake_move(position, m, undo);
            best = best.max(Some(score));
        }
        best.unwrap_or_else(|| {
            if check_info.in_check() {
                mated
            } else {
                draw_score(ply)
            }
        })
    }

    /// [`reference_qsearch`]'s values by position key, ply and halfmove clock: everything its
    /// value depends on, mate distance and the fifty-move rule included.
    type QsearchMemo = std::collections::HashMap<(u64, usize, u16), i32>;

    /// Full-width quiescence over D-20's move set: no window, no table, no delta pruning. Out
    /// of check, the stand-pat or the best capture or queen promotion with SEE ≥ 0; in check,
    /// the best evasion, or mate. Without delta pruning this is a function of the position
    /// alone, which the engine's windowed quiescence must reproduce.
    fn reference_qsearch(position: &mut Position, ply: usize, memo: &mut QsearchMemo) -> i32 {
        let memo_key = (position.key().bits(), ply, position.halfmove_clock());
        if let Some(&score) = memo.get(&memo_key) {
            return score;
        }
        let score = reference_qsearch_uncached(position, ply, memo);
        memo.insert(memo_key, score);
        score
    }

    /// [`reference_qsearch`]'s body.
    fn reference_qsearch_uncached(
        position: &mut Position,
        ply: usize,
        memo: &mut QsearchMemo,
    ) -> i32 {
        let check_info = movegen::CheckInfo::new(position);
        let legal = legal_moves(position, &check_info);
        if let Some(score) = draw_rules(position, ply, &legal, check_info.in_check()) {
            return score;
        }
        if ply >= MAX_PLY - 1 {
            return static_eval(position, &NET);
        }
        let mut best = if check_info.in_check() {
            -MATE + i32::try_from(ply).unwrap()
        } else {
            static_eval(position, &NET)
        };
        for m in legal {
            let tactical = match m.promotion() {
                Some(kind) => kind == crate::board::PieceKind::Queen,
                None => m.is_capture(),
            };
            if !check_info.in_check() && (!tactical || movegen::see(position, m) < 0) {
                continue;
            }
            let undo = movegen::make_move(position, m);
            let score = -reference_qsearch(position, ply + 1, memo);
            movegen::unmake_move(position, m, undo);
            best = best.max(score);
        }
        best
    }

    #[test]
    fn the_root_score_is_the_minimax_value() {
        // With delta pruning off, quiescence's value depends only on the position, so PVS,
        // aspiration and the table's cutoffs together must give exactly the full-width score.
        // Null-move pruning, reverse futility, late move reductions, late move pruning,
        // futility, internal iterative reductions and singular extensions are off too: they can
        // change the value, by design.
        // Quiescence also cuts on deeper main-search entries, but at depth 2 a main-search node
        // (ply 1) and a quiescence node share a key only through a line of quiet evasions back
        // to it, which would show here as a mismatch. Depth 2 keeps the reference, a fresh
        // refresh at every node, fast in a debug build.
        const DEPTH: u32 = 2;
        let fens = [
            crate::bench::POSITIONS[0],
            crate::bench::POSITIONS[17],
            crate::bench::POSITIONS[33],
            // Castling both ways, en passant, and promotions with and without capture.
            "r3k2r/1P6/8/3pP3/8/8/8/R3K2R w KQkq d6 0 1",
        ];
        for fen in fens {
            let mut root = fen::parse(fen).unwrap();
            let mut td = ThreadData::new();
            td.delta_pruning = false;
            td.null_move_pruning = false;
            td.reverse_futility_pruning = false;
            td.late_move_reductions = false;
            td.cut_node_reductions = false;
            td.late_move_pruning = false;
            td.futility_pruning = false;
            td.internal_iterative_reductions = false;
            td.singular_extensions = false;
            let run = run_with(&root, &to_depth(DEPTH), &Signals::new(), td);
            assert_eq!(run.depths, vec![1, 2], "{fen}");
            let expected = minimax(
                &mut root,
                i32::try_from(DEPTH).unwrap(),
                0,
                &mut QsearchMemo::new(),
            );
            assert_eq!(run.scores.last(), Some(&expected), "{fen}");
        }
    }

    #[test]
    fn mates_are_found_at_their_distance() {
        // (fen, depth, score, best move if it is unique)
        let cases = [
            // The mate lands on the hundredth halfmove, and still beats the draw (FIDE 9.3).
            (
                "6k1/5ppp/8/8/8/8/8/R5K1 w - - 99 80",
                2,
                MATE - 1,
                Some("a1a8"),
            ),
            (
                "6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1",
                2,
                MATE - 1,
                Some("a1a8"),
            ),
            // A rook roller: 1. Ra7 Kg8 2. Rb8#, or the mirror. No mate in one. Reverse
            // futility can cut White's depth-2 node after 1. Ra7 Kg8 on its static eval before
            // 2. Rb8# is seen, so the depth that first finds the mate depends on the net: 4 for
            // v1a-30, 6 for v1d-40, 3 to 5 for the other N1.8/N2 candidates. Depth 8 leaves
            // two plies for the next net.
            ("7k/8/8/8/8/8/R7/1R4K1 w - - 0 1", 8, MATE - 3, None),
            // Black's only move walks into Rb8#.
            (
                "7k/R7/8/8/8/8/8/1R4K1 b - - 0 1",
                3,
                -(MATE - 2),
                Some("h8g8"),
            ),
        ];
        for (fen, depth, score, best) in cases {
            let run = run_from(&fen::parse(fen).unwrap(), &to_depth(depth), &Signals::new());
            assert_eq!(run.scores.last(), Some(&score), "{fen}");
            if let Some(best) = best {
                assert_eq!(run.result.best, best.parse().unwrap(), "{fen}");
            }
        }
    }

    /// A search of `root` with the tables open.
    fn search_with_tables(
        root: &Position,
        limits: &Limits,
        tables: &syzygy::Syzygy,
    ) -> (SearchResult, u64) {
        let tt = TranspositionTable::new(1);
        let signals = Signals::new();
        let shared = Shared {
            signals: &signals,
            tt: &tt,
            net: &NET,
            syzygy: Some(tables),
        };
        let mut td = ThreadData::new();
        let mut tbhits = 0;
        let result = search(root, &[], limits, shared, &mut td, |r| tbhits = r.tbhits);
        (result, tbhits)
    }

    /// From a tablebase win, the root's DTZ move converts: the engine mates within the fifty
    /// moves against the tables' own best defence, every move of both sides from the tables.
    #[test]
    fn a_tablebase_win_converts_to_mate() {
        let Some(open) = syzygy::tests::tables() else {
            eprintln!("VOYAGER_SYZYGY unset: skipped");
            return;
        };
        // KBNvK: the hardest of the basic mates, up to 33 moves with best play.
        let mut position = fen::parse("8/8/8/4k3/8/8/8/2B1KN2 w - - 0 1").unwrap();
        for ply in 0..200 {
            if root_moves(&position, &[]).is_empty() {
                assert!(
                    movegen::CheckInfo::new(&position).in_check(),
                    "stalemate at ply {ply}"
                );
                assert_eq!(
                    position.side_to_move(),
                    Color::Black,
                    "the wrong side was mated"
                );
                return;
            }
            assert!(
                position.halfmove_clock() < 100,
                "the fifty-move rule at ply {ply}"
            );
            let (result, tbhits) = search_with_tables(&position, &to_depth(4), &open.tables);
            assert_eq!(tbhits, 1, "ply {ply}: not a tablebase root move");
            // The game only moves forward, so the undo token is never needed.
            let _undo = movegen::make_move(&mut position, result.best);
        }
        panic!("no mate in 200 plies");
    }

    /// Below a root the tables don't cover, captures into covered positions are probed.
    #[test]
    fn a_search_probes_the_positions_its_captures_reach() {
        let Some(open) = syzygy::tests::tables() else {
            eprintln!("VOYAGER_SYZYGY unset: skipped");
            return;
        };
        // Six pieces: any capture leaves five, which the tables cover.
        let root = fen::parse("8/8/4k3/8/2R2P2/8/3PK3/6r1 w - - 0 1").unwrap();
        let (result, tbhits) = search_with_tables(&root, &to_depth(8), &open.tables);
        assert!(tbhits > 0);
        assert!(root_moves(&root, &[]).as_slice().contains(&result.best));
    }

    #[test]
    fn a_drawn_kpk_ending_is_a_draw_and_a_won_one_still_promotes() {
        // The opposition, White to move: every reply is a bitbase draw, so the root is 0.
        let drawn = run_from(
            &fen::parse("8/4k3/8/4K3/4P3/8/8/8 w - - 0 1").unwrap(),
            &to_depth(8),
            &Signals::new(),
        );
        assert_eq!(drawn.scores.last(), Some(&draw_score(0)));
        // Black to move in the same position loses: wins are searched, not cut. Below about
        // depth 10 the promotion is out of sight and the score is the net's view of the pawn
        // (-44 to -317 across the N1.8/N2 nets); from depth 12 every one is below -450.
        let lost = run_from(
            &fen::parse("8/4k3/8/4K3/4P3/8/8/8 b - - 0 1").unwrap(),
            &to_depth(12),
            &Signals::new(),
        );
        assert!(lost.scores.last().is_some_and(|&score| score < -100));
        // A won ending still promotes: no win is scored above the queen it makes.
        let promoting = run_from(
            &fen::parse("8/4P3/8/8/8/k7/8/K7 w - - 0 1").unwrap(),
            &to_depth(6),
            &Signals::new(),
        );
        assert_eq!(promoting.result.best, "e7e8q".parse().unwrap());
    }

    #[test]
    fn mate_distance_pruning_keeps_the_score_and_shrinks_the_tree() {
        // (fen, depth): mates the search finds well inside its depth, so the rest of the
        // tree is searched under a window MDP can close, and one where no mate is in reach.
        let cases = [
            ("7k/8/8/8/8/8/R7/1R4K1 w - - 0 1", 6),
            ("7k/R7/8/8/8/8/8/1R4K1 b - - 0 1", 5),
            ("6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1", 5),
            ("8/7K/8/8/8/8/R7/7k w - - 0 1", 6),
            (crate::bench::POSITIONS[0], 4),
        ];
        let mut shrank = false;
        for (fen, depth) in cases {
            let root = fen::parse(fen).unwrap();
            let search = |pruning| {
                let mut td = ThreadData::new();
                td.mate_distance_pruning = pruning;
                run_with(&root, &to_depth(depth), &Signals::new(), td)
            };
            let (with, without) = (search(true), search(false));
            assert_eq!(with.scores, without.scores, "{fen}");
            assert_eq!(with.result.best, without.result.best, "{fen}");
            assert!(with.nodes <= without.nodes, "{fen}");
            shrank |= with.nodes < without.nodes;
        }
        assert!(shrank, "mate-distance pruning cut nothing");
    }

    /// Searches `root` to `depth` with null-move pruning on or off.
    fn with_null_move(root: &Position, depth: u32, pruning: bool) -> Run {
        let mut td = ThreadData::new();
        td.null_move_pruning = pruning;
        run_with(root, &to_depth(depth), &Signals::new(), td)
    }

    #[test]
    fn null_move_pruning_shrinks_the_tree() {
        for fen in [
            crate::bench::POSITIONS[0],
            crate::bench::POSITIONS[5],
            crate::bench::POSITIONS[17],
        ] {
            let root = fen::parse(fen).unwrap();
            let (with, without) = (
                with_null_move(&root, 5, true),
                with_null_move(&root, 5, false),
            );
            assert!(
                with.nodes < without.nodes,
                "{fen}: {} vs {}",
                with.nodes,
                without.nodes
            );
        }
    }

    /// Nodes searched to `depth` over three bench positions (an opening, a middlegame and an
    /// endgame), with one selectivity switch set to `on` by `switch`. The tests that say a
    /// technique shrinks the tree compare these totals. On a single small tree a technique can
    /// add nodes by changing the move ordering, and which positions it does that on depends on
    /// the net.
    fn shrink_nodes(depth: u32, on: bool, switch: fn(&mut ThreadData, bool)) -> u64 {
        [
            crate::bench::POSITIONS[0],
            crate::bench::POSITIONS[5],
            crate::bench::POSITIONS[17],
        ]
        .iter()
        .map(|fen| {
            let mut td = ThreadData::new();
            switch(&mut td, on);
            run_with(
                &fen::parse(fen).unwrap(),
                &to_depth(depth),
                &Signals::new(),
                td,
            )
            .nodes
        })
        .sum()
    }

    #[test]
    fn reverse_futility_pruning_shrinks_the_tree() {
        let switch = |td: &mut ThreadData, on| td.reverse_futility_pruning = on;
        let (with, without) = (
            shrink_nodes(5, true, switch),
            shrink_nodes(5, false, switch),
        );
        assert!(with < without, "{with} vs {without}");
    }

    #[test]
    fn late_move_reductions_shrink_the_tree() {
        let switch = |td: &mut ThreadData, on| td.late_move_reductions = on;
        let (with, without) = (
            shrink_nodes(7, true, switch),
            shrink_nodes(7, false, switch),
        );
        assert!(with < without, "{with} vs {without}");
    }

    #[test]
    fn cut_node_reductions_shrink_the_tree() {
        let switch = |td: &mut ThreadData, on| td.cut_node_reductions = on;
        let (with, without) = (
            shrink_nodes(7, true, switch),
            shrink_nodes(7, false, switch),
        );
        assert!(with < without, "{with} vs {without}");
    }

    #[test]
    fn late_move_pruning_shrinks_the_tree() {
        let switch = |td: &mut ThreadData, on| td.late_move_pruning = on;
        let (with, without) = (
            shrink_nodes(7, true, switch),
            shrink_nodes(7, false, switch),
        );
        assert!(with < without, "{with} vs {without}");
    }

    #[test]
    fn futility_pruning_shrinks_the_tree() {
        let switch = |td: &mut ThreadData, on| td.futility_pruning = on;
        let (with, without) = (
            shrink_nodes(5, true, switch),
            shrink_nodes(5, false, switch),
        );
        assert!(with < without, "{with} vs {without}");
    }

    #[test]
    fn the_zugzwang_guard_never_passes_with_only_pawns() {
        // Kings and pawns on both sides: neither side may ever pass, so the search is the
        // same move for move.
        for fen in [
            "7k/5K2/5P1p/3p4/6P1/3p4/8/8 w - - 0 1",
            "8/8/8/4k3/8/3PK3/8/8 w - - 0 1",
            "8/5pk1/6p1/8/8/6P1/5PK1/8 b - - 0 1",
        ] {
            let root = fen::parse(fen).unwrap();
            let (with, without) = (
                with_null_move(&root, 7, true),
                with_null_move(&root, 7, false),
            );
            assert_eq!(with.nodes, without.nodes, "{fen}");
            assert_eq!(with.scores, without.scores, "{fen}");
            assert_eq!(with.result.best, without.result.best, "{fen}");
        }
    }

    /// The position after playing `tokens` from `fen`, and the keys of every position before
    /// it: what `control::Game` hands the search.
    fn played(fen: &str, tokens: &[&str]) -> (Position, Vec<Key>) {
        let mut position = fen::parse(fen).unwrap();
        let mut keys = Vec::new();
        for token in tokens {
            let m = crate::uci::resolve(&position, token.parse().unwrap()).unwrap();
            keys.push(position.key());
            let _undo = movegen::make_move(&mut position, m);
        }
        (position, keys)
    }

    #[test]
    fn a_move_that_completes_a_threefold_with_the_game_is_a_draw() {
        // White, a queen down, shuffles a knight while Black shuffles the king.
        const FEN: &str = "3qk3/8/8/8/8/8/8/1N4K1 w - - 0 1";
        let shuffle = ["b1c3", "e8e7", "c3b1", "e7e8"];
        let tokens = |plies| {
            shuffle
                .iter()
                .copied()
                .cycle()
                .take(plies)
                .collect::<Vec<_>>()
        };
        let draw = draw_score(0);

        // After ten plies, Nb1 reaches a position the game has seen twice: threefold.
        let (root, history) = played(FEN, &tokens(10));
        let run = run_after(
            &root,
            &history,
            &to_depth(4),
            &Signals::new(),
            ThreadData::new(),
        );
        assert_eq!(run.scores.last(), Some(&draw));
        assert_eq!(run.result.best, "c3b1".parse().unwrap());

        // After six it has been seen once: not yet a draw, and Black won't repeat either.
        let (root, history) = played(FEN, &tokens(6));
        let run = run_after(
            &root,
            &history,
            &to_depth(4),
            &Signals::new(),
            ThreadData::new(),
        );
        assert!(
            run.scores.last().unwrap() < &(draw - 300),
            "{:?}",
            run.scores
        );

        // Without the game, the same root is just lost.
        let run = run_from(&root, &to_depth(4), &Signals::new());
        assert!(
            run.scores.last().unwrap() < &(draw - 300),
            "{:?}",
            run.scores
        );
    }

    #[test]
    fn a_perpetual_check_inside_the_search_is_a_draw() {
        // A queen and a rook down, White checks forever: Qe8+ Kh7 Qh5+ Kg8 Qe8+. The second
        // Qe8+ is a twofold strictly after the root. With the halfmove clock at 90 and no
        // history behind it, the scan clamps to the keys on the stack and still finds it.
        // Selectivity is off: this tests repetition inside the search, and every pruning
        // change moved the depth at which the pruned search reaches the twofold (6, then 7, 9
        // and 10 across S2–S4).
        for clock in [0, 90] {
            let fen = format!("6k1/6p1/8/8/8/5K2/r7/q3Q3 w - - {clock} 60");
            let mut td = ThreadData::new();
            td.delta_pruning = false;
            td.null_move_pruning = false;
            td.reverse_futility_pruning = false;
            td.late_move_reductions = false;
            td.cut_node_reductions = false;
            td.late_move_pruning = false;
            td.futility_pruning = false;
            td.internal_iterative_reductions = false;
            td.singular_extensions = false;
            let run = run_with(
                &fen::parse(&fen).unwrap(),
                &to_depth(6),
                &Signals::new(),
                td,
            );
            assert_eq!(run.scores.last(), Some(&draw_score(0)), "{fen}");
            assert_eq!(run.result.best, "e1e8".parse().unwrap(), "{fen}");
        }
    }

    #[test]
    fn a_fixed_depth_search_reports_every_iteration_and_a_legal_principal_variation() {
        let run = run(&to_depth(4), &Signals::new());
        assert_eq!(run.depths, vec![1, 2, 3, 4]);
        let pv = run.pvs.last().unwrap();
        assert_eq!(run.result.best, pv[0]);
        assert_eq!(run.result.ponder, pv.get(1).copied());
        // Every move of the line resolves in turn.
        let mut position = Position::startpos();
        for &m in pv {
            assert_eq!(crate::uci::resolve(&position, m), Some(m), "{pv:?}");
            let _undo = movegen::make_move(&mut position, m);
        }
    }

    #[test]
    fn a_fixed_depth_search_is_deterministic() {
        // INVARIANT 33: polling ends a search earlier, never changes what a fixed depth visits.
        let first = run(&to_depth(5), &Signals::new());
        let second = run(&to_depth(5), &Signals::new());
        assert_eq!(first.nodes, second.nodes);
        assert_eq!(first.pvs, second.pvs);
        assert_eq!(first.scores, second.scores);
        assert_eq!(first.result, second.result);
    }

    #[test]
    fn a_node_limit_ends_the_search_with_a_root_move() {
        let root_moves = root_moves(&Position::startpos(), &[]);
        for limit in [1, 500, 5_000] {
            let limits = Limits {
                nodes: Some(limit),
                ..Limits::default()
            };
            let run = run(&limits, &Signals::new());
            // The first iteration always finishes, and is always reported.
            assert_eq!(run.depths.first(), Some(&1), "{limit}");
            assert!(root_moves.as_slice().contains(&run.result.best), "{limit}");
            // An aborted iteration stops within one node of the limit.
            assert!(run.depths.len() == 1 || run.nodes <= limit, "{limit}");
        }
    }

    #[test]
    fn a_root_without_moves_answers_none_and_reports_mate_or_a_draw() {
        let cases = [
            ("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1", draw_score(0)),
            ("R5k1/5ppp/8/8/8/8/8/6K1 b - - 0 1", -MATE),
        ];
        for (fen, score) in cases {
            let run = run_from(&fen::parse(fen).unwrap(), &to_depth(3), &Signals::new());
            assert_eq!(run.result.best, Move::NONE, "{fen}");
            assert_eq!((run.depths, run.scores), (vec![0], vec![score]), "{fen}");
        }
    }

    #[test]
    fn searchmoves_that_exclude_every_move_report_the_static_eval() {
        let start = Position::startpos();
        let limits = Limits {
            searchmoves: vec!["a1a2".parse().unwrap()],
            ..to_depth(3)
        };
        let run = run_from(&start, &limits, &Signals::new());
        assert_eq!(run.result.best, Move::NONE);
        assert_eq!(run.scores, vec![static_eval(&start, &NET)]);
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
        let mated = fen::parse("R5k1/5ppp/8/8/8/8/8/6K1 b - - 0 1").unwrap();
        assert!(root_moves(&mated, &[]).is_empty());
    }

    #[test]
    fn the_root_is_ordered_best_move_first_then_by_nodes() {
        // The moves with nodes under them, the best move, and the places the first moves came from.
        type Case<'a> = (&'a [(usize, u64)], usize, &'a [usize]);
        let before = root_moves(&Position::startpos(), &[]).as_slice().to_vec();
        let cases: [Case<'_>; 4] = [
            // Equal counts keep their order.
            (&[], 5, &[5, 0, 1, 2, 3, 4, 6, 7]),
            (&[], 0, &[0, 1, 2, 3]),
            // The most nodes first, and the best move before them whatever its count.
            (&[(5, 10), (3, 70), (9, 900)], 5, &[5, 9, 3, 0, 1, 2, 4, 6]),
            (&[(7, 40), (2, 40), (0, 1)], 4, &[4, 2, 7, 0, 1, 3]),
        ];
        for (counts, best, expected) in cases {
            let mut nodes = [0; MoveList::CAPACITY];
            for &(i, count) in counts {
                nodes[i] = count;
            }
            let mut moves = root_moves(&Position::startpos(), &[]);
            order_root(&mut moves, &nodes, before[best]);
            let expected: Vec<Move> = expected.iter().map(|&i| before[i]).collect();
            assert_eq!(moves.len(), before.len());
            assert_eq!(&moves.as_slice()[..expected.len()], expected.as_slice());
        }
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
            let run = handle.join().unwrap();
            assert!(crate::uci::resolve(&Position::startpos(), run.result.best).is_some());
        });
    }

    #[test]
    fn a_ponder_search_waits_for_ponderhit() {
        let signals = Signals::new();
        signals.reset(true);
        // After the ponderhit the search has its own movetime to spend, counted from then.
        let limits = Limits {
            ponder: true,
            move_time: Some(Duration::from_millis(30)),
            ..Limits::default()
        };
        std::thread::scope(|scope| {
            let handle = scope.spawn(|| run(&limits, &signals));
            std::thread::sleep(Duration::from_millis(60));
            assert!(!handle.is_finished(), "returned before ponderhit");
            signals.ponder_hit();
            handle.join().unwrap();
        });
    }
}
