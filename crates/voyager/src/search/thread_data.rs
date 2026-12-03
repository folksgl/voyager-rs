//! Per-thread search state (D-24): everything a search thread owns and doesn't share.
//!
//! `ThreadData` lives on the heap, so D-18's 128 KB PV table and D-25's half-megabyte
//! accumulator stack never sit on a search stack that D-15's per-ply move lists have already
//! filled (INVARIANT 14, INVARIANT 25).
//!
//! It also holds D-21's ordering state: butterfly history, which carries over from one search
//! to the next, and the killers, which don't. And D-23's repetition key stack, rebuilt from the
//! game's history at the start of every search.

use super::MAX_PLY;
use super::Params;
use super::correction::PawnCorrection;
use super::ordering::{ButterflyHistory, ContinuationHistory, Killers, Packed};
use super::reductions::Reductions;
use super::repetition::KeyStack;
use super::stats::Stats;
use crate::eval::{Accumulators, RefreshCache};
use crate::movegen::{Move, MoveList};

/// The triangular principal-variation table (D-18): one row per ply, `MAX_PLY` moves wide,
/// in one flat heap allocation.
pub(crate) struct PvTable {
    /// Row `ply` starts at `ply * MAX_PLY`.
    moves: Box<[Move]>,
    /// How many moves of each row are meaningful.
    len: [usize; MAX_PLY],
}

impl PvTable {
    /// An empty table. The rows are allocated directly on the heap and never built on the
    /// stack.
    fn new() -> Self {
        Self {
            moves: vec![Move::NONE; MAX_PLY * MAX_PLY].into_boxed_slice(),
            len: [0; MAX_PLY],
        }
    }

    /// Empties every row.
    fn clear(&mut self) {
        self.len = [0; MAX_PLY];
    }

    /// Empties row `ply`, on entry to a node at that ply.
    pub(crate) const fn clear_ply(&mut self, ply: usize) {
        self.len[ply] = 0;
    }

    /// Sets row `ply` to `m` followed by row `ply + 1`, the child's principal variation.
    pub(crate) fn update(&mut self, ply: usize, m: Move) {
        let child_len = if ply + 1 < MAX_PLY {
            self.len[ply + 1].min(MAX_PLY - 1)
        } else {
            0
        };
        let (head, child) = self.moves.split_at_mut((ply + 1) * MAX_PLY);
        let row = &mut head[ply * MAX_PLY..];
        row[0] = m;
        row[1..=child_len].copy_from_slice(&child[..child_len]);
        self.len[ply] = child_len + 1;
    }

    /// Row `ply`: the principal variation from that ply.
    pub(crate) fn line(&self, ply: usize) -> &[Move] {
        let start = ply * MAX_PLY;
        &self.moves[start..start + self.len[ply]]
    }
}

/// One ply's moves and their ordering keys (D-15). A node generates into `list`, keys the moves
/// into `keys` index for index, and the picker reorders both in place, so a node zeroes and
/// copies nothing. Each ply has its own: a node's moves stay put while its children search.
pub(crate) struct PlyMoves {
    /// The node's moves as generated, then in the order the picker leaves them.
    pub(crate) list: MoveList,
    /// The packed ordering key of each move in `list`, at the same index.
    pub(crate) keys: [Packed; MoveList::CAPACITY],
}

impl PlyMoves {
    /// An empty list.
    const fn new() -> Self {
        Self {
            list: MoveList::new(),
            keys: [0; MoveList::CAPACITY],
        }
    }

    /// Blanks out move `i`: one the node didn't search (illegal, excluded or pruned). History
    /// reads the moves searched before a cutoff and skips blanks.
    pub(crate) fn blank(&mut self, i: usize) {
        self.list.as_mut_slice()[i] = Move::NONE;
    }
}

/// One search thread's private state. Built with [`ThreadData::new`], which returns it boxed.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent switch per pruning technique, for tests to turn off"
)]
pub struct ThreadData {
    /// The principal variation.
    pub(crate) pv: PvTable,
    /// The NNUE accumulator stack (D-25): entry `ply` describes the position at that ply. The
    /// search refreshes entry 0 at the root and fills each child's entry from its parent's
    /// as it makes a move. Unmaking needs nothing: the parent's entry is untouched.
    pub(crate) accumulators: Box<[Accumulators]>,
    /// The accumulator refresh cache (D-25), which turns a king move's refresh into an update
    /// from the last position refreshed with the king in the same slot.
    pub(crate) refresh_cache: RefreshCache,
    /// The move list of every ply, `MAX_PLY + 1` of them (D-15). Allocated once, with the
    /// thread, so the search allocates nothing (INVARIANT 20).
    pub(crate) plies: Box<[PlyMoves]>,
    /// Nodes searched in the current search. Counts only moves that passed `is_legal`
    /// (INVARIANT 10).
    pub(crate) nodes: u64,
    /// Successful tablebase probes in the current search (S7.4).
    pub(crate) tbhits: u64,
    /// The deepest ply reached in the current search.
    pub(crate) seldepth: u32,
    /// Whether quiescence delta-prunes (D-20). Always on in play. Off, quiescence's value no
    /// longer depends on its window, which is what lets a test compare the search against a
    /// full-width reference. The margin itself is a registered parameter.
    pub(crate) delta_pruning: bool,
    /// Whether the main search prunes by mate distance (D-22). Always on in play. It never
    /// changes a search's value, only its tree, and a test turns it off to check exactly that.
    pub(crate) mate_distance_pruning: bool,
    /// Whether the main search prunes with a null move (D-22). Always on in play. Unlike
    /// mate-distance pruning, it can change a search's value, which is why the minimax test
    /// turns it off.
    pub(crate) null_move_pruning: bool,
    /// Whether the main search prunes by reverse futility (D-22). Always on in play. Like null
    /// move, it can change a search's value, so the minimax test turns it off.
    pub(crate) reverse_futility_pruning: bool,
    /// Whether the main search reduces late quiet moves (D-22). Always on in play. It can
    /// change a search's value, so the minimax test turns it off.
    pub(crate) late_move_reductions: bool,
    /// Whether late move reductions are larger at expected cut nodes (D-22). Always on in play. It
    /// can change a search's value, so the minimax test turns it off.
    pub(crate) cut_node_reductions: bool,
    /// Whether the main search skips late quiet moves at shallow depth (D-22). Always on in
    /// play. It can change a search's value, so the minimax test turns it off.
    pub(crate) late_move_pruning: bool,
    /// Whether the main search skips quiet moves at a shallow node too far below alpha to
    /// reach it (D-22). Always on in play. It can change a search's value, so the minimax test
    /// turns it off.
    pub(crate) futility_pruning: bool,
    /// Whether the main search reduces a node with no table move by a ply (D-22). Always on in
    /// play. It can change a search's value, so the minimax test turns it off.
    pub(crate) internal_iterative_reductions: bool,
    /// Whether the main search extends a singular table move by a ply (D-22). Always on in
    /// play. It can change a search's value, so the minimax test turns it off.
    pub(crate) singular_extensions: bool,
    /// Whether pruning reads whether the position is improving (D-22). Always on in play. It can
    /// change a search's value, so the minimax test turns it off.
    pub(crate) improving: bool,
    /// Butterfly history (D-21), learned across searches until `ucinewgame`.
    pub(crate) history: ButterflyHistory,
    /// Pawn correction history (D-22, S4), learned across searches until `ucinewgame`.
    pub(crate) pawn_correction: PawnCorrection,
    /// Continuation history (D-21, S3), learned across searches until `ucinewgame`.
    pub(crate) continuation: ContinuationHistory,
    /// The [`piece_to`](super::ordering::piece_to) of the move played at each ply of the
    /// current path, or `None` for a null move: continuation history's contexts (S3).
    pub(crate) played: Box<[Option<usize>]>,
    /// The corrected static evaluation of each ply's node on the current path, or [`NO_EVAL`] in
    /// check (D-22). A node writes its own before it searches a child, so it reads only its
    /// ancestors'.
    pub(crate) static_evals: Box<[i32]>,
    /// Two killer moves per ply (D-21), forgotten at every new search.
    pub(crate) killers: Killers,
    /// The game's keys before the root and the search path's below it (D-23). Each search
    /// resets it from the game, so neither a new search nor `ucinewgame` needs to clear it.
    pub(crate) keys: KeyStack,
    /// The search parameters (D-36): the defaults, unless a `tune` build's `setoption`
    /// changed them. `control` sets them before every search.
    pub(crate) params: Params,
    /// Late move reductions' table, rebuilt from [`Self::params`] at every new search.
    pub(crate) reductions: Reductions,
    /// The current search's statistics, reset with the node count (D-39's `stats` build).
    /// Without the feature they are zero-sized and record nothing. Nothing in the search reads
    /// them (INVARIANT 40).
    pub(crate) stats: Stats,
}

/// [`ThreadData::static_evals`]' mark for a node in check, which has no static evaluation.
pub(crate) const NO_EVAL: i32 = i32::MIN;

impl ThreadData {
    /// Fresh per-thread state, on the heap (INVARIANT 14).
    #[must_use]
    pub fn new() -> Box<Self> {
        Box::new(Self {
            pv: PvTable::new(),
            accumulators: vec![Accumulators::default(); MAX_PLY + 1].into_boxed_slice(),
            refresh_cache: RefreshCache::new(),
            plies: (0..=MAX_PLY).map(|_| PlyMoves::new()).collect(),
            nodes: 0,
            tbhits: 0,
            seldepth: 0,
            delta_pruning: true,
            mate_distance_pruning: true,
            null_move_pruning: true,
            reverse_futility_pruning: true,
            late_move_reductions: true,
            cut_node_reductions: true,
            late_move_pruning: true,
            futility_pruning: true,
            internal_iterative_reductions: true,
            singular_extensions: true,
            improving: true,
            history: ButterflyHistory::new(),
            pawn_correction: PawnCorrection::new(),
            continuation: ContinuationHistory::new(),
            played: vec![None; MAX_PLY + 1].into_boxed_slice(),
            static_evals: vec![NO_EVAL; MAX_PLY + 1].into_boxed_slice(),
            killers: Killers::new(),
            keys: KeyStack::new(),
            params: Params::DEFAULT,
            reductions: Reductions::new(Params::DEFAULT),
            stats: Stats::new(),
        })
    }

    /// Resets the per-search counters, the PV and the killers: a killer from the last search
    /// would sit at the wrong ply. Butterfly history is learned state and carries over from
    /// one search to the next. Rebuilds the reduction table from the parameters.
    pub(crate) fn new_search(&mut self) {
        // `control` may have changed the parameters since the last search.
        self.reductions = Reductions::new(self.params);
        self.pv.clear();
        self.killers.clear();
        self.nodes = 0;
        self.tbhits = 0;
        self.seldepth = 0;
        self.stats.clear();
    }

    /// Forgets everything, including learned state. `ucinewgame` does this (INVARIANT 30).
    pub fn clear(&mut self) {
        self.new_search();
        self.history.clear();
        self.pawn_correction.clear();
        self.continuation.clear();
    }

    /// Nodes searched in the current search.
    #[must_use]
    pub const fn nodes(&self) -> u64 {
        self.nodes
    }

    /// The deepest ply reached in the current search.
    #[must_use]
    pub const fn seldepth(&self) -> u32 {
        self.seldepth
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Color;

    fn mv(token: &str) -> Move {
        token.parse().unwrap()
    }

    #[test]
    fn pv_rows_extend_the_child_line() {
        let mut td = ThreadData::new();
        let pv = &mut td.pv;
        pv.clear_ply(2);
        pv.update(2, mv("g1f3"));
        pv.update(1, mv("e7e5"));
        pv.update(0, mv("e2e4"));
        assert_eq!(pv.line(0), &[mv("e2e4"), mv("e7e5"), mv("g1f3")]);
        assert_eq!(pv.line(1), &[mv("e7e5"), mv("g1f3")]);

        // A new best move at ply 1 with an empty child row truncates the line beneath it.
        pv.clear_ply(2);
        pv.update(1, mv("c7c5"));
        pv.update(0, mv("e2e4"));
        assert_eq!(pv.line(0), &[mv("e2e4"), mv("c7c5")]);
    }

    #[test]
    fn the_last_ply_has_no_child() {
        let mut td = ThreadData::new();
        td.pv.update(MAX_PLY - 1, mv("a2a3"));
        assert_eq!(td.pv.line(MAX_PLY - 1), &[mv("a2a3")]);
    }

    #[test]
    fn clearing_resets_counters_pv_and_ordering_state() {
        let mut td = ThreadData::new();
        let quiet = mv("g1f3");
        td.nodes = 7;
        td.seldepth = 3;
        td.pv.update(0, mv("e2e4"));
        td.killers.insert(4, quiet);
        td.history.update(Color::White, quiet, &[], 5);
        let learned = td.history.get(Color::White, quiet);
        assert!(learned > 0);

        // A new search forgets the killers but keeps the history.
        td.new_search();
        assert_eq!((td.nodes(), td.seldepth()), (0, 0));
        assert_eq!(td.pv.line(0), &[] as &[Move]);
        assert_eq!(td.killers.get(4), [Move::NONE; 2]);
        assert_eq!(td.history.get(Color::White, quiet), learned);

        // `ucinewgame` forgets both (INVARIANT 30).
        td.killers.insert(4, quiet);
        td.clear();
        assert_eq!(td.killers.get(4), [Move::NONE; 2]);
        assert_eq!(td.history.get(Color::White, quiet), 0);
    }
}
