//! The search core: fail-soft principal variation search (D-16, D-17) under an aspiration
//! window at the root, one iteration at a time (D-18).
//!
//! [`Searcher`] is one search's working state. It holds the thread's own copy of the position,
//! made and unmade in place, the shared table and flags, and the clock. The iterative-deepening
//! loop in [`super::search`] drives it one [`Searcher::iterate`] at a time.
//!
//! At the horizon, [`Searcher::qsearch`] takes over (D-20): stand-pat, then captures and queen
//! promotions in MVV-LVA order, filtered by SEE ≥ 0 and delta pruning, with every evasion
//! searched when the side to move is in check. It probes and stores the table at depth 0.
//!
//! Not here yet, each with its own item: ordering beyond the table move (S4.7), repetition
//! (S4.8) and every kind of pruning in the main search (stage 6).

use std::time::Instant;

use super::{Limits, MAX_PLY, Shared, ThreadData, TimeManager, draw_score, due_to_poll};
use crate::board::{PieceKind, Position};
use crate::eval::{
    self,
    score::{INFINITE, MATE, MATE_IN_MAX_PLY},
};
use crate::movegen::{self, CheckInfo, Move, MoveList, SEE_VALUES, Undo};
use crate::search::tt::{Bound, TtHit};

/// The initial aspiration half-width at the root, in centipawns (CONSTANTS, D-17). It doubles
/// on each failure.
const ASPIRATION_WINDOW: i32 = 25;

/// The halfmove clock at which the fifty-move rule draws (D-3).
const FIFTY_MOVE_PLIES: u16 = 100;

/// Quiescence's per-move delta-pruning margin, in centipawns (CONSTANTS, D-20). A capture is
/// skipped when the stand-pat plus the victim's [`SEE_VALUES`] value plus this margin still
/// can't reach alpha. A `tune` parameter from stage 6.
const DELTA_MARGIN: i32 = 200;

/// The depth quiescence stores in the table (D-19's offset storage keeps 0 and −1 for it). A
/// main-search probe needs depth ≥ 1, so a quiescence entry never cuts a main-search node.
const QSEARCH_DEPTH: i32 = 0;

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
        let undo = self.play(m, ply);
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

        self.unplay(m, undo);
        score
    }

    /// Plays the legal move `m` from `ply`, fills the child's accumulators from the parent's
    /// and counts the node.
    fn play(&mut self, m: Move, ply: usize) -> Undo {
        let delta = eval::delta(&self.pos, m);
        let undo = movegen::make_move(&mut self.pos, m);
        let (parent, child) = self.td.accumulators.split_at_mut(ply + 1);
        child[0].update_from(&parent[ply], self.shared.net, &self.pos, &delta);
        // INVARIANT 10: only moves that passed `is_legal` are counted.
        self.td.nodes += 1;
        undo
    }

    /// Takes back `m`, played by [`Self::play`]. The child's accumulators need no undoing:
    /// the next move played from this ply overwrites them.
    fn unplay(&mut self, m: Move, undo: Undo) {
        movegen::unmake_move(&mut self.pos, m, undo);
    }

    /// The fail-soft value of the position at `ply`, searched to `depth` under the window
    /// `(alpha, beta)`. At the horizon, and at the ply cap, it is quiescence's value.
    fn negamax(&mut self, ply: usize, depth: i32, mut alpha: i32, beta: i32) -> i32 {
        if depth <= 0 || ply >= MAX_PLY - 1 {
            return self.qsearch(ply, alpha, beta);
        }
        self.td.pv.clear_ply(ply);
        self.td.seldepth = self.td.seldepth.max(u32::try_from(ply).unwrap_or(u32::MAX));
        if self.should_abort() {
            return 0;
        }
        if self.pos.halfmove_clock() >= FIFTY_MOVE_PLIES {
            return fifty_move_score(&self.pos, ply);
        }

        let pv_node = beta - alpha > 1;
        let key = self.pos.key();
        let mut tt_move = None;
        if let Some(hit) = self.shared.tt.probe(key, ply) {
            if !pv_node && hit.depth >= depth && cuts(&hit, alpha, beta) {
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

    /// Quiescence (D-20): the fail-soft value of the position at `ply` under the window
    /// `(alpha, beta)`, resolving captures past the horizon.
    ///
    /// Out of check, the static evaluation stands pat as a lower bound, and only captures and
    /// queen promotions are tried, by [`movegen::tactical_key`], ties in generation order.
    /// Under-promotions are never tried. A capture is skipped when even winning its victim
    /// with [`DELTA_MARGIN`] to spare can't reach alpha (delta pruning), and any move with
    /// SEE < 0 is skipped. In check there is no stand-pat: every evasion is searched, and with
    /// none the side to move is mated. No checks are generated (D-20's v1).
    ///
    /// The ply cap is the depth cap: at `MAX_PLY - 1` the static evaluation is returned, even
    /// in check. Quiescence never extends the principal variation.
    fn qsearch(&mut self, ply: usize, mut alpha: i32, beta: i32) -> i32 {
        self.td.pv.clear_ply(ply);
        self.td.seldepth = self.td.seldepth.max(u32::try_from(ply).unwrap_or(u32::MAX));
        if self.should_abort() {
            return 0;
        }
        if self.pos.halfmove_clock() >= FIFTY_MOVE_PLIES {
            return fifty_move_score(&self.pos, ply);
        }
        if ply >= MAX_PLY - 1 {
            return eval::evaluate(self.shared.net, &self.pos, &self.td.accumulators[ply]);
        }

        let pv_node = beta - alpha > 1;
        let key = self.pos.key();
        if let Some(hit) = self.shared.tt.probe(key, ply)
            && !pv_node
            && hit.depth >= QSEARCH_DEPTH
            && cuts(&hit, alpha, beta)
        {
            return hit.score;
        }

        let check_info = CheckInfo::new(&self.pos);
        let in_check = check_info.in_check();
        let alpha_orig = alpha;
        let mut best_move = Move::NONE;
        let (mut best_score, stand_pat) = if in_check {
            (-INFINITE, None)
        } else {
            let static_eval =
                eval::evaluate(self.shared.net, &self.pos, &self.td.accumulators[ply]);
            alpha = alpha.max(static_eval);
            (static_eval, Some(static_eval))
        };

        // A stand-pat at or above beta is already the cutoff: straight to the store.
        if best_score < beta {
            let mut moves = [Move::NONE; MoveList::CAPACITY];
            let mut keys = [0_i32; MoveList::CAPACITY];
            let count = qsearch_moves(&self.pos, &check_info, &mut moves, &mut keys);

            let mut legal = 0;
            for i in 0..count {
                let m = pick(&mut moves[..count], &mut keys[..count], i);
                if let Some(stand_pat) = stand_pat {
                    if let Some(futility) = self
                        .td
                        .delta_pruning
                        .then(|| delta_pruned(&self.pos, m, stand_pat, alpha))
                        .flatten()
                    {
                        // Fail-soft: the move could have reached at most this.
                        best_score = best_score.max(futility);
                        continue;
                    }
                    if movegen::see(&self.pos, m) < 0 {
                        continue;
                    }
                }
                if !movegen::is_legal(&self.pos, &check_info, m) {
                    continue;
                }

                let undo = self.play(m, ply);
                let score = -self.qsearch(ply + 1, -beta, -alpha);
                self.unplay(m, undo);
                legal += 1;
                if self.aborted {
                    return 0;
                }
                if score > best_score {
                    best_score = score;
                    if score > alpha {
                        best_move = m;
                        if score >= beta {
                            break;
                        }
                        alpha = score;
                    }
                }
            }

            if in_check && legal == 0 {
                return mated(ply);
            }
        }

        // INVARIANT 29, as in `negamax`.
        if self.aborted {
            return 0;
        }
        // INVARIANT 13: the table derives the bound from the original window.
        self.shared.tt.store(
            key,
            ply,
            best_move,
            best_score,
            stand_pat,
            QSEARCH_DEPTH,
            alpha_orig,
            beta,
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

/// Whether a table hit's bound settles the window `(alpha, beta)`: an exact score always, a
/// lower bound at or above beta, an upper bound at or below alpha.
fn cuts(hit: &TtHit, alpha: i32, beta: i32) -> bool {
    match hit.bound {
        Bound::Exact => true,
        Bound::Lower => hit.score >= beta,
        Bound::Upper => hit.score <= alpha,
    }
}

/// Writes quiescence's moves into `moves`, with their ordering keys in `keys`, and returns how
/// many there are. In check, every evasion, keyed equally so they keep generation order. Out
/// of check, the captures and queen promotions, keyed by [`movegen::tactical_key`];
/// under-promotions, capturing or not, are left out.
fn qsearch_moves(
    position: &Position,
    check_info: &CheckInfo,
    moves: &mut [Move; MoveList::CAPACITY],
    keys: &mut [i32; MoveList::CAPACITY],
) -> usize {
    let mut generated = MoveList::new();
    if check_info.in_check() {
        movegen::evasions(position, check_info, &mut generated);
    } else {
        movegen::generate(position, &mut generated);
    }
    let mut count = 0;
    for &m in generated.as_slice() {
        let wanted = check_info.in_check()
            || match m.promotion() {
                Some(kind) => kind == PieceKind::Queen,
                None => m.is_capture(),
            };
        if wanted {
            moves[count] = m;
            keys[count] = if check_info.in_check() {
                0
            } else {
                movegen::tactical_key(position, m)
            };
            count += 1;
        }
    }
    count
}

/// Delta pruning (D-20): the futility value of the capture `m` if even winning its victim with
/// [`DELTA_MARGIN`] to spare leaves it at or below `alpha`, so it needn't be searched.
/// Promotions are never pruned this way.
fn delta_pruned(position: &Position, m: Move, stand_pat: i32, alpha: i32) -> Option<i32> {
    if m.is_promotion() {
        return None;
    }
    let victim = movegen::captured_kind(position, m).map_or(0, |kind| SEE_VALUES[kind.index()]);
    let futility = stand_pat + victim + DELTA_MARGIN;
    (futility <= alpha).then_some(futility)
}

/// Selection pick: brings the highest-keyed of `moves[i..]` to index `i` and returns it. Of
/// equal keys the earliest wins, and the moves it passes over shift up one place rather than
/// being swapped, so they keep their relative order. The sequence is that of a stable sort by
/// key: a total order (INVARIANT 11's rule).
fn pick(moves: &mut [Move], keys: &mut [i32], i: usize) -> Move {
    let mut best = i;
    for j in i + 1..moves.len() {
        if keys[j] > keys[best] {
            best = j;
        }
    }
    moves[i..=best].rotate_right(1);
    keys[i..=best].rotate_right(1);
    moves[i]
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

    /// Quiescence at ply 1 over `fen` under `(alpha, beta)`, given the static evaluation:
    /// `(score, static evaluation, nodes searched)`. With `window` `None` the window is full;
    /// otherwise it is `window(static evaluation)`.
    fn quiesce(fen: &str, window: Option<fn(i32) -> (i32, i32)>) -> (i32, i32, u64) {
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
        let static_eval = eval::evaluate(&NET, &position, &td.accumulators[1]);
        let (alpha, beta) = window.map_or((-INFINITE, INFINITE), |w| w(static_eval));
        let mut searcher = Searcher::new(&position, &limits, shared, &mut td);
        let score = searcher.qsearch(1, alpha, beta);
        (score, static_eval, searcher.td().nodes)
    }

    #[test]
    fn quiescence_stands_pat_without_captures() {
        let (score, static_eval, nodes) = quiesce("4k3/8/8/8/8/8/8/4K2R w - - 0 1", None);
        assert_eq!((score, nodes), (static_eval, 0));
    }

    #[test]
    fn quiescence_takes_a_hanging_queen() {
        let (score, static_eval, nodes) = quiesce("4k3/8/8/3q4/8/8/8/3RK3 w - - 0 1", None);
        assert_eq!(nodes, 1);
        assert!(score >= static_eval + 300, "{score} vs {static_eval}");
    }

    #[test]
    fn quiescence_skips_a_capture_that_loses_material() {
        // Qxd5 cxd5: SEE = 100 - 900.
        let (score, static_eval, nodes) = quiesce("4k3/8/2p5/3p4/8/8/8/3QK3 w - - 0 1", None);
        assert_eq!((score, nodes), (static_eval, 0));
    }

    #[test]
    fn delta_pruning_skips_a_capture_that_cannot_reach_alpha() {
        // Kxd2 wins a pawn, SEE +100.
        let fen = "4k3/8/8/8/8/8/3pK3/8 w - - 0 1";
        // Alpha 500 above the stand-pat: even +100 with the 200 margin falls short. The score
        // is the fail-soft futility bound, not the stand-pat.
        let (score, static_eval, nodes) = quiesce(fen, Some(|e| (e + 500, e + 501)));
        assert_eq!(nodes, 0);
        assert_eq!(score, static_eval + 100 + DELTA_MARGIN);
        // Under the full window the capture is searched.
        assert_eq!(quiesce(fen, None).2, 1);
    }

    #[test]
    fn quiescence_tries_queen_promotions_but_not_under_promotions() {
        // a8=Q, with the black king off every line the queen gives check on.
        let (_, _, nodes) = quiesce("8/P7/6k1/8/8/8/8/4K3 w - - 0 1", None);
        assert_eq!(nodes, 1);
    }

    #[test]
    fn quiescence_in_check_searches_evasions_and_finds_mate() {
        let (score, _, nodes) = quiesce("R5k1/5ppp/8/8/8/8/8/6K1 b - - 0 1", None);
        assert_eq!((score, nodes), (-(MATE - 1), 0));
        // The only evasion is the quiet Kh7, and it is searched.
        let (score, _, nodes) = quiesce("R6k/5pp1/8/8/8/8/8/6K1 b - - 0 1", None);
        assert_eq!(nodes, 1);
        assert!(score.abs() < MATE_IN_MAX_PLY);
    }

    #[test]
    fn a_depth_one_search_sees_past_a_poisoned_capture() {
        // Qxd5 wins a pawn at the horizon, then cxd5 wins the queen.
        let position = fen::parse("4k3/8/2p5/3p4/8/8/8/3QK3 w - - 0 1").unwrap();
        let (signals, tt) = (Signals::new(), TranspositionTable::new(1));
        let limits = Limits {
            depth: Some(1),
            ..Limits::default()
        };
        let shared = Shared {
            signals: &signals,
            tt: &tt,
            net: &NET,
        };
        let mut td = ThreadData::new();
        let result = crate::search::search(&position, &[], &limits, shared, &mut td, |_| {});
        assert_ne!(result.best.to_string(), "d1d5");
    }

    #[test]
    fn pick_is_a_stable_sort_by_key() {
        let mut list = MoveList::new();
        movegen::generate(&Position::startpos(), &mut list);
        let generated = &list.as_slice()[..5];
        let mut moves = generated.to_vec();
        let mut keys = vec![0, 2, 1, 2, 0];
        let order: Vec<Move> = (0..5).map(|i| pick(&mut moves, &mut keys, i)).collect();
        let expected: Vec<Move> = [1, 3, 2, 0, 4].iter().map(|&i| generated[i]).collect();
        assert_eq!(order, expected);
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
