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
//! Interior nodes order their moves by D-21's scheme ([`super::ordering`]), and a quiet move
//! that cuts off trains the killers and butterfly history.
//!
//! Every node below the root, quiescence included, first asks whether it is already drawn: by
//! the fifty-move rule, by repetition (D-23, [`super::repetition`]) or by insufficient material.
//! Every one of them returns [`draw_score`].
//!
//! Graph-history interaction (D-23) is accepted, not solved. A repetition depends on the path
//! to a node, and the table only knows the position. Two things keep the damage small. The draw
//! checks come before the table probe, so a repeated position never takes a table cutoff. And
//! a draw returns before the store, so a path-dependent draw is never stored as the position's
//! value. PV nodes never cut on the table at all. A stored score whose subtree held a
//! repetition can still be wrong on another path, which D-23 accepts along with nearly every
//! engine.
//!
//! D-22's selectivity, one SPRT at a time. Below the root, the window is first narrowed by
//! mate distance. Then, at a shallow non-PV node out of check, a static evaluation that beats
//! beta by a margin per ply of depth cuts the node at once (reverse futility). Failing that, a
//! non-PV node out of check whose static evaluation reaches beta passes the turn and searches
//! the null move at reduced depth. If even that fails high, the node is cut without searching
//! a move. Two guards keep zugzwang out of null move: the side to move must have a piece other
//! than pawns and the king, and a deep fail-high is verified by a reduced search without null
//! moves, static or real, before it cuts. No pruned result ever reaches the table's store site
//! (INVARIANT 13).
//!
//! Late quiet moves are searched shallower: past the first few legal moves at a node, a quiet
//! move that doesn't give check gets a null-window scout reduced by D-22's table
//! ([`super::reductions`]), and a full-depth search only if the scout beats alpha. At a shallow
//! non-PV node out of check, once enough legal moves have been searched, the remaining quiet
//! moves are skipped (late move pruning). And when the node's static evaluation plus a margin
//! per ply can't reach alpha, its quiet moves are skipped at once, each raising the fail-soft
//! score to that bound, as D-20's delta pruning does (futility pruning).
//!
//! A node deep enough that has no table move to try first is searched a ply shallower
//! (internal iterative reductions): its move order would be poor, and the shallower search
//! leaves a best move in the table for the next iteration.
//!
//! A table move that the table says is much better than the rest is searched a ply deeper
//! (singular extensions). The check is a singular search: the node again, at half depth, with
//! that move excluded, under a null window a margin below the move's table score. If no other
//! move reaches it, the move is singular. At a non-PV node, one whose singular search fails far
//! below the margin is searched two plies deeper, a limited number of times per path. If
//! instead another move fails high even above the node's beta, a non-PV node is cut at once,
//! without a store (multicut). A singular search is the node without one move, so nothing that
//! bounds the whole node applies inside it: no table cutoff, no reverse futility, null move or
//! internal iterative reduction, and no store.

use std::ops::Range;
use std::time::Instant;

use super::draw::{FIFTY_MOVE_PLIES, insufficient_material};
use super::kpk;
use super::ordering::{self, Quiets, pick};
use super::smp::{self, Role};
use super::stats::{Context, Event};
use super::syzygy;
use super::thread_data::PlyMoves;
use super::{Limits, MAX_PLY, Params, Shared, ThreadData, TimeManager, draw_score, due_to_poll};
use crate::board::{Key, PieceKind, Position};
use crate::eval::{
    self,
    score::{INFINITE, MATE, MATE_IN_MAX_PLY, TB_WIN_IN_MAX_PLY},
};
use crate::movegen::{self, CheckInfo, Move, MoveList, NullUndo, SEE_VALUES, Undo};
use crate::search::tt::{Bound, TtHit};

/// The initial aspiration half-width at the root, in centipawns (CONSTANTS, D-17). It doubles
/// on each failure.
const ASPIRATION_WINDOW: i32 = 25;

/// The depth quiescence stores in the table (D-19's offset storage keeps 0 and −1 for it). A
/// main-search probe needs depth ≥ 1, so a quiescence entry never cuts a main-search node.
const QSEARCH_DEPTH: i32 = 0;

/// How much deeper than its node a tablebase result is stored: it is exact whatever the
/// depth, so it should outlive the node's own searches in the table (S7.4).
const TABLEBASE_DEPTH_BONUS: i32 = 6;

/// How [`Searcher::search_move`] searches a move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Window {
    /// The node's first move: the full window, at full depth.
    Full {
        /// Whether the child is expected to fail high (D-22).
        child_cut: bool,
    },
    /// A later move: a null-window scout, whose child is expected to fail high. A scout that
    /// beats alpha is searched again in full (PVS, D-17; LMR, D-22).
    Scout {
        /// How many plies shallower than full depth the scout is.
        reduction: i32,
        /// Whether this node is itself expected to fail high.
        cut_node: bool,
    },
}

/// What a singular search says about a node and its table move (D-22).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Singular {
    /// Search the table move this many plies deeper than its siblings; 0 leaves it alone.
    Extend(i32),
    /// Even without the table move the node fails high: it returns this score at once,
    /// without a store (multicut, S6a).
    Cut(i32),
}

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
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent flags, not one state spelled as several"
)]
pub(super) struct Searcher<'a> {
    /// The thread's own position, made and unmade in place (D-24).
    pos: Position,
    shared: Shared<'a>,
    td: &'a mut ThreadData,
    /// What this thread does in the search (Lazy SMP, D-24).
    role: Role<'a>,
    /// The node limit this thread enforces: the `go`'s, except in a helper, which has none.
    node_limit: Option<u64>,
    /// The helpers' published node counts as of the last poll. Always 0 unless this is the
    /// main thread of several.
    others: u64,
    /// The clock, owned so that a `ponderhit` seen mid-iteration can restart it.
    clock: TimeManager,
    /// The last completed iteration's best move (D-31, S1.2).
    stable_best: Move,
    /// How many completed iterations in a row before the last one ended with `stable_best`.
    stability: u32,
    /// This thread's nodes under the root move that ended the last root search best (D-31,
    /// S1.3).
    best_move_nodes: u64,
    /// This thread's nodes in the last root search, all moves together.
    root_nodes: u64,
    /// Whether the search is still pondering, as last seen.
    pondering: bool,
    /// False during the first iteration, which must finish.
    abort_allowed: bool,
    /// Set once the current iteration is abandoned. Every score computed after it is garbage.
    aborted: bool,
    /// The current iteration's best root move and the reply after it, set whenever a root move
    /// raises alpha with a genuine score. It survives the aspiration re-searches.
    root_best: Option<(Move, Option<Move>)>,
    /// Set during a null move's verification search, whose whole subtree is searched without
    /// null moves.
    verifying: bool,
    /// The move a singular search excludes at each ply, or [`Move::NONE`] where none is
    /// running. Set only for the singular search's own node, never for its children.
    excluded: [Move; MAX_PLY],
    /// How many double extensions the path to each ply has taken (S6b). Each node sets its
    /// child's entry before searching a move, a null move included, so an entry is always that
    /// of the path being searched. Ply 1's stays 0: the root never extends.
    double_extensions: [u8; MAX_PLY],
    /// The current iteration's depth. Singular extensions stop at twice it, so a line of
    /// extended moves, each keeping its parent's depth, can't run away.
    root_depth: i32,
}

impl<'a> Searcher<'a> {
    /// A searcher over `root`, reached after the positions keyed by `history` (oldest first),
    /// with its clock starting now. Refreshes the root's accumulators and resets the repetition
    /// key stack. A helper keeps only `limits`' depth and root moves: it has no clock and no
    /// node limit, and stops when the main thread raises the stop flag.
    pub(super) fn new(
        root: &Position,
        history: &[Key],
        limits: &Limits,
        shared: Shared<'a>,
        td: &'a mut ThreadData,
        role: Role<'a>,
    ) -> Self {
        let helper = matches!(role, Role::Helper(_));
        // The flag is read before the clock starts, so a `ponderhit` landing in between is
        // still seen as one, and restarts the clock.
        let pondering = shared.signals.is_pondering();
        let clock = if helper {
            TimeManager::new(&Limits::default(), Instant::now())
        } else {
            TimeManager::with_params(limits, Instant::now(), td.params)
        };
        td.accumulators[0].refresh(shared.net, root);
        td.keys.reset(history, root);
        Self {
            pos: root.clone(),
            shared,
            td,
            role,
            node_limit: if helper { None } else { limits.nodes },
            others: 0,
            clock,
            stable_best: Move::NONE,
            stability: 0,
            best_move_nodes: 0,
            root_nodes: 0,
            pondering,
            abort_allowed: false,
            aborted: false,
            root_best: None,
            verifying: false,
            excluded: [Move::NONE; MAX_PLY],
            double_extensions: [0; MAX_PLY],
            root_depth: 0,
        }
    }

    /// The thread's state: the PV table and the counters.
    pub(super) fn td(&self) -> &ThreadData {
        self.td
    }

    /// Nodes searched so far: this thread's, and in the main thread of several, the helpers'
    /// as they last published them.
    pub(super) fn nodes(&self) -> u64 {
        match self.role {
            Role::Main(helpers) => self.td.nodes.saturating_add(smp::published(helpers)),
            Role::Single | Role::Helper(_) => self.td.nodes,
        }
    }

    /// Successful tablebase probes so far, the helpers' included for the main thread.
    pub(super) fn tbhits(&self) -> u64 {
        match self.role {
            Role::Main(helpers) => self
                .td
                .tbhits
                .saturating_add(smp::published_tbhits(helpers)),
            Role::Single | Role::Helper(_) => self.td.tbhits,
        }
    }

    /// Whether the node limit, if this thread has one, has been reached.
    pub(super) fn out_of_nodes(&self) -> bool {
        self.node_limit.is_some_and(|n| self.nodes() >= n)
    }

    /// The clock.
    pub(super) const fn clock(&self) -> &TimeManager {
        &self.clock
    }

    /// After each completed iteration, rescales the soft limit (D-31): by best-move stability
    /// (S1.2), counting how many completed iterations in a row have ended with `best`, and by
    /// the share of the root's nodes the best move took (S1.3).
    pub(super) fn note_best_move(&mut self, best: Move) {
        if best == self.stable_best {
            self.stability += 1;
        } else {
            self.stable_best = best;
            self.stability = 0;
        }
        // The best move's share of the last root search's nodes, in permille.
        let permille = self
            .best_move_nodes
            .saturating_mul(1000)
            .checked_div(self.root_nodes)
            .map_or(1000, |share| u32::try_from(share.min(1000)).unwrap_or(1000));
        self.clock.rescale(self.stability, permille, self.td.params);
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
        self.root_depth = depth;

        let mut delta = ASPIRATION_WINDOW;
        let (mut alpha, mut beta) = match previous {
            Some(p) if depth >= 2 && p.abs() < MATE_IN_MAX_PLY => {
                ((p - delta).max(-INFINITE), (p + delta).min(INFINITE))
            }
            _ => (-INFINITE, INFINITE),
        };
        // Statistics only (INVARIANT 40): the first pass is the main search's subtree, the rest
        // aspiration re-searches.
        let mut context = Context::Main;
        loop {
            let pass = self.td.stats.enter(context, depth, true, self.td.nodes);
            let score = self.root(depth, root_moves, alpha, beta);
            let inside =
                (score > alpha || alpha == -INFINITE) && (score < beta || beta == INFINITE);
            self.td.stats.leave(pass, self.td.nodes, inside);
            context = Context::Aspiration;
            debug_assert_eq!(self.td.keys.depth(), 0, "the key stack is back at the root");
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
        let start_nodes = self.td.nodes;
        self.best_move_nodes = 0;
        for (i, &m) in root_moves.as_slice().iter().enumerate() {
            let move_start = self.td.nodes;
            // The root's moves are never reduced: its order is its own (D-18).
            let window = if i == 0 {
                Window::Full { child_cut: false }
            } else {
                Window::Scout {
                    reduction: 0,
                    cut_node: false,
                }
            };
            let late = (i > 0)
                .then(|| (self.td.stats).enter(Context::LateRoot, depth, true, self.td.nodes));
            let score = self.search_move(m, 0, depth, alpha, beta, window);
            if let Some(late) = late {
                self.td.stats.leave(late, self.td.nodes, score > alpha);
            }
            if self.aborted {
                return 0;
            }
            if score > best_score {
                best_score = score;
                if score > alpha {
                    self.best_move_nodes = self.td.nodes - move_start;
                    self.td.pv.update(0, m);
                    self.root_best = Some((m, self.td.pv.line(0).get(1).copied()));
                    if score >= beta {
                        break;
                    }
                    alpha = score;
                }
            }
        }
        self.root_nodes = self.td.nodes - start_nodes;
        best_score
    }

    /// Plays the legal move `m` at `ply`, searches it to `depth - 1`, and unplays it. The
    /// first move gets the full window. The rest get a null-window scout, reduced by
    /// [`Window::Scout`]'s plies unless the move gives check. A reduced scout that beats alpha is
    /// searched again at full depth (D-22), and a scout that lands inside the window gets the
    /// full window (PVS, D-17). The score is garbage once [`Self::aborted`] is set.
    fn search_move(
        &mut self,
        m: Move,
        ply: usize,
        depth: i32,
        alpha: i32,
        beta: i32,
        window: Window,
    ) -> i32 {
        let undo = self.play(m, ply);
        self.td.stats.node(false);
        let score = match window {
            Window::Full { child_cut } => {
                -self.negamax(ply + 1, depth - 1, -beta, -alpha, child_cut)
            }
            Window::Scout {
                reduction,
                cut_node,
            } => {
                // A check is never reduced. Asked only of moves that would be.
                let reduction = if reduction > 0 && movegen::in_check(&self.pos) {
                    0
                } else {
                    reduction
                };
                if reduction > 0 {
                    self.td.stats.count(Event::LmrReduced);
                }
                let mut score =
                    -self.negamax(ply + 1, depth - 1 - reduction, -alpha - 1, -alpha, true);
                if !self.aborted && reduction > 0 && score > alpha {
                    let pv = beta - alpha > 1;
                    let lmr = (self.td.stats).enter(Context::LmrResearch, depth, pv, self.td.nodes);
                    score = -self.negamax(ply + 1, depth - 1, -alpha - 1, -alpha, !cut_node);
                    self.td.stats.leave(lmr, self.td.nodes, score > alpha);
                }
                if !self.aborted && score > alpha && score < beta {
                    let pvs =
                        (self.td.stats).enter(Context::PvsResearch, depth, true, self.td.nodes);
                    let score = -self.negamax(ply + 1, depth - 1, -beta, -alpha, false);
                    let exact = score > alpha && score < beta;
                    self.td.stats.leave(pvs, self.td.nodes, exact);
                    score
                } else {
                    score
                }
            }
        };

        self.unplay(m, undo);
        score
    }

    /// Plays the legal move `m` from `ply`, records the new position's key, fills the child's
    /// accumulators from the parent's and counts the node.
    fn play(&mut self, m: Move, ply: usize) -> Undo {
        self.td.played[ply] = Some(ordering::piece_to(&self.pos, m));
        let delta = eval::delta(&self.pos, m);
        let undo = movegen::make_move(&mut self.pos, m);
        // The child probes its bucket first thing: the load overlaps the accumulator update.
        self.shared.tt.prefetch(self.pos.key());
        self.td.keys.push(self.pos.key());
        let (parent, child) = self.td.accumulators.split_at_mut(ply + 1);
        child[0].update_from(
            &parent[ply],
            self.shared.net,
            &self.pos,
            &delta,
            &mut self.td.refresh_cache,
        );
        // INVARIANT 10: only moves that passed `is_legal` are counted.
        self.td.nodes += 1;
        undo
    }

    /// Continuation history's contexts at `ply` (S3): the moves played one and two plies up,
    /// unknown above the root or after a null move.
    fn quiet_contexts(&self, ply: usize) -> [Option<usize>; 2] {
        let played = |back: usize| ply.checked_sub(back).and_then(|p| self.td.played[p]);
        [played(1), played(2)]
    }

    /// Takes back `m`, played by [`Self::play`], and forgets its key. The child's accumulators
    /// need no undoing: the next move played from this ply overwrites them.
    fn unplay(&mut self, m: Move, undo: Undo) {
        self.td.keys.pop();
        movegen::unmake_move(&mut self.pos, m, undo);
    }

    /// Passes the turn at `ply`: makes the null move, records its key as a null move's and
    /// copies the parent's accumulators to the child, since no piece moved. The null move is
    /// not counted as a node: INVARIANT 10 counts moves that passed `is_legal`.
    fn play_null(&mut self, ply: usize) -> (NullUndo, Option<usize>) {
        self.td.played[ply] = None;
        let undo = movegen::make_null_move(&mut self.pos);
        self.shared.tt.prefetch(self.pos.key());
        let previous = self.td.keys.push_null(self.pos.key());
        let (parent, child) = self.td.accumulators.split_at_mut(ply + 1);
        child[0].clone_from(&parent[ply]);
        (undo, previous)
    }

    /// Takes back the null move [`Self::play_null`] played.
    fn unplay_null(&mut self, (undo, previous): (NullUndo, Option<usize>)) {
        self.td.keys.pop_null(previous);
        movegen::unmake_null_move(&mut self.pos, undo);
    }

    /// Null-move pruning (D-22): the node's fail-soft value, if passing the turn and searching
    /// the null move at reduced depth still fails high.
    ///
    /// The caller has already checked that the node is a non-PV node out of check. It is
    /// tried only:
    /// - at least `NmpMinDepth` deep
    /// - not right after another null move, nor inside a verification search
    /// - when beta is an ordinary score, not a mate or tablebase score
    /// - when the side to move has a knight, bishop, rook or queen (the zugzwang guard)
    /// - when the node's static evaluation is at least beta
    ///
    /// The reduction is `R = NmpBase + depth / NmpDivisor`. A null-move search that proves a
    /// mate proves nothing about the real position, so such a score comes back as beta.
    ///
    /// At `NmpVerifyDepth` and deeper, a fail-high is verified before it cuts: the node is
    /// searched again at `depth - R`, with null moves off for that whole subtree, and must fail
    /// high again. That is what catches the zugzwangs the material guard can't see: positions
    /// with pieces where every move loses but passing wouldn't (`tests/data/null-move.epd`).
    ///
    /// The result is returned without a store (INVARIANT 13): a score from a position that
    /// can't arise is never a bound in the table. Garbage once [`Self::aborted`] is set.
    fn null_move_pruned(
        &mut self,
        ply: usize,
        depth: i32,
        beta: i32,
        static_eval: i32,
    ) -> Option<i32> {
        let params = self.td.params;
        if !self.td.null_move_pruning
            || depth < params.nmp_min_depth()
            || self.verifying
            || self.td.keys.after_null()
            || beta.abs() >= TB_WIN_IN_MAX_PLY
            || static_eval < beta
            || !has_non_pawn_material(&self.pos)
        {
            return None;
        }

        let reduction = params.nmp_base() + depth / params.nmp_divisor();
        self.double_extensions[ply + 1] = self.double_extensions[ply];
        self.td.stats.count(Event::NmpTried);
        let undo = self.play_null(ply);
        let null = (self.td.stats).enter(Context::NullMove, depth, false, self.td.nodes);
        let score = -self.negamax(ply + 1, depth - 1 - reduction, -beta, -beta + 1, false);
        self.td.stats.leave(null, self.td.nodes, score >= beta);
        self.unplay_null(undo);
        if self.aborted {
            return Some(0);
        }
        if score < beta {
            return None;
        }
        self.td.stats.count(Event::NmpFailHigh);
        let score = if score >= TB_WIN_IN_MAX_PLY {
            beta
        } else {
            score
        };
        if depth < params.nmp_verify_depth() {
            self.td.stats.count(Event::NmpCut);
            return Some(score);
        }
        // Deep enough for a zugzwang to hide in the reduced search: the node itself must also
        // fail high at the same reduced depth, with no null move anywhere below it.
        self.td.stats.count(Event::NmpVerified);
        self.verifying = true;
        let verification =
            (self.td.stats).enter(Context::Verification, depth, false, self.td.nodes);
        let verified = self.negamax(ply, depth - reduction, beta - 1, beta, false);
        self.td
            .stats
            .leave(verification, self.td.nodes, verified >= beta);
        self.verifying = false;
        if self.aborted {
            return Some(0);
        }
        if verified >= beta {
            self.td.stats.count(Event::NmpCut);
        }
        (verified >= beta).then_some(score)
    }

    /// Reverse futility pruning (D-22): [`reverse_futility`]'s cut, if this search uses it.
    /// The caller has already checked that the node is a non-PV node out of check. The result
    /// is returned without a store (INVARIANT 13).
    ///
    /// Never inside a null move's verification search. Reverse futility is a static null move:
    /// it assumes the side to move could at worst stand still, which is exactly what a
    /// zugzwang breaks. Cutting there would hide the zugzwang the verification exists to find
    /// (zugzwang.004 in `tests/data/null-move.epd`: never found in 40M nodes otherwise).
    fn reverse_futility_pruned(&self, depth: i32, beta: i32, static_eval: i32) -> Option<i32> {
        if !self.td.reverse_futility_pruning || self.verifying {
            return None;
        }
        reverse_futility(static_eval, beta, depth, self.td.params)
    }

    /// Late move reductions (D-22): how many plies shallower to scout the move `m` at a node
    /// `depth` deep, out of check or not, after `searched` legal moves (INVARIANT 17's count:
    /// moves that passed `is_legal`). Only quiet moves are reduced, and only from `LmrMinDepth`
    /// and after `LmrMinMoves` moves. The table's entry is one ply smaller at a PV node,
    /// `LmrCutNode` plies larger at an expected cut node, and never so large that the scout
    /// reaches quiescence. Whether `m` gives check is
    /// [`Self::search_move`]'s to ask, once the move is made.
    fn late_move_reduction(
        &self,
        m: Move,
        depth: i32,
        searched: usize,
        pv_node: bool,
        cut_node: bool,
        in_check: bool,
    ) -> i32 {
        let params = self.td.params;
        if !self.td.late_move_reductions
            || in_check
            || depth < params.lmr_min_depth()
            || !ordering::is_quiet(m)
            || i32::try_from(searched).unwrap_or(i32::MAX) < params.lmr_min_moves()
        {
            return 0;
        }
        let mut reduction = self.td.reductions.get(depth, searched + 1) - i32::from(pv_node);
        if cut_node && self.td.cut_node_reductions {
            reduction += params.lmr_cut_node();
        }
        reduction.min(depth - 2).max(0)
    }

    /// Late move pruning (D-22): how many legal moves a node `depth` deep searches before it
    /// skips its remaining quiet moves ([`late_move_limit`]), or `None` if it never does: with
    /// the switch off, at a PV node, or in check.
    fn late_move_pruning_limit(&self, depth: i32, pv_node: bool, in_check: bool) -> Option<usize> {
        if !self.td.late_move_pruning || pv_node || in_check {
            return None;
        }
        late_move_limit(depth, self.td.params)
    }

    /// Futility pruning (D-22): [`futility`]'s value, if the node is futile: a non-PV node out of
    /// check (`static_eval` is `Some`), shallow enough, whose static evaluation plus the margin
    /// is still at or below `alpha`, with `alpha` outside the mate and tablebase bands, where a
    /// static evaluation proves nothing. Asked once per node: at a non-PV node the window is
    /// null, so alpha never moves before the loop ends.
    fn futile(
        &self,
        depth: i32,
        alpha: i32,
        pv_node: bool,
        static_eval: Option<i32>,
    ) -> Option<i32> {
        if !self.td.futility_pruning || pv_node || alpha.abs() >= TB_WIN_IN_MAX_PLY {
            return None;
        }
        futility(static_eval?, depth, self.td.params).filter(|&value| value <= alpha)
    }

    /// Futility pruning of one quiet move (D-22): [`move_futility`]'s value, if the picked quiet
    /// `m`, whose ordering key is `key`, is futile at the depth it would be searched to. `alpha`
    /// is the node's, and `searched` the legal moves searched there. A killer has no history to
    /// estimate with, so it is never skipped this way.
    #[allow(
        clippy::too_many_arguments,
        reason = "the node's state, read once per picked quiet"
    )]
    fn move_futile(
        &self,
        m: Move,
        key: ordering::Packed,
        depth: i32,
        searched: usize,
        alpha: i32,
        pv_node: bool,
        static_eval: Option<i32>,
    ) -> Option<i32> {
        let params = self.td.params;
        if !self.td.move_futility
            || !self.td.futility_pruning
            || pv_node
            || alpha.abs() >= TB_WIN_IN_MAX_PLY
            || !ordering::is_quiet(m)
        {
            return None;
        }
        let history = ordering::quiet_history(key)?;
        let reduction = self.td.reductions.get(depth, searched + 1);
        move_futility(static_eval?, depth - reduction, history, params)
            .filter(|&value| value <= alpha)
    }

    /// Drops every quiet move still to be picked at `ply`, `left` in its list, and returns the
    /// list's new end. `quiets` says whether the rest were generated yet. Also returns whether a
    /// move other than `excluded` was dropped. Quiets not generated yet are dropped too, and are
    /// looked for only when `needed`: when the answer can raise the score.
    fn drop_quiets(
        &mut self,
        ply: usize,
        left: Range<usize>,
        quiets: Quiets,
        staged: [Move; 3],
        excluded: Move,
        needed: bool,
    ) -> (usize, bool) {
        let PlyMoves { list, keys } = &mut self.td.plies[ply];
        let (moves, keys) = (
            &mut list.as_mut_slice()[left.clone()],
            &mut keys[left.clone()],
        );
        let (kept, mut skipped) = ordering::drop_quiets(moves, keys, excluded);
        let end = left.start + kept;
        self.td.stats.add(Event::QuietDropped, left.end - end);
        if needed && !skipped && quiets == Quiets::Ungenerated {
            skipped = ordering::quiet_left(&self.pos, list, staged, excluded);
        }
        (end, skipped)
    }

    /// Internal iterative reductions (D-22): [`internal_iterative_reduction`]'s plies, if this
    /// search uses it.
    fn internal_iterative_reduction(&self, depth: i32, tt_move: Option<Move>) -> i32 {
        if !self.td.internal_iterative_reductions {
            return 0;
        }
        internal_iterative_reduction(depth, tt_move.is_some(), self.td.params)
    }

    /// Singular extensions (D-22): what a singular search says about the table move at `ply`, in
    /// a node `depth` deep under `beta` ([`singular_verdict`]). `candidate` is the table's entry
    /// and that move. [`Singular::Extend`] with 0 when it isn't tested.
    ///
    /// It is tested only:
    /// - from `SeMinDepth`, and below twice the iteration's depth
    /// - outside a singular search of this node (the caller's to check)
    /// - when the entry is a lower bound or exact, at most `SeDepthMargin` shallower than the
    ///   node, with a score outside the mate and tablebase bands
    ///
    /// The singular search is this node at `(depth - 1) / 2`, without `tt_move`, under the
    /// null window just below [`singular_beta`]. The search writes this ply's PV row, so the row
    /// is cleared after it. An aborted search says nothing: [`Singular::Extend`] with 0.
    fn singular(
        &mut self,
        ply: usize,
        depth: i32,
        beta: i32,
        pv_node: bool,
        cut_node: bool,
        candidate: Option<(TtHit, Move)>,
    ) -> Singular {
        let params = self.td.params;
        let Some((entry, tt_move)) = candidate else {
            return Singular::Extend(0);
        };
        if !self.td.singular_extensions
            || depth < params.se_min_depth()
            || i32::try_from(ply).unwrap_or(i32::MAX) >= 2 * self.root_depth
            || entry.bound == Bound::Upper
            || entry.depth < depth - params.se_depth_margin()
            || entry.score.abs() >= TB_WIN_IN_MAX_PLY
        {
            return Singular::Extend(0);
        }
        let singular_beta = singular_beta(entry.score, depth, params);
        self.td.stats.count(Event::SeTested);
        self.excluded[ply] = tt_move;
        let search = (self.td.stats).enter(Context::Singular, depth, pv_node, self.td.nodes);
        let score = self.negamax(
            ply,
            (depth - 1) / 2,
            singular_beta - 1,
            singular_beta,
            cut_node,
        );
        let searched = self.td.nodes;
        self.excluded[ply] = Move::NONE;
        self.td.pv.clear_ply(ply);
        if self.aborted {
            self.td.stats.leave(search, searched, false);
            return Singular::Extend(0);
        }
        let may_double = i32::from(self.double_extensions[ply]) < params.se_double_limit();
        let verdict = singular_verdict(score, singular_beta, beta, pv_node, may_double, params);
        (self.td.stats).leave(search, searched, verdict != Singular::Extend(0));
        verdict
    }

    /// Mate-distance pruning (D-22): narrows `(alpha, beta)` to the scores still reachable at
    /// `ply`. Nothing is worse than being mated here, and nothing is better than mating with
    /// the next move. When the window closes, the node's score is `alpha`, and it is returned
    /// at once, without a store. It never changes the search's value, only its tree.
    fn mate_distance_pruned(&self, ply: usize, alpha: &mut i32, beta: &mut i32) -> Option<i32> {
        if !self.td.mate_distance_pruning {
            return None;
        }
        *alpha = (*alpha).max(mated(ply));
        *beta = (*beta).min(-mated(ply + 1));
        (*alpha >= *beta).then_some(*alpha)
    }

    /// The fail-soft value of the position at `ply`, searched to `depth` under the window
    /// `(alpha, beta)`. At the horizon, and at the ply cap, it is quiescence's value.
    /// Below the root, the window is first narrowed by [`Self::mate_distance_pruned`]. After
    /// the table probe, a non-PV node out of check may be cut by reverse futility
    /// ([`Self::reverse_futility_pruned`]) or by a null move ([`Self::null_move_pruned`]).
    /// Late quiet moves are scouted shallower ([`Self::late_move_reduction`]), and at a shallow
    /// non-PV node out of check, skipped once enough moves have been searched
    /// ([`Self::late_move_pruning_limit`]), or skipped outright when the node is futile
    /// ([`Self::futile`]). A node with no table move searches its moves a ply shallower
    /// ([`Self::internal_iterative_reduction`]), and a singular table move is searched a ply
    /// deeper ([`Self::singular_extension`]).
    ///
    /// `cut_node` says whether the node is expected to fail high (D-22), and is never set at a PV
    /// node.
    ///
    /// Inside a singular search, the node is searched without its excluded move: no table
    /// cutoff, no static cuts, no reduction or extension of its own, and no store. With no
    /// other legal move it fails low, at `alpha`.
    #[allow(
        clippy::too_many_lines,
        reason = "one node's steps in the order they run; each of D-22's techniques adds one"
    )]
    fn negamax(
        &mut self,
        ply: usize,
        depth: i32,
        mut alpha: i32,
        mut beta: i32,
        cut_node: bool,
    ) -> i32 {
        if depth <= 0 || ply >= MAX_PLY - 1 {
            return self.qsearch(ply, alpha, beta);
        }
        self.td.stats.count(Event::InteriorEntered);
        self.td.pv.clear_ply(ply);
        self.td.seldepth = self.td.seldepth.max(u32::try_from(ply).unwrap_or(u32::MAX));
        if self.should_abort() {
            return 0;
        }
        if self.pos.halfmove_clock() >= FIFTY_MOVE_PLIES {
            return fifty_move_score(&self.pos, ply);
        }
        // Before the probe: a repeated position never takes a table cutoff (D-23).
        if self.is_drawn() || self.is_kpk_draw(ply) {
            return draw_score(ply);
        }

        // Before mate-distance pruning: a narrowed window doesn't make a PV node a scout.
        let pv_node = beta - alpha > 1;
        debug_assert!(!(pv_node && cut_node), "a PV node isn't a cut node");
        if let Some(score) = self.mate_distance_pruned(ply, &mut alpha, &mut beta) {
            return score;
        }

        // A singular search of this node: the entry belongs to the node with every move.
        let excluded = self.excluded[ply];
        let singular_search = excluded != Move::NONE;
        let key = self.pos.key();
        let tt_entry = self.shared.tt.probe(key, ply);
        let mut tt_move = None;
        let mut tt_eval = None;
        if let Some(hit) = tt_entry {
            self.td.stats.count(Event::TtHit);
            if !pv_node && !singular_search && hit.depth >= depth && cuts(&hit, alpha, beta) {
                self.td.stats.count(Event::TtCut);
                return hit.score;
            }
            tt_move = hit.best_move(&self.pos);
            if tt_move.is_some() {
                self.td.stats.count(Event::TtMove);
            }
            tt_eval = hit.static_eval;
        }

        // D-33: a position the tables cover is scored from them, below the root (whose move
        // comes from DTZ) and outside a singular search (which leaves a move out). The result
        // is exact at any depth, so it is stored deeper than this node and under the full
        // window, which makes its bound exact.
        if !singular_search
            && let Some(wdl) = self.shared.syzygy.and_then(|tb| tb.probe_wdl(&self.pos))
        {
            self.td.tbhits += 1;
            let score = syzygy::score(wdl, ply);
            self.shared.tt.store(
                key,
                ply,
                Move::NONE,
                score,
                None,
                depth.saturating_add(TABLEBASE_DEPTH_BONUS),
                -INFINITE,
                INFINITE,
            );
            return score;
        }

        let check_info = CheckInfo::new(&self.pos);
        // The node's raw static evaluation, out of check: the table's, if it has one (D-19). The
        // table keeps it raw. Search prunes on it corrected for the pawn structure (S4).
        let raw_eval = if check_info.in_check() {
            None
        } else if tt_eval.is_some() {
            self.td.stats.count(Event::EvalFromTt);
            tt_eval
        } else {
            self.td.stats.count(Event::EvalComputed);
            Some(self.evaluate(ply))
        };
        let static_eval = raw_eval.map(|raw| self.td.pawn_correction.correct(&self.pos, raw));
        if !pv_node
            && !singular_search
            && let Some(static_eval) = static_eval
        {
            if let Some(score) = self.reverse_futility_pruned(depth, beta, static_eval) {
                self.td.stats.count(Event::RfpCut);
                return score;
            }
            if let Some(score) = self.null_move_pruned(ply, depth, beta, static_eval) {
                return score;
            }
        }
        // After the static cuts, which keep the depth they were asked for: everything from here
        // on, the table store included, sees the reduced depth.
        // Neither applies to a singular search. IIR needs no table move and SE needs one, so at
        // most one of them changes anything.
        let (depth, extension) = if singular_search {
            (depth, 0)
        } else {
            let reduced = depth - self.internal_iterative_reduction(depth, tt_move);
            if reduced < depth {
                self.td.stats.count(Event::IirReduced);
            }
            let candidate = tt_entry.zip(tt_move);
            let verdict = self.singular(ply, reduced, beta, pv_node, cut_node, candidate);
            if self.aborted {
                return 0;
            }
            match verdict {
                Singular::Extend(plies) => {
                    match plies {
                        1 => self.td.stats.count(Event::SeExtended),
                        2.. => self.td.stats.count(Event::SeDoubleExtended),
                        _ => {}
                    }
                    (reduced, plies)
                }
                // Multicut: returned without a store, as null move's cut is (INVARIANT 13).
                Singular::Cut(score) => {
                    self.td.stats.count(Event::MulticutCut);
                    return score;
                }
            }
        };
        let contexts = self.quiet_contexts(ply);
        // D-14's first stage: the table move, already shown pseudo-legal (INVARIANT 15), is
        // searched before anything is generated, since its key makes it the first pick anyway.
        // A cutoff on it costs no generation and no keys.
        let tt_first =
            tt_move.filter(|&m| m != excluded && movegen::is_legal(&self.pos, &check_info, m));

        // The window as searched, after mate-distance pruning: a score is a bound only on the
        // window it was searched under.
        let alpha_orig = alpha;
        let mut best_score = -INFINITE;
        let mut best_move = Move::NONE;
        let mut legal: usize = 0;
        let prune_limit = self.late_move_pruning_limit(depth, pv_node, check_info.in_check());
        let futile = self.futile(depth, alpha, pv_node, static_eval);
        // Once generated, the moves not yet picked are `moves[i..end]`. `end` grows once, when
        // the quiets are generated (D-14's second stage), and falls once, when they go.
        let mut end = 0;
        let mut generated = false;
        let mut quiets_dropped = false;
        let mut quiets = Quiets::Keyed;
        // The table move and the killers, which the first stage writes and the second leaves out.
        let mut staged = [Move::NONE; 3];
        'moves: for i in 0.. {
            let m = if i == 0
                && let Some(m) = tt_first
            {
                self.td.stats.count(Event::TtMoveFirst);
                m
            } else {
                if !generated {
                    generated = true;
                    let killers = self.td.killers.get(ply);
                    staged = [tt_move.unwrap_or(Move::NONE), killers[0], killers[1]];
                    (end, quiets) = self.generate_moves(ply, &check_info, tt_move, killers);
                    if tt_first.is_some() {
                        // The pick at 0 the table move's search stood in for: its key is the
                        // highest, so it is the move swapped to the front.
                        let PlyMoves { list, keys } = &mut self.td.plies[ply];
                        let at = ordering::best_index(&keys[..end], 0);
                        debug_assert_eq!(Some(list.as_slice()[at]), tt_first);
                        ordering::take(list.as_mut_slice(), keys, 0, at);
                    }
                }
                // Futility and late move pruning skip quiet moves, before the legality test they
                // would make unneeded, and only once something searched isn't a forced loss, which
                // also means `legal > 0`. Neither condition stops holding once it holds: `best_score`
                // and `legal` only rise, and `futile` is fixed. So the first time it holds, every
                // quiet left is skipped at once, before the picker keys them by history, scans past
                // them or generates them. A skipped move is never searched, so it isn't a quiet that
                // failed to cut, and history doesn't punish it. `legal` counts the moves searched
                // here, all of which passed `is_legal` (INVARIANT 17).
                if !quiets_dropped
                    && best_score > -TB_WIN_IN_MAX_PLY
                    && (futile.is_some() || prune_limit.is_some_and(|limit| legal >= limit))
                {
                    quiets_dropped = true;
                    self.td.stats.count(if futile.is_some() {
                        Event::FutilityDrop
                    } else {
                        Event::LmpDrop
                    });
                    let raising = futile.filter(|&futility| futility > best_score);
                    let skipped;
                    (end, skipped) =
                        self.drop_quiets(ply, i..end, quiets, staged, excluded, raising.is_some());
                    // Fail-soft, as delta pruning (D-20): a skipped quiet could reach at most this.
                    if let Some(futility) = raising
                        && skipped
                    {
                        best_score = futility;
                    }
                    // No quiet is left for the picker to key or generate.
                    quiets = Quiets::Keyed;
                }
                // The list's first `i` moves are the order searched so far, with illegal and excluded
                // moves blanked out. The skipped quiets are gone from it.
                let m = loop {
                    let PlyMoves { list, keys } = &mut self.td.plies[ply];
                    let history = ordering::QuietHistory {
                        butterfly: &self.td.history,
                        continuation: &self.td.continuation,
                        contexts,
                    };
                    if i < end {
                        let (moves, keys) = (&mut list.as_mut_slice()[..end], &mut keys[..end]);
                        let picked =
                            ordering::pick_bulk(&self.pos, &history, moves, keys, i, &mut quiets);
                        if let Some(m) = picked {
                            let key = keys[i];
                            // A quiet futile at the depth it would be searched to. The picker takes
                            // quiets in history order, so every later one is futile too, and they
                            // all go together, this one included. The guards are the node's own.
                            if !quiets_dropped
                                && best_score > -TB_WIN_IN_MAX_PLY
                                && let Some(futility) = self.move_futile(
                                    m,
                                    key,
                                    depth,
                                    legal,
                                    alpha,
                                    pv_node,
                                    static_eval,
                                )
                            {
                                quiets_dropped = true;
                                self.td.stats.count(Event::MoveFutilityDrop);
                                (end, _) =
                                    self.drop_quiets(ply, i..end, quiets, staged, excluded, false);
                                best_score = best_score.max(futility);
                                continue;
                            }
                            break m;
                        }
                    } else if quiets != Quiets::Ungenerated {
                        break 'moves;
                    }
                    // The picker has reached the band below the killers: D-14's second stage.
                    quiets = Quiets::Keyed;
                    end = ordering::stage_quiets(&self.pos, &history, list, keys, staged);
                    self.td.stats.count(Event::QuietsGenerated);
                };
                // The singular search's excluded move: never searched, so blanked out.
                if m == excluded || !movegen::is_legal(&self.pos, &check_info, m) {
                    if m != excluded {
                        self.td.stats.count(Event::Illegal);
                    }
                    self.td.plies[ply].blank(i);
                    continue;
                }
                m
            };
            // Statistics only (INVARIANT 40): a move the picker took from the losing band.
            let losing = generated && ordering::is_losing_tactical(self.td.plies[ply].keys[i]);
            let window = if legal == 0 {
                Window::Full {
                    child_cut: !pv_node && !cut_node,
                }
            } else {
                let in_check = check_info.in_check();
                Window::Scout {
                    reduction: self
                        .late_move_reduction(m, depth, legal, pv_node, cut_node, in_check),
                    cut_node,
                }
            };
            // Only the table move is ever extended. It comes first, so its window is full.
            let extension = if Some(m) == tt_move { extension } else { 0 };
            let extended = depth + extension;
            self.double_extensions[ply + 1] =
                self.double_extensions[ply] + u8::from(extension >= 2);
            self.td.stats.count(Event::MoveSearched);
            let losing = losing.then(|| {
                (self.td.stats).enter(Context::LosingCapture, depth, pv_node, self.td.nodes)
            });
            let score = self.search_move(m, ply, extended, alpha, beta, window);
            if let Some(losing) = losing {
                self.td.stats.leave(losing, self.td.nodes, score > alpha);
            }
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
                        self.count_cutoff(legal, Some(m) == tt_move);
                        if ordering::is_quiet(m) {
                            // The quiets searched before it failed to cut: they pay for it.
                            self.td.killers.insert(ply, m);
                            let side = self.pos.side_to_move();
                            let tried = &self.td.plies[ply].list.as_slice()[..i];
                            self.td.history.update(side, m, tried, depth);
                            (self.td.continuation).update(contexts, &self.pos, m, tried, depth);
                        }
                        break;
                    }
                    alpha = score;
                }
            }
        }

        if legal == 0 {
            // A singular search whose excluded move is the only legal one: that move is
            // singular, so the search fails low.
            if singular_search {
                return alpha;
            }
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
        // INVARIANT 13: the table derives the bound from the original window. A singular
        // search's score is the node's without one move, so it is never stored.
        if !singular_search {
            self.td.stats.count(
                match (pv_node, best_score >= beta, best_score > alpha_orig) {
                    (true, true, _) => Event::PvFailHigh,
                    (true, false, true) => Event::PvExact,
                    (true, false, false) => Event::PvFailLow,
                    (false, true, _) if cut_node => Event::CutNodeFailHigh,
                    (false, false, _) if cut_node => Event::CutNodeFailLow,
                    (false, true, _) => Event::AllNodeFailHigh,
                    (false, false, _) => Event::AllNodeFailLow,
                },
            );
            self.train_correction(
                raw_eval,
                static_eval,
                best_move,
                best_score,
                depth,
                alpha_orig,
                beta,
            );
            self.shared.tt.store(
                key, ply, best_move, best_score, raw_eval, depth, alpha_orig, beta,
            );
        }
        best_score
    }

    /// Trains pawn correction history (S4) on a finished node out of check, whose `raw` and
    /// `corrected` evaluations were the node's, when its best move was quiet (or there was
    /// none) and the score is outside the mate and tablebase bands. A fail-high trains only if
    /// it is above the corrected evaluation, a fail-low only if below: each proves the
    /// correction too small in that direction, and nothing else.
    #[allow(
        clippy::too_many_arguments,
        reason = "the node's two evaluations, its result and its window, all read once"
    )]
    fn train_correction(
        &mut self,
        raw: Option<i32>,
        corrected: Option<i32>,
        best_move: Move,
        best_score: i32,
        depth: i32,
        alpha: i32,
        beta: i32,
    ) {
        let (Some(raw), Some(corrected)) = (raw, corrected) else {
            return;
        };
        let quiet = best_move == Move::NONE || ordering::is_quiet(best_move);
        // A fail-high at or below the corrected evaluation, or a fail-low at or above it, says
        // nothing about which way the correction is off.
        let uninformative = if best_score >= beta {
            best_score <= corrected
        } else {
            best_score <= alpha && best_score >= corrected
        };
        if quiet && !uninformative && best_score.abs() < TB_WIN_IN_MAX_PLY {
            self.td
                .pawn_correction
                .update(&self.pos, raw, best_score, depth);
        }
    }

    /// Quiescence (D-20): the fail-soft value of the position at `ply` under the window
    /// `(alpha, beta)`, resolving captures past the horizon.
    ///
    /// Out of check, the static evaluation stands pat as a lower bound, and only captures and
    /// queen promotions are tried, by [`movegen::tactical_key`], ties in generation order.
    /// Under-promotions are never tried. A capture is skipped when even winning its victim
    /// with the delta margin to spare can't reach alpha (delta pruning), and any move with
    /// SEE < 0 is skipped. In check there is no stand-pat: every evasion is searched, and with
    /// none the side to move is mated. No checks are generated (D-20's v1).
    ///
    /// The ply cap is the depth cap: at `MAX_PLY - 1` the static evaluation is returned, even
    /// in check. Quiescence never extends the principal variation.
    #[allow(
        clippy::too_many_lines,
        reason = "one node's steps in the order they run, with their statistics (INVARIANT 40)"
    )]
    fn qsearch(&mut self, ply: usize, mut alpha: i32, beta: i32) -> i32 {
        self.td.pv.clear_ply(ply);
        self.td.seldepth = self.td.seldepth.max(u32::try_from(ply).unwrap_or(u32::MAX));
        if self.should_abort() {
            return 0;
        }
        self.td.stats.count(Event::QEntered);
        if self.pos.halfmove_clock() >= FIFTY_MOVE_PLIES {
            return fifty_move_score(&self.pos, ply);
        }
        // Before the probe, as in `negamax`. Quiescence repeats only through quiet evasions.
        if self.is_drawn() || self.is_kpk_draw(ply) {
            return draw_score(ply);
        }
        if ply >= MAX_PLY - 1 {
            return self.evaluate(ply);
        }

        let pv_node = beta - alpha > 1;
        let tt_entry = self.shared.tt.probe(self.pos.key(), ply);
        if tt_entry.is_some() {
            self.td.stats.count(Event::QTtHit);
        }
        if let Some(hit) = tt_entry
            && !pv_node
            && hit.depth >= QSEARCH_DEPTH
            && cuts(&hit, alpha, beta)
        {
            self.td.stats.count(Event::QTtCut);
            return hit.score;
        }

        let check_info = CheckInfo::new(&self.pos);
        let in_check = check_info.in_check();
        let alpha_orig = alpha;
        let mut best_move = Move::NONE;
        let (mut best_score, stand_pat, raw_stand_pat) = if in_check {
            (-INFINITE, None, None)
        } else {
            // The table's raw evaluation if it has one, as in `negamax` (D-19), corrected for
            // the pawn structure (S4). The table keeps it raw.
            let raw = if let Some(raw) = tt_entry.and_then(|hit| hit.static_eval) {
                raw
            } else {
                self.td.stats.count(Event::QEvalComputed);
                self.evaluate(ply)
            };
            let static_eval = self.td.pawn_correction.correct(&self.pos, raw);
            alpha = alpha.max(static_eval);
            (static_eval, Some(static_eval), Some(raw))
        };

        // A stand-pat at or above beta is already the cutoff: straight to the store.
        if best_score < beta {
            let count = qsearch_moves(&self.pos, &check_info, &mut self.td.plies[ply]);

            let mut legal = 0;
            for i in 0..count {
                let PlyMoves { list, keys } = &mut self.td.plies[ply];
                let m = pick(&mut list.as_mut_slice()[..count], &mut keys[..count], i);
                if let Some(stand_pat) = stand_pat {
                    if let Some(futility) = self
                        .td
                        .delta_pruning
                        .then(|| {
                            let margin = self.td.params.delta_margin();
                            delta_pruned(&self.pos, m, stand_pat, alpha, margin)
                        })
                        .flatten()
                    {
                        // Fail-soft: the move could have reached at most this.
                        self.td.stats.count(Event::QDeltaSkipped);
                        best_score = best_score.max(futility);
                        continue;
                    }
                    if movegen::see(&self.pos, m) < 0 {
                        self.td.stats.count(Event::QSeeSkipped);
                        continue;
                    }
                }
                if !movegen::is_legal(&self.pos, &check_info, m) {
                    continue;
                }

                self.td.stats.count(Event::QMoveSearched);
                let undo = self.play(m, ply);
                self.td.stats.node(true);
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
                            self.td.stats.count(Event::QBetaCut);
                            break;
                        }
                        alpha = score;
                    }
                }
            }

            if in_check && legal == 0 {
                return mated(ply);
            }
        } else {
            self.td.stats.count(Event::QStandPatCut);
        }

        // INVARIANT 29, as in `negamax`.
        if self.aborted {
            return 0;
        }
        // INVARIANT 13: the table derives the bound from the original window.
        self.shared.tt.store(
            self.pos.key(),
            ply,
            best_move,
            best_score,
            raw_stand_pat,
            QSEARCH_DEPTH,
            alpha_orig,
            beta,
        );
        best_score
    }

    /// Whether the position, below the root, is a king-and-pawn ending D-33's bitbase calls a
    /// draw. A won one is searched as usual: nothing scores the position after promotion in
    /// the tablebase band, so a win scored there would keep the pawn from promoting.
    fn is_kpk_draw(&self, ply: usize) -> bool {
        ply > 0 && kpk::probe(&self.pos) == Some(false)
    }

    /// Generates the node's moves into its ply's list and keys them (D-15, D-21), returning
    /// how many there are and where the quiets stand. In check, that is every evasion. Otherwise
    /// it is D-14's first stage, the tactical moves with the table move and the killers
    /// ([`ordering::stage_tacticals`]), and the quiets wait until the picker reaches them. The
    /// table move, already shown pseudo-legal (INVARIANT 15), is keyed inside the list: a legal
    /// table move is always in it, evasions included (INVARIANT 12), so one that isn't would
    /// have failed `is_legal` anyway.
    fn generate_moves(
        &mut self,
        ply: usize,
        check_info: &CheckInfo,
        tt_move: Option<Move>,
        killers: [Move; 2],
    ) -> (usize, Quiets) {
        let PlyMoves { list, keys } = &mut self.td.plies[ply];
        if check_info.in_check() {
            self.td.stats.count(Event::EvasionsGenerated);
            movegen::evasions(&self.pos, check_info, list);
            ordering::score_moves(&self.pos, list.as_slice(), tt_move, killers, keys);
            (list.len(), Quiets::Unkeyed)
        } else {
            self.td.stats.count(Event::TacticalsGenerated);
            let end = ordering::stage_tacticals(&self.pos, list, keys, tt_move, killers);
            (end, Quiets::Ungenerated)
        }
    }

    /// Statistics only (INVARIANT 40): a beta cutoff by the `legal`-th move searched, the table
    /// move or not.
    fn count_cutoff(&mut self, legal: usize, by_tt_move: bool) {
        let stats = &mut self.td.stats;
        stats.count(Event::BetaCut);
        stats.count(match legal {
            0 | 1 => Event::CutAt1,
            2 => Event::CutAt2,
            3 | 4 => Event::CutAt3To4,
            _ => Event::CutAt5Plus,
        });
        if by_tt_move {
            stats.count(Event::CutByTtMove);
        }
    }

    /// The raw static evaluation of the position at `ply`, from that ply's accumulators: no
    /// table lookup and no correction. Every evaluation the search makes goes through here.
    fn evaluate(&self, ply: usize) -> i32 {
        eval::evaluate(self.shared.net, &self.pos, &self.td.accumulators[ply])
    }

    /// Whether the position below the root is drawn by repetition or insufficient material.
    /// Asked after the fifty-move check, which the key stack's history cap relies on: a node
    /// whose clock has reached a hundred never gets here.
    fn is_drawn(&self) -> bool {
        self.td.keys.is_repetition(self.pos.halfmove_clock()) || insufficient_material(&self.pos)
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
        let polled = due_to_poll(nodes);
        if polled {
            match self.role {
                Role::Single => {}
                Role::Main(helpers) => self.others = smp::published(helpers),
                Role::Helper(counter) => {
                    counter.publish(nodes);
                    counter.publish_tbhits(self.td.tbhits);
                }
            }
        }
        let mut abort = self
            .node_limit
            .is_some_and(|n| nodes.saturating_add(self.others) >= n);
        if polled {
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

/// Generates quiescence's moves into the ply's list, keeps the wanted ones at its front with
/// their ordering keys, and returns how many there are. In check, every evasion, keyed equally
/// so they keep generation order. Out of check, the captures and queen promotions, keyed by
/// [`movegen::tactical_key`]; under-promotions, capturing or not, are left out.
fn qsearch_moves(position: &Position, check_info: &CheckInfo, ply_moves: &mut PlyMoves) -> usize {
    let PlyMoves { list, keys } = ply_moves;
    if check_info.in_check() {
        movegen::evasions(position, check_info, list);
    } else {
        // `generate`'s tactical moves in its order, so ties keep the same generation order.
        movegen::generate_tacticals(position, list);
    }
    let moves = list.as_mut_slice();
    let mut count = 0;
    for index in 0..moves.len() {
        let m = moves[index];
        let wanted = check_info.in_check()
            || match m.promotion() {
                Some(kind) => kind == PieceKind::Queen,
                None => m.is_capture(),
            };
        if wanted {
            moves[count] = m;
            let key = if check_info.in_check() {
                0
            } else {
                movegen::tactical_key(position, m)
            };
            // Packed with its generation index, so ties keep generation order.
            keys[count] = ordering::pack(key, index);
            count += 1;
        }
    }
    count
}

/// Delta pruning (D-20): the futility value of the capture `m` if even winning its victim with
/// `margin` to spare (the `DeltaMargin` parameter) leaves it at or below `alpha`, so it needn't
/// be searched. Promotions are never pruned this way.
fn delta_pruned(
    position: &Position,
    m: Move,
    stand_pat: i32,
    alpha: i32,
    margin: i32,
) -> Option<i32> {
    if m.is_promotion() {
        return None;
    }
    let victim = movegen::captured_kind(position, m).map_or(0, |kind| SEE_VALUES[kind.index()]);
    let futility = stand_pat + victim + margin;
    (futility <= alpha).then_some(futility)
}

/// Reverse futility (D-22): the node's fail-soft value if its static evaluation beats beta
/// by `RfpMargin` per ply of `depth`, at most `RfpMaxDepth` deep. The value is
/// `static_eval - margin`, the lower bound the cut assumes, as delta pruning returns the bound
/// it assumes (D-20). Never with beta in a mate or tablebase band, where a static evaluation
/// proves nothing. The arithmetic is `i32` (INVARIANT 24).
fn reverse_futility(static_eval: i32, beta: i32, depth: i32, params: Params) -> Option<i32> {
    if depth > params.rfp_max_depth() || beta.abs() >= TB_WIN_IN_MAX_PLY {
        return None;
    }
    let bound = static_eval - params.rfp_margin() * depth;
    (bound >= beta).then_some(bound)
}

/// Futility (D-22): the most a quiet move at a node `depth` deep is assumed to gain over its
/// static evaluation, `static_eval + FutBase + FutMargin × depth`, or `None` deeper than
/// `FutMaxDepth`. The arithmetic is `i32` (INVARIANT 24).
fn futility(static_eval: i32, depth: i32, params: Params) -> Option<i32> {
    if depth > params.fut_max_depth() {
        return None;
    }
    Some(static_eval + params.fut_base() + params.fut_margin() * depth)
}

/// Futility pruning of one quiet move (D-22): [`futility`]'s value at the depth the move would be
/// searched to, `reduced`, plus a ply per `FutHistDiv` of `history`. `None` unless that estimate is
/// below `FutMoveDepth`. The arithmetic is `i32` (INVARIANT 24).
fn move_futility(static_eval: i32, reduced: i32, history: i32, params: Params) -> Option<i32> {
    let lmr_depth = (reduced + history / params.fut_hist_div()).max(0);
    (lmr_depth < params.fut_move_depth())
        .then(|| static_eval + params.fut_base() + params.fut_margin() * lmr_depth)
}

/// Singular extensions (D-22): the singular search's beta, `SeMargin` centipawns per ply of
/// `depth` below the table score. The arithmetic is `i32` (INVARIANT 24).
fn singular_beta(tt_score: i32, depth: i32, params: Params) -> i32 {
    tt_score - params.se_margin() * depth
}

/// Singular extensions (D-22): what a singular search's `score`, under the null window just below
/// `singular_beta`, says about a node under `beta`.
/// - Below `singular_beta`, no other move came near the table move: it is singular and is
///   extended a ply. At a non-PV node whose path has room for one more (`may_double`), a score
///   more than `SeDoubleMargin` below `singular_beta` extends it two plies (S6b).
/// - At or above `beta`, at a non-PV node and outside the mate and tablebase bands, another move
///   fails high even at the singular search's depth: the node is cut at that score (multicut,
///   S6a). A PV node is never cut this way, since it must return a principal variation.
/// - Otherwise nothing changes.
fn singular_verdict(
    score: i32,
    singular_beta: i32,
    beta: i32,
    pv_node: bool,
    may_double: bool,
    params: Params,
) -> Singular {
    if score < singular_beta {
        let double = !pv_node && may_double && score < singular_beta - params.se_double_margin();
        Singular::Extend(1 + i32::from(double))
    } else if !pv_node && score >= beta && score.abs() < TB_WIN_IN_MAX_PLY {
        Singular::Cut(score)
    } else {
        Singular::Extend(0)
    }
}

/// Internal iterative reductions (D-22): one ply off a node at least `IirMinDepth` deep that has
/// no table move, and none otherwise. The node stays at depth 1 or more, since `IirMinDepth` is
/// at least 2.
fn internal_iterative_reduction(depth: i32, has_tt_move: bool, params: Params) -> i32 {
    i32::from(!has_tt_move && depth >= params.iir_min_depth())
}

/// Late move pruning (D-22): how many legal moves a node `depth` deep searches before it skips
/// its remaining quiet moves, `max(1, LmpBase + LmpScale × depth² / 100)`, or `None` deeper than
/// `LmpMaxDepth`. The arithmetic is `i32` (INVARIANT 24).
fn late_move_limit(depth: i32, params: Params) -> Option<usize> {
    if depth > params.lmp_max_depth() {
        return None;
    }
    let limit = params.lmp_base() + params.lmp_scale() * depth * depth / 100;
    usize::try_from(limit.max(1)).ok()
}

/// Whether the side to move has a piece other than pawns and the king: null-move pruning's
/// zugzwang guard (D-22), read from D-10's incremental counts.
fn has_non_pawn_material(position: &Position) -> bool {
    let side = position.side_to_move();
    [
        PieceKind::Knight,
        PieceKind::Bishop,
        PieceKind::Rook,
        PieceKind::Queen,
    ]
    .into_iter()
    .any(|kind| position.count(side, kind) > 0)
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
    use crate::search::{Params, Signals, TranspositionTable};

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
            syzygy: None,
        };
        let mut td = ThreadData::new();
        td.accumulators[1].refresh(&NET, &position);
        let mut searcher = Searcher::new(&position, &[], &limits, shared, &mut td, Role::Single);
        searcher.negamax(1, depth, -INFINITE, INFINITE, false)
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
            syzygy: None,
        };
        let mut td = ThreadData::new();
        td.accumulators[1].refresh(&NET, &position);
        let static_eval = eval::evaluate(&NET, &position, &td.accumulators[1]);
        let (alpha, beta) = window.map_or((-INFINITE, INFINITE), |w| w(static_eval));
        let mut searcher = Searcher::new(&position, &[], &limits, shared, &mut td, Role::Single);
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
        // Kxd2 wins a pawn, SEE +100. The knight on a8 keeps it out of the KPK bitbase.
        let fen = "n3k3/8/8/8/8/8/3pK3/8 w - - 0 1";
        // Alpha 500 above the stand-pat: even +100 with the delta margin falls short. The score
        // is the fail-soft futility bound, not the stand-pat.
        let (score, static_eval, nodes) = quiesce(fen, Some(|e| (e + 500, e + 501)));
        assert_eq!(nodes, 0);
        assert_eq!(score, static_eval + 100 + Params::DEFAULT.delta_margin());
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
            syzygy: None,
        };
        let mut td = ThreadData::new();
        let result = crate::search::search(&position, &[], &limits, shared, &mut td, |_| {});
        assert_ne!(result.best.to_string(), "d1d5");
    }

    #[test]
    fn terminal_nodes_score_mate_stalemate_and_dead_positions() {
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
            // Dead positions: a lone knight, bishops on one colour.
            ("4k3/8/8/8/8/8/3n4/4K3 w - - 0 1", draw_score(1)),
            ("4kb2/8/8/8/8/8/8/2B1K3 w - - 0 1", draw_score(1)),
        ];
        for (fen, expected) in cases {
            assert_eq!(value(fen, 2), expected, "{fen}");
        }
    }

    #[test]
    fn futility_needs_a_shallow_node() {
        let params = Params::default();
        let (base, margin) = (params.fut_base(), params.fut_margin());
        for depth in 1..=params.fut_max_depth() {
            for eval in [-300, 0, 120] {
                let expected = eval + base + margin * depth;
                assert_eq!(
                    futility(eval, depth, params),
                    Some(expected),
                    "depth {depth}"
                );
            }
        }
        assert_eq!(futility(0, params.fut_max_depth() + 1, params), None);
    }

    #[test]
    fn internal_iterative_reduction_needs_depth_and_no_table_move() {
        let params = Params::default();
        let min = params.iir_min_depth();
        let cases = [
            (min - 1, false, 0),
            (min, false, 1),
            (min + 5, false, 1),
            (min, true, 0),
            (min + 5, true, 0),
        ];
        for (depth, has_tt_move, expected) in cases {
            assert_eq!(
                internal_iterative_reduction(depth, has_tt_move, params),
                expected,
                "depth {depth}, table move {has_tt_move}"
            );
        }
    }

    #[test]
    fn a_node_without_a_table_move_is_searched_a_ply_shallower() {
        // The depth the table holds for the node after each search: the node's own store, from
        // a fresh table, then again with the table's move from the first search in hand.
        let stored_depths = |reducing| {
            let position = fen::parse(crate::bench::POSITIONS[0]).unwrap();
            let (signals, tt, limits) = (
                Signals::new(),
                TranspositionTable::new(1),
                Limits::default(),
            );
            let shared = Shared {
                signals: &signals,
                tt: &tt,
                net: &NET,
                syzygy: None,
            };
            let mut td = ThreadData::new();
            td.internal_iterative_reductions = reducing;
            td.accumulators[1].refresh(&NET, &position);
            let mut searcher =
                Searcher::new(&position, &[], &limits, shared, &mut td, Role::Single);
            let depth = Params::default().iir_min_depth();
            [(); 2].map(|()| {
                searcher.negamax(1, depth, -INFINITE, INFINITE, false);
                tt.probe(position.key(), 1).unwrap().depth
            })
        };
        let depth = Params::default().iir_min_depth();
        assert_eq!(stored_depths(true), [depth - 1, depth]);
        assert_eq!(stored_depths(false), [depth, depth]);
    }

    #[test]
    fn a_quiet_is_futile_at_its_own_depth() {
        let params = Params::default();
        let (base, margin) = (params.fut_base(), params.fut_margin());
        let (limit, div) = (params.fut_move_depth(), params.fut_hist_div());
        let value = |lmr_depth: i32| Some(base + margin * lmr_depth);
        // (depth after the reduction, history, expected value over the static evaluation)
        let cases = [
            (3, 0, value(3)),
            // History moves the estimate by whole plies, and never below 0.
            (3, div, value(4)),
            (3, div - 1, value(3)),
            (3, -div, value(2)),
            (0, -3 * div, value(0)),
            (-2, 0, value(0)),
            // At the limit or past it, the move is always tried.
            (limit - 1, 0, value(limit - 1)),
            (limit, 0, None),
            (limit - 1, div, None),
            (limit, -div, value(limit - 1)),
        ];
        for (reduced, history, expected) in cases {
            assert_eq!(
                move_futility(0, reduced, history, params),
                expected,
                "{reduced} {history}"
            );
        }
    }

    #[test]
    fn singular_beta_scales_with_depth() {
        let params = Params::default();
        let margin = params.se_margin();
        for (score, depth) in [(0, 8), (150, 8), (-40, 12), (300, 16)] {
            assert_eq!(singular_beta(score, depth, params), score - margin * depth);
        }
    }

    /// `fen` searched at ply 1 to `SeMinDepth`, to fill the table, then tested for a singular
    /// extension against the entry it left: `(extension, entry before, entry after)`.
    fn singular(fen: &str) -> (i32, TtHit, TtHit) {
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
            syzygy: None,
        };
        let mut td = ThreadData::new();
        td.accumulators[1].refresh(&NET, &position);
        let mut searcher = Searcher::new(&position, &[], &limits, shared, &mut td, Role::Single);
        let depth = Params::default().se_min_depth();
        searcher.root_depth = depth;
        searcher.negamax(1, depth, -INFINITE, INFINITE, false);
        let before = tt.probe(position.key(), 1).unwrap();
        let tt_move = before.best_move(&position);
        // Under the full window, which no singular search can cut.
        let verdict = searcher.singular(1, depth, INFINITE, true, false, Some(before).zip(tt_move));
        let Singular::Extend(extension) = verdict else {
            panic!("{fen}: {verdict:?} under the full window");
        };
        (extension, before, tt.probe(position.key(), 1).unwrap())
    }

    #[test]
    fn only_a_move_far_better_than_the_rest_is_singular() {
        for (fen, expected) in [
            // Rxd5 wins the queen. Every other move leaves White a rook against a queen.
            ("4k3/8/8/3q4/8/8/8/3RK3 w - - 0 1", 1),
            // The halfmove clock at 99 and no mate in one: every move reaches the fifty-move
            // draw, so every alternative scores exactly the table move's 0. (The opening position
            // stood here until k1m-80, which rates White's best first move more than SeMargin x
            // depth above the rest; whether it does is the net's opinion, not the search's.)
            ("4k3/8/8/8/8/8/8/R3K3 w - - 99 80", 0),
        ] {
            let (extension, before, after) = singular(fen);
            assert_eq!(extension, expected, "{fen}");
            // The singular search never stores: the node's entry is as the search left it.
            assert_eq!(before, after, "{fen}");
        }
    }

    #[test]
    fn a_singular_search_extends_cuts_or_leaves_the_node() {
        let params = Params::default();
        let (singular_beta, beta) = (100, 140);
        // (score, PV node, expected)
        let cases = [
            // Below the singular beta: the table move is singular.
            (99, false, Singular::Extend(1)),
            (99, true, Singular::Extend(1)),
            (-MATE_IN_MAX_PLY, false, Singular::Extend(1)),
            // Between the singular beta and beta: nothing.
            (100, false, Singular::Extend(0)),
            (139, false, Singular::Extend(0)),
            // At or above beta: multicut, at the singular search's score, off the PV only.
            (140, false, Singular::Cut(140)),
            (250, false, Singular::Cut(250)),
            (250, true, Singular::Extend(0)),
            // A mate or tablebase score from the reduced search proves nothing about the node.
            (MATE_IN_MAX_PLY, false, Singular::Extend(0)),
            (TB_WIN_IN_MAX_PLY, false, Singular::Extend(0)),
            (
                TB_WIN_IN_MAX_PLY - 1,
                false,
                Singular::Cut(TB_WIN_IN_MAX_PLY - 1),
            ),
        ];
        for (score, pv_node, expected) in cases {
            // Too close to the singular beta to double, or with no doubles left on the path.
            let may_double = score >= singular_beta - params.se_double_margin();
            assert_eq!(
                singular_verdict(score, singular_beta, beta, pv_node, may_double, params),
                expected,
                "{score} {pv_node}"
            );
        }

        // Double extensions (S6b): a non-PV node, far enough below the singular beta, with room
        // on the path.
        let far = singular_beta - params.se_double_margin() - 1;
        // (score, PV node, room on the path, expected)
        let cases = [
            (far, false, true, Singular::Extend(2)),
            (far, true, true, Singular::Extend(1)),
            (far, false, false, Singular::Extend(1)),
            (far + 1, false, true, Singular::Extend(1)),
        ];
        for (score, pv_node, may_double, expected) in cases {
            assert_eq!(
                singular_verdict(score, singular_beta, beta, pv_node, may_double, params),
                expected,
                "{score} {pv_node} {may_double}"
            );
        }
    }

    #[test]
    fn late_move_limit_grows_with_depth() {
        let params = Params::default();
        for (depth, expected) in [(1, Some(6)), (2, Some(9)), (3, Some(15)), (6, Some(48))] {
            assert_eq!(late_move_limit(depth, params), expected, "depth {depth}");
        }
        assert_eq!(late_move_limit(params.lmp_max_depth() + 1, params), None);
    }

    #[cfg(feature = "tune")]
    #[test]
    fn late_move_limit_is_at_least_one() {
        let index = |name: &str| {
            crate::search::REGISTRY
                .iter()
                .position(|p| p.name == name)
                .unwrap()
        };
        let mut params = Params::default();
        params.set(index("LmpBase"), 1);
        params.set(index("LmpScale"), 25);
        assert_eq!(late_move_limit(1, params), Some(1));
    }

    #[test]
    fn reverse_futility_cuts_only_past_its_margin() {
        let params = Params::default();
        let (depth_limit, margin) = (params.rfp_max_depth(), params.rfp_margin());
        let beta = 50;
        for depth in 1..=depth_limit {
            let eval = beta + margin * depth;
            // Exactly at the margin: cut, at the bound the cut assumes.
            assert_eq!(reverse_futility(eval, beta, depth, params), Some(beta));
            assert_eq!(
                reverse_futility(eval + 37, beta, depth, params),
                Some(beta + 37)
            );
            // One centipawn short: no cut.
            assert_eq!(reverse_futility(eval - 1, beta, depth, params), None);
        }
        // Too deep, however good the evaluation.
        assert_eq!(
            reverse_futility(MATE_IN_MAX_PLY - 1, beta, depth_limit + 1, params),
            None
        );
        // Beta in a mate or tablebase band: a static evaluation proves nothing.
        for beta in [
            TB_WIN_IN_MAX_PLY,
            -TB_WIN_IN_MAX_PLY,
            MATE_IN_MAX_PLY,
            -MATE_IN_MAX_PLY,
        ] {
            assert_eq!(reverse_futility(INFINITE, beta, 1, params), None);
        }
    }
}
