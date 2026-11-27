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
//! - [`TimeManager`], [`Signals`], [`ThreadData`] (the PV table and the NNUE accumulator
//!   stack) and [`draw_score`]
//! - the [`TranspositionTable`] (D-19)
//!
//! Still to come, each with its own item: move ordering (S4.7) and repetition (S4.8).

mod draw;
mod limits;
mod negamax;
mod signals;
mod thread_data;
mod time;
mod tt;

use std::time::Duration;

pub use draw::draw_score;
pub use limits::Limits;
pub use signals::{POLL_INTERVAL, Signals, due_to_poll};
pub use thread_data::ThreadData;
pub use time::TimeManager;
pub use tt::{Bound, TranspositionTable, TtHit};

use crate::board::{Key, Position};
use crate::eval::{self, Accumulators, Network, score};
use crate::movegen::{self, Move, MoveList};
use negamax::{Iteration, Searcher};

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
    // Repetition detection reads the game's keys once S4.8 lands.
    let _ = history;
    td.new_search();
    shared.tt.new_search();

    let mut root_moves = root_moves(root, &limits.searchmoves);
    let mut result = SearchResult {
        best: root_moves.as_slice().first().copied().unwrap_or(Move::NONE),
        ponder: None,
    };

    let mut searcher = Searcher::new(root, limits, shared, td);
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
        let td = searcher.td();
        let pv = td.pv.line(0);
        if let Some(&best) = pv.first() {
            result = SearchResult {
                best,
                ponder: pv.get(1).copied(),
            };
            promote(&mut root_moves, best);
        }
        report(&Report {
            depth,
            seldepth: td.seldepth,
            score,
            nodes: td.nodes,
            elapsed: searcher.clock().elapsed(),
            hashfull: shared.tt.hashfull(),
            pv,
        });
        reported = true;

        let out_of_nodes = limits.nodes.is_some_and(|n| searcher.td().nodes >= n);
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
            score: static_eval(root, shared.net),
            nodes: searcher.td().nodes,
            elapsed: searcher.clock().elapsed(),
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

/// Moves `best` to the front of `moves`, keeping the others in order: the next iteration
/// searches the last one's best move first (D-18).
fn promote(moves: &mut MoveList, best: Move) {
    if moves.as_slice().first() == Some(&best) {
        return;
    }
    let mut reordered = MoveList::new();
    reordered.push(best);
    for &m in moves.as_slice() {
        if m != best {
            reordered.push(m);
        }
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
    fn run_with(
        root: &Position,
        limits: &Limits,
        signals: &Signals,
        mut td: Box<ThreadData>,
    ) -> Run {
        let tt = TranspositionTable::new(1);
        let shared = Shared {
            signals,
            tt: &tt,
            net: &NET,
        };
        let (mut depths, mut scores, mut pvs) = (Vec::new(), Vec::new(), Vec::new());
        let result = search(root, &[], limits, shared, &mut td, |r| {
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

    /// Below the root, the fifty-move draw unless the side to move is checkmated.
    fn fifty_move_rule(
        position: &Position,
        ply: usize,
        legal: &[Move],
        in_check: bool,
    ) -> Option<i32> {
        (ply > 0 && position.halfmove_clock() >= 100).then(|| {
            if in_check && legal.is_empty() {
                -MATE + i32::try_from(ply).unwrap()
            } else {
                draw_score(ply)
            }
        })
    }

    /// Plain full-width negamax: no window, no table, a fresh refresh at every leaf, and the
    /// full generator everywhere. It follows the engine's node semantics exactly: below the
    /// root, the fifty-move draw unless the side to move is checkmated; [`reference_qsearch`]
    /// at depth 0; mate and stalemate at interior nodes.
    fn minimax(position: &mut Position, depth: i32, ply: usize, memo: &mut QsearchMemo) -> i32 {
        if depth == 0 {
            return reference_qsearch(position, ply, memo);
        }
        let check_info = movegen::CheckInfo::new(position);
        let legal = legal_moves(position, &check_info);
        let mated = -MATE + i32::try_from(ply).unwrap();
        if let Some(score) = fifty_move_rule(position, ply, &legal, check_info.in_check()) {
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
        if let Some(score) = fifty_move_rule(position, ply, &legal, check_info.in_check()) {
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
            // A rook roller: 1. Ra7 Kg8 2. Rb8#, or the mirror. No mate in one.
            ("7k/8/8/8/8/8/R7/1R4K1 w - - 0 1", 4, MATE - 3, None),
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
    fn a_root_without_moves_answers_none_and_reports_the_static_eval() {
        let stalemate = fen::parse("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap();
        let run = run_from(&stalemate, &to_depth(3), &Signals::new());
        assert_eq!(run.result.best, Move::NONE);
        assert_eq!(run.depths, vec![0]);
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
    fn promote_moves_the_best_move_first_and_keeps_the_rest_in_order() {
        let mut moves = root_moves(&Position::startpos(), &[]);
        let before = moves.as_slice().to_vec();
        promote(&mut moves, before[5]);
        let mut expected = vec![before[5]];
        expected.extend(before.iter().copied().filter(|&m| m != before[5]));
        assert_eq!(moves.as_slice(), expected.as_slice());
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
