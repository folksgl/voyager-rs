//! The search core: fail-soft principal variation search (D-16, D-17) under an aspiration
//! window at the root, one iteration at a time (D-18).
//!
//! [`Searcher`] is one search's working state. It holds the thread's own copy of the position,
//! made and unmade in place, the shared table and flags, and the clock. The iterative-deepening
//! loop in [`super::search`] drives it one [`Searcher::iterate`] at a time.
//!
//! Not here yet, each with its own item: quiescence (S4.6, so a leaf returns the static
//! evaluation), ordering beyond the table move (S4.2, S4.7), repetition (S4.8) and every kind
//! of pruning (stage 6).

use std::time::Instant;

use super::{Limits, MAX_PLY, Shared, ThreadData, TimeManager, draw_score, due_to_poll};
use crate::board::Position;
use crate::eval::{
    self,
    score::{INFINITE, MATE, MATE_IN_MAX_PLY},
};
use crate::movegen::{self, CheckInfo, Move, MoveList};
use crate::search::tt::Bound;

/// The initial aspiration half-width at the root, in centipawns (CONSTANTS, D-17). It doubles
/// on each failure.
const ASPIRATION_WINDOW: i32 = 25;

/// The halfmove clock at which the fifty-move rule draws (D-3).
const FIFTY_MOVE_PLIES: u16 = 100;

/// How one iteration ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Iteration {
    /// It finished, with this root score. The principal variation is in the PV table's root
    /// row.
    Complete(i32),
    /// It was aborted. Only its root best move survives (D-31): see [`Searcher::root_best`].
    Aborted,
}

/// One search's working state.
pub(super) struct Searcher<'a> {
    /// The thread's own position, made and unmade in place (D-24).
    pos: Position,
    shared: Shared<'a>,
    td: &'a mut ThreadData,
    limits: &'a Limits,
    /// The clock, owned so that a `ponderhit` seen mid-iteration can restart it.
    clock: TimeManager,
    /// Whether the search is still pondering, as last seen.
    pondering: bool,
    /// False during the first iteration, which must finish.
    abort_allowed: bool,
    /// Set once the current iteration is abandoned. Every score computed after it is garbage.
    aborted: bool,
    /// The current iteration's best root move and the reply after it, set whenever a root move
    /// raises alpha with a genuine score. It survives the aspiration re-searches.
    root_best: Option<(Move, Option<Move>)>,
}

impl<'a> Searcher<'a> {
    /// A searcher over `root`, with its clock starting now. Refreshes the root's accumulators.
    pub(super) fn new(
        root: &Position,
        limits: &'a Limits,
        shared: Shared<'a>,
        td: &'a mut ThreadData,
    ) -> Self {
        // The flag is read before the clock starts, so a `ponderhit` landing in between is
        // still seen as one, and restarts the clock.
        let pondering = shared.signals.is_pondering();
        let clock = TimeManager::new(limits, Instant::now());
        td.accumulators[0].refresh(shared.net, root);
        Self {
            pos: root.clone(),
            shared,
            td,
            limits,
            clock,
            pondering,
            abort_allowed: false,
            aborted: false,
            root_best: None,
        }
    }

    /// The thread's state: the PV table and the counters.
    pub(super) fn td(&self) -> &ThreadData {
        self.td
    }

    /// The clock.
    pub(super) const fn clock(&self) -> &TimeManager {
        &self.clock
    }

    /// Whether the search is still pondering. Notices a `ponderhit` first, and starts the clock
    /// at it, not at the `go` (D-37).
    pub(super) fn pondering(&mut self) -> bool {
        if self.pondering && !self.shared.signals.is_pondering() {
            self.pondering = false;
            self.clock.restart(Instant::now());
        }
        self.pondering
    }

    /// The best root move the current iteration has proved so far, and the reply after it.
    pub(super) const fn root_best(&self) -> Option<(Move, Option<Move>)> {
        self.root_best
    }

    /// Searches `root_moves` to `depth`. `previous` is the last completed iteration's score,
    /// which centres the aspiration window.
    pub(super) fn iterate(
        &mut self,
        depth: u32,
        root_moves: &MoveList,
        previous: Option<i32>,
    ) -> Iteration {
        self.abort_allowed = depth > 1;
        self.aborted = false;
        self.root_best = None;
        let depth = i32::try_from(depth).unwrap_or(i32::MAX);

        let mut delta = ASPIRATION_WINDOW;
        let (mut alpha, mut beta) = match previous {
            Some(p) if depth >= 2 && p.abs() < MATE_IN_MAX_PLY => {
                ((p - delta).max(-INFINITE), (p + delta).min(INFINITE))
            }
            _ => (-INFINITE, INFINITE),
        };
        loop {
            let score = self.root(depth, root_moves, alpha, beta);
            if self.aborted {
                return Iteration::Aborted;
            }
            // Fail-soft: re-centre on the score the failed search actually found (D-17).
            if score <= alpha && alpha > -INFINITE {
                // Every root move is now at or below alpha, so a move an earlier pass proved
                // is no longer proved.
                self.root_best = None;
                alpha = (score - delta).max(-INFINITE);
            } else if score >= beta && beta < INFINITE {
                beta = (score + delta).min(INFINITE);
            } else {
                return Iteration::Complete(score);
            }
            delta = delta.saturating_mul(2);
        }
    }

    /// The root node: `root_moves` in order, under the window `(alpha, beta)`. There is no
    /// table probe or store here: the root move list is the root's own ordering (D-18).
    fn root(&mut self, depth: i32, root_moves: &MoveList, mut alpha: i32, beta: i32) -> i32 {
        self.td.pv.clear_ply(0);
        let mut best_score = -INFINITE;
        for (i, &m) in root_moves.as_slice().iter().enumerate() {
            let score = self.search_move(m, 0, depth, alpha, beta, i == 0);
            if self.aborted {
                return 0;
            }
            if score > best_score {
                best_score = score;
                if score > alpha {
                    self.td.pv.update(0, m);
                    self.root_best = Some((m, self.td.pv.line(0).get(1).copied()));
                    if score >= beta {
                        break;
                    }
                    alpha = score;
                }
            }
        }
        best_score
    }

    /// Plays the legal move `m` at `ply`, searches it to `depth - 1`, and unplays it. The
    /// first move gets the full window; the rest get a null-window scout and a full re-search
    /// if the scout lands inside the window (PVS, D-17). The score is garbage once
    /// [`Self::aborted`] is set.
    fn search_move(
        &mut self,
        m: Move,
        ply: usize,
        depth: i32,
        alpha: i32,
        beta: i32,
        first: bool,
    ) -> i32 {
        let delta = eval::delta(&self.pos, m);
        let undo = movegen::make_move(&mut self.pos, m);
        let (parent, child) = self.td.accumulators.split_at_mut(ply + 1);
        child[0].update_from(&parent[ply], self.shared.net, &self.pos, &delta);
        // INVARIANT 10: only moves that passed `is_legal` are counted.
        self.td.nodes += 1;

        let score = if first {
            -self.negamax(ply + 1, depth - 1, -beta, -alpha)
        } else {
            let scout = -self.negamax(ply + 1, depth - 1, -alpha - 1, -alpha);
            if !self.aborted && scout > alpha && scout < beta {
                -self.negamax(ply + 1, depth - 1, -beta, -alpha)
            } else {
                scout
            }
        };

        movegen::unmake_move(&mut self.pos, m, undo);
        score
    }

    /// The fail-soft value of the position at `ply`, searched to `depth` under the window
    /// `(alpha, beta)`.
    fn negamax(&mut self, ply: usize, depth: i32, mut alpha: i32, beta: i32) -> i32 {
        self.td.pv.clear_ply(ply);
        self.td.seldepth = self.td.seldepth.max(u32::try_from(ply).unwrap_or(u32::MAX));
        if self.should_abort() {
            return 0;
        }
        if self.pos.halfmove_clock() >= FIFTY_MOVE_PLIES {
            return fifty_move_score(&self.pos, ply);
        }
        if depth <= 0 || ply >= MAX_PLY - 1 {
            // S4.6 replaces this return with quiescence.
            return eval::evaluate(self.shared.net, &self.pos, &self.td.accumulators[ply]);
        }

        let pv_node = beta - alpha > 1;
        let key = self.pos.key();
        let mut tt_move = None;
        if let Some(hit) = self.shared.tt.probe(key, ply) {
            let cuts = match hit.bound {
                Bound::Exact => true,
                Bound::Lower => hit.score >= beta,
                Bound::Upper => hit.score <= alpha,
            };
            if !pv_node && hit.depth >= depth && cuts {
                return hit.score;
            }
            tt_move = hit.best_move(&self.pos);
        }

        let check_info = CheckInfo::new(&self.pos);
        let mut moves = MoveList::new();
        if check_info.in_check() {
            movegen::evasions(&self.pos, &check_info, &mut moves);
        } else {
            movegen::generate(&self.pos, &mut moves);
        }

        let alpha_orig = alpha;
        let mut best_score = -INFINITE;
        let mut best_move = Move::NONE;
        let mut legal = 0;
        // The table move first, already shown pseudo-legal (INVARIANT 15), then generation
        // order. Ordering proper is S4.7's.
        let rest = moves
            .as_slice()
            .iter()
            .copied()
            .filter(|&m| Some(m) != tt_move);
        for m in tt_move.into_iter().chain(rest) {
            if !movegen::is_legal(&self.pos, &check_info, m) {
                continue;
            }
            let score = self.search_move(m, ply, depth, alpha, beta, legal == 0);
            legal += 1;
            if self.aborted {
                return 0;
            }
            if score > best_score {
                best_score = score;
                if score > alpha {
                    best_move = m;
                    self.td.pv.update(ply, m);
                    if score >= beta {
                        break;
                    }
                    alpha = score;
                }
            }
        }

        if legal == 0 {
            return if check_info.in_check() {
                mated(ply)
            } else {
                draw_score(ply)
            };
        }

        // INVARIANT 29: a score from an abandoned subtree is not a bound on anything. The loop
        // has already returned on abort, so this is the check made visible at the store site.
        if self.aborted {
            return 0;
        }
        // INVARIANT 13: the table derives the bound from the original window.
        self.shared.tt.store(
            key, ply, best_move, best_score, None, depth, alpha_orig, beta,
        );
        best_score
    }

    /// Whether the current iteration must be abandoned. Called at every node, after the node
    /// count went up. The node limit is checked every node; the stop flag and the hard time
    /// limit every [`super::POLL_INTERVAL`] nodes (D-37). None of it changes what a
    /// fixed-depth search visits, only where it ends (INVARIANT 33).
    fn should_abort(&mut self) -> bool {
        if self.aborted {
            return true;
        }
        let nodes = self.td.nodes;
        let mut abort = self.limits.nodes.is_some_and(|n| nodes >= n);
        if due_to_poll(nodes) {
            let pondering = self.pondering();
            abort |= self.shared.signals.is_stopped() || (!pondering && self.clock.hard_expired());
        }
        self.aborted = abort && self.abort_allowed;
        self.aborted
    }
}

/// The score of being checkmated `ply` plies from the root.
fn mated(ply: usize) -> i32 {
    -MATE + i32::try_from(ply).unwrap_or(eval::score::MAX_PLY)
}

/// The score of a position whose halfmove clock has reached a hundred: a draw, unless the move
/// that got there was checkmate, which takes precedence (FIDE 9.3). Only a side in check can be
/// mated, so only then is a legal evasion looked for.
fn fifty_move_score(position: &Position, ply: usize) -> i32 {
    let check_info = CheckInfo::new(position);
    if check_info.in_check() {
        let mut evasions = MoveList::new();
        movegen::evasions(position, &check_info, &mut evasions);
        let escapes = evasions
            .as_slice()
            .iter()
            .any(|&m| movegen::is_legal(position, &check_info, m));
        if !escapes {
            return mated(ply);
        }
    }
    draw_score(ply)
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use super::*;
    use crate::eval::Network;
    use crate::notation::fen;
    use crate::search::{Signals, TranspositionTable};

    static NET: LazyLock<Network> = LazyLock::new(|| eval::net::load().unwrap());

    /// The value `negamax` gives `fen` at `depth`, as an interior node at ply 1.
    fn value(fen: &str, depth: i32) -> i32 {
        let position = fen::parse(fen).unwrap();
        let (signals, tt, limits) = (
            Signals::new(),
            TranspositionTable::new(1),
            Limits::default(),
        );
        let shared = Shared {
            signals: &signals,
            tt: &tt,
            net: &NET,
        };
        let mut td = ThreadData::new();
        td.accumulators[1].refresh(&NET, &position);
        let mut searcher = Searcher::new(&position, &limits, shared, &mut td);
        searcher.negamax(1, depth, -INFINITE, INFINITE)
    }

    #[test]
    fn terminal_nodes_score_mate_and_stalemate() {
        let cases = [
            // Checkmated at ply 1: mated one ply from the root.
            ("R5k1/5ppp/8/8/8/8/8/6K1 b - - 0 1", -(MATE - 1)),
            // Stalemated: a draw, through `draw_score`.
            ("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1", draw_score(1)),
            // A rook up, but every move reaches the hundredth halfmove.
            ("7k/8/8/8/8/8/8/R5K1 w - - 99 80", draw_score(2)),
            // Checkmate on the hundredth halfmove is still checkmate (FIDE 9.3).
            ("R5k1/5ppp/8/8/8/8/8/6K1 b - - 100 80", -(MATE - 1)),
            // In check on the hundredth halfmove, with an escape: a draw.
            ("R6k/5pp1/8/8/8/8/8/6K1 b - - 100 80", draw_score(1)),
        ];
        for (fen, expected) in cases {
            assert_eq!(value(fen, 2), expected, "{fen}");
        }
    }
}
