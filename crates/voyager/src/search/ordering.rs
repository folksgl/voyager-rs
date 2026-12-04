//! Move ordering for the main search (D-21): the table move, winning captures, killers,
//! quiets by history, losing captures, and under-promotions last. A quiet's history is its
//! butterfly entry plus its continuation-history entries after the moves one and two plies
//! before it (S3), read through [`QuietHistory`].
//!
//! The primitives come from [`movegen`]: [`movegen::see`] partitions the tactical moves (a
//! capture or a promotion) into winning (SEE ≥ 0) and losing, and [`movegen::tactical_key`]
//! orders each part. SEE never filters a move here: a losing capture is still searched, after
//! the quiets. Filtering is quiescence's (D-20).
//!
//! History is learned state, so it lives in the thread's [`ThreadData`](super::ThreadData)
//! (D-24) next to the killers. One scale governs every history update (INVARIANT 22):
//! [`history_bonus`], applied through a gravity formula that keeps every entry within
//! [`HISTORY_MAX`] of zero.

use super::MAX_PLY;
use crate::board::{Color, PieceKind, Position};
use crate::movegen::{self, Move, MoveList};

/// The bound on a butterfly-history entry's magnitude. Gravity keeps every entry within
/// `±HISTORY_MAX` (CONSTANTS, D-21). A `tune` parameter from stage 6.
pub(crate) const HISTORY_MAX: i32 = 16_384;

/// The largest bonus one update can apply (CONSTANTS, D-21). A `tune` parameter from stage 6.
const HISTORY_BONUS_MAX: i32 = 1_536;

/// The ordering key of the table move: above every other band.
const TT_MOVE: i32 = 1 << 30;

/// The base of the winning-tactical band (SEE ≥ 0), plus [`movegen::tactical_key`]. Every
/// tactical move starts here unchecked, and [`pick_bulk`] checks its SEE when it reaches it.
const GOOD_TACTICAL: i32 = 1 << 28;

/// The key of the second killer. The first is one higher.
const KILLER: i32 = 1 << 27;

/// The base of the losing-tactical band (SEE < 0), plus [`movegen::tactical_key`]. Below
/// every quiet, whose keys are history values.
const BAD_TACTICAL: i32 = -(1 << 28);

/// The key of every under-promotion, capturing or not: last.
const UNDER_PROMOTION: i32 = -(1 << 29);

/// The key a quiet other than the killers starts with, inside the history band. It never
/// decides anything: while a key at or above [`KILLER`] remains it can't be picked, and the
/// first time none does, [`pick_bulk`] keys every quiet left from history before picking.
/// So a node that cuts before its quiets never reads their history.
const QUIET_UNKEYED: i32 = 0;

/// An ordering key packed with the move's place in generation order: the key times 256, plus
/// `255 − index`. Every packed key in a list is distinct, so the highest is unique, and of two
/// moves with the same key the earlier generated packs higher, which is D-21's tie rule. A
/// pick's choice then depends only on which moves are left, not on where they sit, so the
/// picker swaps the best move into place instead of shifting the others (INVARIANT 11).
pub(crate) type Packed = i64;

/// `key` packed for the move generated `index`th ([`Packed`]).
// `index` is below a move list's capacity, 256, so the cast is exact.
#[allow(clippy::cast_possible_wrap)]
pub(crate) fn pack(key: i32, index: usize) -> Packed {
    debug_assert!(index < MoveList::CAPACITY, "generation index {index}");
    i64::from(key) * 256 + (255 - index as i64)
}

/// The lowest packed key with key `key`: a packed key is below it exactly when its own key is
/// below `key`.
fn floor(key: i32) -> Packed {
    i64::from(key) * 256
}

/// `packed` with its key replaced by `key`, keeping its place in generation order.
fn rekey(packed: Packed, key: i32) -> Packed {
    floor(key) | (packed & 0xFF)
}

/// Whether `packed` is in the losing-tactical band: a capture or promotion with SEE < 0. Read at
/// a move's index after the pick, when [`pick_bulk`] has checked its SEE. The band is
/// [`BAD_TACTICAL`] plus a tactical key, far below every history value and above
/// [`UNDER_PROMOTION`].
pub(super) fn is_losing_tactical(packed: Packed) -> bool {
    (floor(BAD_TACTICAL)..floor(BAD_TACTICAL / 2)).contains(&packed)
}

/// The history score a picked quiet's key holds, or `None` for the table move and the killers,
/// whose keys hold none. Only for a quiet: read at its index after the pick.
pub(super) fn quiet_history(packed: Packed) -> Option<i32> {
    (packed < floor(KILLER))
        .then(|| i32::try_from(packed >> 8).ok())
        .flatten()
}

/// The history bonus for a cutoff found at `depth` (INVARIANT 22): `16 × depth²`, capped at
/// [`HISTORY_BONUS_MAX`]. A move that failed to cut is penalized by the same amount.
pub(crate) fn history_bonus(depth: i32) -> i32 {
    let depth = depth.clamp(0, 255);
    (16 * depth * depth).min(HISTORY_BONUS_MAX)
}

/// Moves `entry` by `bonus`, scaled down as the entry nears [`HISTORY_MAX`] in the bonus's
/// direction. The only code that writes a history entry: as long as `|bonus| ≤ HISTORY_MAX`,
/// the entry stays within `±HISTORY_MAX`.
fn gravity(entry: &mut i32, bonus: i32) {
    *entry += bonus - *entry * bonus.abs() / HISTORY_MAX;
}

/// Whether `m` is quiet for ordering: neither a capture nor a promotion. Castling is quiet;
/// en passant is a capture.
pub(crate) const fn is_quiet(m: Move) -> bool {
    !m.is_capture() && !m.is_promotion()
}

/// Butterfly history (D-21), indexed `[side][from][to]` (INVARIANT 22): how often each quiet
/// move has caused a cutoff, by the side that played it.
pub(crate) struct ButterflyHistory {
    /// Row `side × 64 + from`, then column `to`. On the heap, like the PV table.
    table: Box<[[i32; 64]]>,
}

impl ButterflyHistory {
    /// An empty table: every entry 0.
    pub(crate) fn new() -> Self {
        Self {
            table: vec![[0; 64]; 2 * 64].into_boxed_slice(),
        }
    }

    /// Sets every entry back to 0.
    pub(crate) fn clear(&mut self) {
        self.table.fill([0; 64]);
    }

    /// `m`'s entry for `side`.
    pub(crate) fn get(&self, side: Color, m: Move) -> i32 {
        self.table[Self::row(side, m)][usize::from(m.to().index())]
    }

    /// The quiet `cut` caused a cutoff at `depth`, after the moves in `tried` were searched
    /// at the same node and failed to. `cut` gains [`history_bonus`], and each quiet in
    /// `tried` loses it. Anything else in `tried`, including [`Move::NONE`], is skipped.
    pub(crate) fn update(&mut self, side: Color, cut: Move, tried: &[Move], depth: i32) {
        let bonus = history_bonus(depth);
        gravity(self.entry_mut(side, cut), bonus);
        for &m in tried {
            if m != Move::NONE && m != cut && is_quiet(m) {
                gravity(self.entry_mut(side, m), -bonus);
            }
        }
    }

    fn entry_mut(&mut self, side: Color, m: Move) -> &mut i32 {
        &mut self.table[Self::row(side, m)][usize::from(m.to().index())]
    }

    fn row(side: Color, m: Move) -> usize {
        side.index() * 64 + usize::from(m.from().index())
    }
}

/// The moving piece and destination of `m` in `position`, before `m` is made: a row or column
/// of [`ContinuationHistory`], `piece × 64 + to`, with `piece` the colour and kind together in
/// `0..12`.
pub(crate) fn piece_to(position: &Position, m: Move) -> usize {
    let piece = position
        .piece_at(m.from())
        .map_or(0, |p| p.color.index() * 6 + p.kind.index());
    piece * 64 + usize::from(m.to().index())
}

/// The number of [`piece_to`] values.
const PIECE_TO: usize = 12 * 64;

/// Continuation history (D-21, S3), indexed `[previous piece_to][piece_to]`: how often a quiet
/// has cut after a given move one or two plies before it. One table serves both distances.
/// It shares butterfly history's bonus and gravity (INVARIANT 22).
pub(crate) struct ContinuationHistory {
    /// Row: the earlier move's [`piece_to`]. Column: the quiet's. On the heap, about 2.4 MB.
    table: Box<[[i32; PIECE_TO]]>,
}

impl ContinuationHistory {
    /// An empty table: every entry 0.
    pub(crate) fn new() -> Self {
        Self {
            table: vec![[0; PIECE_TO]; PIECE_TO].into_boxed_slice(),
        }
    }

    /// Sets every entry back to 0.
    pub(crate) fn clear(&mut self) {
        self.table.fill([0; PIECE_TO]);
    }

    /// The entry for a quiet with `piece_to` after the earlier move `context`, or 0 without one
    /// (the root, or a null move).
    fn get(&self, context: Option<usize>, piece_to: usize) -> i32 {
        context.map_or(0, |row| self.table[row][piece_to])
    }

    /// The quiet `cut` caused a cutoff at `depth` in `position`, after the moves in `tried`
    /// failed to: for each known context, `cut` gains [`history_bonus`] and each quiet in
    /// `tried` loses it, as [`ButterflyHistory::update`] does.
    pub(crate) fn update(
        &mut self,
        contexts: [Option<usize>; 2],
        position: &Position,
        cut: Move,
        tried: &[Move],
        depth: i32,
    ) {
        let bonus = history_bonus(depth);
        for row in contexts.into_iter().flatten() {
            gravity(&mut self.table[row][piece_to(position, cut)], bonus);
            for &m in tried {
                if m != Move::NONE && m != cut && is_quiet(m) {
                    gravity(&mut self.table[row][piece_to(position, m)], -bonus);
                }
            }
        }
    }
}

/// What orders the quiets at one node: butterfly history plus continuation history after the
/// moves one and two plies before (S3). Each part stays within `±HISTORY_MAX`, so the sum stays
/// inside the quiet band, between the killers and the losing captures.
#[derive(Clone, Copy)]
pub(crate) struct QuietHistory<'a> {
    /// Butterfly history.
    pub(crate) butterfly: &'a ButterflyHistory,
    /// Continuation history.
    pub(crate) continuation: &'a ContinuationHistory,
    /// The [`piece_to`] of the moves one and two plies before the node, if known.
    pub(crate) contexts: [Option<usize>; 2],
}

impl QuietHistory<'_> {
    /// The quiet `m`'s history score in `position`.
    fn get(&self, position: &Position, m: Move) -> i32 {
        let to = piece_to(position, m);
        self.butterfly.get(position.side_to_move(), m)
            + self.continuation.get(self.contexts[0], to)
            + self.continuation.get(self.contexts[1], to)
    }
}

/// Two killer moves per ply (D-21): the last two quiets that caused a cutoff at that ply.
pub(crate) struct Killers {
    slots: [[Move; 2]; MAX_PLY],
}

impl Killers {
    /// No killers at any ply.
    pub(crate) const fn new() -> Self {
        Self {
            slots: [[Move::NONE; 2]; MAX_PLY],
        }
    }

    /// Forgets every killer.
    pub(crate) fn clear(&mut self) {
        self.slots.fill([Move::NONE; 2]);
    }

    /// The killers at `ply`, newest first. An empty slot is [`Move::NONE`].
    pub(crate) const fn get(&self, ply: usize) -> [Move; 2] {
        self.slots[ply]
    }

    /// Records the quiet `m` as the newest killer at `ply`. The older one drops out, unless
    /// `m` is already the newest.
    pub(crate) fn insert(&mut self, ply: usize, m: Move) {
        let slots = &mut self.slots[ply];
        if slots[0] != m {
            slots[1] = slots[0];
            slots[0] = m;
        }
    }
}

/// The initial ordering key of the pseudo-legal `m` (D-21). Higher sorts first, and the bands
/// are disjoint: the table move; captures and queen promotions with SEE ≥ 0, by
/// [`movegen::tactical_key`]; the two killers, newest first; the other quiets, which
/// [`pick_bulk`] keys by history (within `±HISTORY_MAX`) when it reaches them; captures and
/// queen promotions with SEE < 0, by the same key; and under-promotions.
///
/// Every capture and queen promotion starts in the winning band. [`pick_bulk`] works out its
/// SEE only when it is the best move left, and moves a loser down to the losing band then.
fn key(position: &Position, m: Move, tt_move: Option<Move>, killers: [Move; 2]) -> i32 {
    if Some(m) == tt_move {
        return TT_MOVE;
    }
    if let Some(kind) = m.promotion()
        && kind != PieceKind::Queen
    {
        return UNDER_PROMOTION;
    }
    if !is_quiet(m) {
        // Provisionally winning: `pick_bulk` checks SEE only if the move is ever the best left.
        return GOOD_TACTICAL + movegen::tactical_key(position, m);
    }
    if m == killers[0] {
        KILLER + 1
    } else if m == killers[1] {
        KILLER
    } else {
        QUIET_UNKEYED
    }
}

/// Writes the initial ordering key of each of `moves` into `keys`, at the same index, in
/// place and packed with its generation index ([`Packed`]): the moves stay where they were
/// generated. [`pick_bulk`] then yields them in D-21's order, ties in generation order, keying
/// the quiets by history when it reaches them.
pub(crate) fn score_moves(
    position: &Position,
    moves: &[Move],
    tt_move: Option<Move>,
    killers: [Move; 2],
    keys: &mut [Packed],
) {
    for (index, (slot, &m)) in keys.iter_mut().zip(moves).enumerate() {
        *slot = pack(key(position, m, tt_move, killers), index);
    }
}

/// The index of the highest of `keys[i..]`, which is unique ([`Packed`]). Moves nothing.
pub(super) fn best_index(keys: &[Packed], i: usize) -> usize {
    let (mut best, mut best_key) = (i, keys[i]);
    for (j, &key) in keys.iter().enumerate().skip(i + 1) {
        if key > best_key {
            (best, best_key) = (j, key);
        }
    }
    best
}

/// Removes every quiet move from `moves`, with its key, and closes the gaps, keeping the other
/// moves and their keys in order, so ties still fall to generation order. Returns how many
/// moves are left, at the front, and whether any quiet other than `excluded` was removed.
///
/// The main search calls it when futility or late move pruning starts skipping quiets (D-22):
/// from then on it would skip every one, so they go together.
pub(super) fn drop_quiets(
    moves: &mut [Move],
    keys: &mut [Packed],
    excluded: Move,
) -> (usize, bool) {
    let mut kept = 0;
    let mut dropped = false;
    for j in 0..moves.len() {
        let m = moves[j];
        if is_quiet(m) {
            dropped |= m != excluded;
        } else {
            moves[kept] = m;
            keys[kept] = keys[j];
            kept += 1;
        }
    }
    (kept, dropped)
}

/// Swaps `moves[best]`, and its key, to index `i` and returns it. The move it displaces lands
/// at `best`: the moves left are reordered, which no later pick can see ([`Packed`]).
pub(super) fn take(moves: &mut [Move], keys: &mut [Packed], i: usize, best: usize) -> Move {
    moves.swap(i, best);
    keys.swap(i, best);
    moves[i]
}

/// Selection pick: brings the highest-keyed of `moves[i..]` to index `i` and returns it. The
/// keys are packed ([`Packed`]), so of equal keys the earliest generated wins, and the
/// sequence is that of a stable sort by key in generation order: a total order (INVARIANT 11's
/// rule). `moves[..i]` is left as the sequence so far.
pub(crate) fn pick(moves: &mut [Move], keys: &mut [Packed], i: usize) -> Move {
    let best = best_index(keys, i);
    take(moves, keys, i, best)
}

/// Where a node's quiet moves stand, for [`pick_bulk`] (D-14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Quiets {
    /// Generated with every other move and keyed below the killers until history keys them:
    /// evasions.
    Unkeyed,
    /// Not generated yet ([`stage_tacticals`]): [`pick_bulk`] returns `None` on reaching them,
    /// and the caller generates them with [`stage_quiets`].
    Ungenerated,
    /// Keyed by history, or dropped by the pruning: the picker has nothing left to do for them.
    Keyed,
}

/// D-14's first stage, for a node not in check: the tactical moves, then the table move if it
/// is quiet, then each killer that is pseudo-legal here, written to `list` and keyed into `keys`
/// ([`score_moves`]). Returns the list's length.
///
/// These are every move the full list keys at or above the killers, keyed as they would be
/// there, so [`pick_bulk`] yields the same sequence until it reaches the history band. The
/// table move is pseudo-legal already (D-19). A killer is a quiet, and `generate` makes a quiet
/// exactly when [`movegen::is_pseudo_legal`] accepts it. The tactical moves keep generation
/// order ([`movegen::generate_tacticals`]), which breaks their ties, and the table move and
/// killers have keys of their own.
pub(super) fn stage_tacticals(
    position: &Position,
    list: &mut MoveList,
    keys: &mut [Packed],
    tt_move: Option<Move>,
    killers: [Move; 2],
) -> usize {
    movegen::generate_tacticals(position, list);
    if let Some(m) = tt_move
        && is_quiet(m)
    {
        list.push(m);
    }
    for (slot, killer) in killers.into_iter().enumerate() {
        if Some(killer) != tt_move
            && (slot == 0 || killer != killers[0])
            && is_quiet(killer)
            && movegen::is_pseudo_legal(position, killer)
        {
            list.push(killer);
        }
    }
    score_moves(position, list.as_slice(), tt_move, killers, keys);
    list.len()
}

/// D-14's second stage: appends the quiet moves to `list`, leaving out `staged` (the table move
/// and the killers, which [`stage_tacticals`] wrote), and keys each from `history` as it stands
/// now. Returns the list's length.
///
/// The caller runs it when [`pick_bulk`] first reaches the band below the killers, which is
/// when the full list's quiets read history. The quiets keep generation order
/// ([`movegen::generate_quiets`]), which breaks their ties, so they come out in the full list's
/// order. They are generated in full before the staged moves are left out, so the list briefly
/// holds up to three moves twice. D-15's 256 has room for that above the lists real positions
/// produce (the most legal moves known in one is 218).
pub(super) fn stage_quiets(
    position: &Position,
    history: &QuietHistory<'_>,
    list: &mut MoveList,
    keys: &mut [Packed],
    staged: [Move; 3],
) -> usize {
    let start = list.len();
    movegen::generate_quiets(position, list);
    let moves = list.as_mut_slice();
    let mut end = start;
    for j in start..moves.len() {
        let m = moves[j];
        if !staged.contains(&m) {
            moves[end] = m;
            keys[end] = pack(history.get(position, m), end);
            end += 1;
        }
    }
    list.truncate(end);
    end
}

/// Whether the quiet moves not generated yet include one other than `staged` and `excluded`:
/// what [`drop_quiets`] would report for them had [`stage_quiets`] run. Generates them past the
/// list's end as scratch and leaves `list` as it was.
pub(super) fn quiet_left(
    position: &Position,
    list: &mut MoveList,
    staged: [Move; 3],
    excluded: Move,
) -> bool {
    let len = list.len();
    movegen::generate_quiets(position, list);
    let left = list.as_slice()[len..]
        .iter()
        .any(|m| !staged.contains(m) && *m != excluded);
    list.truncate(len);
    left
}

/// The main search's pick (D-14, D-21): [`pick`], except that the quiets read history late.
/// The first time the best remaining key falls below the killers, the quiets are keyed from
/// `history` as it stands then. The table move and the killers have all been taken by then,
/// because their keys are higher. What that takes depends on `quiets`:
/// - [`Quiets::Unkeyed`]: every quiet still in `moves[i..]` is keyed again, and the pick goes on.
/// - [`Quiets::Ungenerated`]: returns `None`. The caller runs [`stage_quiets`], which keys them
///   as they are generated, sets [`Quiets::Keyed`], and picks again.
/// - [`Quiets::Keyed`]: nothing is left to do.
///
/// Both ways give the same sequence (INVARIANT 11), because both key the quiets at the same
/// moment, and by then the moves searched first have trained history below this node.
///
/// SEE is read late too. A tactical move in the winning band hasn't been checked: when it is
/// the best left, its SEE is worked out, and a loser drops to the losing band, keeping its
/// place in generation order, before the pick looks again. Its provisional key was never below
/// its true one, so the first move that passes is the best by the true keys, and the sequence
/// is exactly the one SEE at scoring gave. A move leaves the winning band only once, taken or
/// moved down, so whatever is still in it is unchecked. Moves never reached cost no SEE.
pub(super) fn pick_bulk(
    position: &Position,
    history: &QuietHistory<'_>,
    moves: &mut [Move],
    keys: &mut [Packed],
    i: usize,
    quiets: &mut Quiets,
) -> Option<Move> {
    let winning = floor(GOOD_TACTICAL)..floor(TT_MOVE);
    loop {
        let best = best_index(keys, i);
        let key = keys[best];
        if winning.contains(&key) && movegen::see(position, moves[best]) < 0 {
            keys[best] = key - floor(GOOD_TACTICAL - BAD_TACTICAL);
            continue;
        }
        if key < floor(KILLER) {
            match *quiets {
                Quiets::Unkeyed => {
                    *quiets = Quiets::Keyed;
                    for (&m, key) in moves[i..].iter().zip(&mut keys[i..]) {
                        if is_quiet(m) {
                            *key = rekey(*key, history.get(position, m));
                        }
                    }
                    continue;
                }
                Quiets::Ungenerated => return None,
                Quiets::Keyed => {}
            }
        }
        return Some(take(moves, keys, i, best));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::fen;

    /// The pseudo-legal move `uci` in `position`.
    fn find(position: &Position, uci: &str) -> Move {
        let mut list = MoveList::new();
        movegen::generate(position, &mut list);
        list.as_slice()
            .iter()
            .copied()
            .find(|m| m.to_string() == uci)
            .unwrap_or_else(|| panic!("{uci} is not generated"))
    }

    #[test]
    fn a_quiets_history_is_read_from_its_key() {
        let cases = [
            (0, Some(0)),
            (1, Some(1)),
            (-1, Some(-1)),
            (3 * HISTORY_MAX, Some(3 * HISTORY_MAX)),
            (-3 * HISTORY_MAX, Some(-3 * HISTORY_MAX)),
            (KILLER, None),
            (KILLER + 1, None),
            (TT_MOVE, None),
        ];
        for (key, expected) in cases {
            for index in [0, 100, 255] {
                assert_eq!(quiet_history(pack(key, index)), expected, "{key} {index}");
            }
        }
    }

    #[test]
    fn only_the_losing_tactical_band_is_losing() {
        let cases = [
            (BAD_TACTICAL, true),
            (BAD_TACTICAL + 900, true),
            (TT_MOVE, false),
            (GOOD_TACTICAL, false),
            (GOOD_TACTICAL + 900, false),
            (KILLER, false),
            (QUIET_UNKEYED, false),
            (-3 * HISTORY_MAX, false),
            (UNDER_PROMOTION, false),
        ];
        for (key, losing) in cases {
            for index in [0, 255] {
                assert_eq!(is_losing_tactical(pack(key, index)), losing, "key {key}");
            }
        }
    }

    #[test]
    fn dropping_the_quiets_keeps_the_rest_in_order_with_their_keys() {
        // Captures, a quiet queen promotion, under-promotions and quiets, interleaved.
        let position =
            fen::parse("r3k2r/1P1ppp2/8/3p4/4P3/8/5PPP/R3K2R w KQkq - 0 1").expect("valid FEN");
        let mut list = MoveList::new();
        movegen::generate(&position, &mut list);
        let generated = list.as_slice();
        let keys: Vec<Packed> = (0..generated.len())
            .map(|j| i64::try_from(j).unwrap() * 7)
            .collect();
        let expected: Vec<(Move, Packed)> = generated
            .iter()
            .zip(&keys)
            .filter(|&(&m, _)| !is_quiet(m))
            .map(|(&m, &key)| (m, key))
            .collect();
        assert!(expected.len() >= 6 && expected.len() < generated.len());
        let first_quiet = generated.iter().copied().find(|&m| is_quiet(m)).unwrap();
        // Other quiets remain to be skipped whether or not the first is excluded.
        for excluded in [Move::NONE, first_quiet] {
            let (mut moves, mut keys) = (generated.to_vec(), keys.clone());
            let (kept, dropped) = drop_quiets(&mut moves, &mut keys, excluded);
            let left: Vec<(Move, Packed)> = moves[..kept]
                .iter()
                .copied()
                .zip(keys[..kept].iter().copied())
                .collect();
            assert_eq!(left, expected);
            assert!(dropped);
        }
        // The excluded move alone isn't a skip: it is never searched either way.
        for (excluded, skipped) in [(first_quiet, false), (Move::NONE, true)] {
            let (kept, dropped) = drop_quiets(&mut [first_quiet], &mut [0], excluded);
            assert_eq!((kept, dropped), (0, skipped));
        }
    }

    #[test]
    fn pick_is_a_stable_sort_by_key() {
        let mut list = MoveList::new();
        movegen::generate(&Position::startpos(), &mut list);
        let generated = &list.as_slice()[..5];
        let mut moves = generated.to_vec();
        let mut keys: Vec<Packed> = [0, 2, 1, 2, 0]
            .into_iter()
            .zip(0..)
            .map(|(k, i)| pack(k, i))
            .collect();
        let order: Vec<Move> = (0..5).map(|i| pick(&mut moves, &mut keys, i)).collect();
        let expected: Vec<Move> = [1, 3, 2, 0, 4].iter().map(|&i| generated[i]).collect();
        assert_eq!(order, expected);
        assert_eq!(moves, expected);
    }

    #[test]
    fn the_bulk_pick_reads_history_once_when_it_reaches_the_quiets() {
        let position = Position::startpos();
        let mut list = MoveList::new();
        movegen::generate(&position, &mut list);
        let m = &list.as_slice()[..5];
        let initial: Vec<Packed> = [GOOD_TACTICAL, 0, 0, 0, KILLER]
            .into_iter()
            .zip(0..)
            .map(|(key, index)| pack(key, index))
            .collect();
        let mut history = ButterflyHistory::new();
        let continuation = ContinuationHistory::new();
        let mut moves = m.to_vec();
        let mut keys = initial.clone();
        let mut quiets = Quiets::Unkeyed;
        let mut order = Vec::new();
        for i in 0..5 {
            if i == 2 {
                // What the searches of the first two moves taught history.
                *history.entry_mut(Color::White, m[3]) = 5;
                *history.entry_mut(Color::White, m[1]) = -5;
            }
            if i == 3 {
                // Too late: the quiets were keyed when the first of them was picked.
                *history.entry_mut(Color::White, m[1]) = 100;
            }
            let view = QuietHistory {
                butterfly: &history,
                continuation: &continuation,
                contexts: [None, None],
            };
            order.push(
                pick_bulk(&position, &view, &mut moves, &mut keys, i, &mut quiets)
                    .expect("generated in full"),
            );
        }
        assert_eq!(quiets, Quiets::Keyed);
        assert_eq!(order, [m[0], m[4], m[3], m[2], m[1]]);

        // `pick` never reads history: the stable sort of the initial keys.
        let mut moves = m.to_vec();
        let mut keys = initial.clone();
        let order: Vec<Move> = (0..5).map(|i| pick(&mut moves, &mut keys, i)).collect();
        assert_eq!(order, [m[0], m[4], m[1], m[2], m[3]]);
    }

    #[test]
    fn the_bonus_grows_with_depth_up_to_its_cap() {
        let bonuses: Vec<i32> = (0..=12).map(history_bonus).collect();
        assert_eq!(&bonuses[..4], &[0, 16, 64, 144]);
        assert!(bonuses.windows(2).all(|w| w[0] <= w[1]), "{bonuses:?}");
        assert_eq!(history_bonus(10), HISTORY_BONUS_MAX);
        assert_eq!(history_bonus(i32::MAX), HISTORY_BONUS_MAX);
        assert_eq!(history_bonus(-3), 0);
        const { assert!(HISTORY_BONUS_MAX <= HISTORY_MAX) };
    }

    #[test]
    fn gravity_keeps_entries_bounded() {
        // (start, bonus): repeated forever, the entry approaches the bound on the bonus's side
        // and never passes it.
        let cases = [
            (0, HISTORY_BONUS_MAX),
            (0, -HISTORY_BONUS_MAX),
            (-HISTORY_MAX, HISTORY_MAX),
            (HISTORY_MAX, -HISTORY_MAX),
            (HISTORY_MAX, HISTORY_BONUS_MAX),
            (0, 16),
        ];
        for (start, bonus) in cases {
            let mut entry = start;
            for _ in 0..10_000 {
                gravity(&mut entry, bonus);
                assert!(entry.abs() <= HISTORY_MAX, "{start} {bonus}: {entry}");
            }
            let target = HISTORY_MAX * bonus.signum();
            assert!(
                (entry - target).abs() < bonus.abs(),
                "{start} {bonus}: {entry}"
            );
        }
        // Alternating bonuses never escape either.
        let mut entry = 0;
        for i in 0..10_000 {
            let bonus = if i % 3 == 0 {
                -HISTORY_MAX
            } else {
                HISTORY_MAX
            };
            gravity(&mut entry, bonus);
            assert!(entry.abs() <= HISTORY_MAX, "{entry}");
        }
    }

    #[test]
    fn an_update_rewards_the_cut_and_penalizes_the_quiets_tried_first() {
        let position = Position::startpos();
        let [cut, tried, other] = ["g1f3", "e2e4", "d2d4"].map(|uci| find(&position, uci));
        let mut history = ButterflyHistory::new();
        history.update(Color::White, cut, &[Move::NONE, tried], 3);
        let bonus = history_bonus(3);
        assert_eq!(history.get(Color::White, cut), bonus);
        assert_eq!(history.get(Color::White, tried), -bonus);
        assert_eq!(history.get(Color::White, other), 0);
        // The side is its own axis: the same squares for Black are untouched.
        assert_eq!(history.get(Color::Black, cut), 0);
        assert_eq!(history.get(Color::Black, tried), 0);
        // So is the a1-a1 square pair that `Move::NONE` encodes.
        assert_eq!(history.get(Color::White, Move::NONE), 0);

        // Captures and promotions are never penalized: they aren't history's.
        let position = fen::parse("4k3/1P6/8/3p4/4P3/8/8/4K3 w - - 0 1").unwrap();
        let [cut, capture, promotion] = ["e1d1", "e4d5", "b7b8q"].map(|uci| find(&position, uci));
        history.update(Color::White, cut, &[capture, promotion], 2);
        assert_eq!(history.get(Color::White, capture), 0);
        assert_eq!(history.get(Color::White, promotion), 0);

        history.clear();
        assert_eq!(history.get(Color::White, cut), 0);
    }

    #[test]
    fn continuation_history_adds_to_a_quiets_score_after_its_context() {
        let position = Position::startpos();
        let (cut, tried) = (find(&position, "g1f3"), find(&position, "b1c3"));
        let butterfly = ButterflyHistory::new();
        let mut continuation = ContinuationHistory::new();
        // The context: some earlier move's piece_to. Any row will do.
        let context = 5 * 64 + 12;
        continuation.update([Some(context), None], &position, cut, &[tried, cut], 4);
        let bonus = history_bonus(4);
        let score = |contexts, m| {
            QuietHistory {
                butterfly: &butterfly,
                continuation: &continuation,
                contexts,
            }
            .get(&position, m)
        };
        // Read through either slot; unknown contexts add nothing.
        assert_eq!(score([Some(context), None], cut), bonus);
        assert_eq!(score([None, Some(context)], cut), bonus);
        assert_eq!(score([Some(context), Some(context)], cut), 2 * bonus);
        assert_eq!(score([Some(context), None], tried), -bonus);
        assert_eq!(score([None, None], cut), 0);
        // Another context learned nothing.
        assert_eq!(score([Some(context + 1), None], cut), 0);
    }

    #[test]
    fn killers_keep_the_two_newest_distinct_quiets_per_ply() {
        let position = Position::startpos();
        let [a, b, c] = ["g1f3", "e2e4", "d2d4"].map(|uci| find(&position, uci));
        let mut killers = Killers::new();
        assert_eq!(killers.get(3), [Move::NONE; 2]);
        killers.insert(3, a);
        assert_eq!(killers.get(3), [a, Move::NONE]);
        killers.insert(3, b);
        assert_eq!(killers.get(3), [b, a]);
        // Inserting the newest again doesn't push the older one out.
        killers.insert(3, b);
        assert_eq!(killers.get(3), [b, a]);
        killers.insert(3, c);
        assert_eq!(killers.get(3), [c, b]);
        // Plies are independent.
        assert_eq!(killers.get(2), [Move::NONE; 2]);
        killers.clear();
        assert_eq!(killers.get(3), [Move::NONE; 2]);
    }

    #[test]
    fn moves_come_out_in_d21_order() {
        // White: a capture-promotion and a pawn takes queen that win; Rxa7, which wins a pawn
        // because the g1 queen backs it up; Qxa7 and a queen promotion onto a square the a8
        // rook guards, which lose; and quiets.
        let position = fen::parse("r3k3/pP6/8/3q4/4P3/8/8/R3K1Q1 w - - 0 1").unwrap();
        let mv = |uci| find(&position, uci);
        let tt_move = mv("a1b1");
        let killers = [mv("g1g2"), mv("g1h1")];
        let mut history = ButterflyHistory::new();
        *history.entry_mut(Color::White, mv("g1f2")) = 500;
        *history.entry_mut(Color::White, mv("a1c1")) = -500;

        let mut generated = MoveList::new();
        movegen::generate(&position, &mut generated);
        let mut moves = generated.as_slice().to_vec();
        let mut keys = vec![0; moves.len()];
        let continuation = ContinuationHistory::new();
        let view = QuietHistory {
            butterfly: &history,
            continuation: &continuation,
            contexts: [None, None],
        };
        score_moves(&position, &moves, Some(tt_move), killers, &mut keys);
        let count = moves.len();
        let mut quiets = Quiets::Unkeyed;
        let order: Vec<String> = (0..count)
            .map(|i| {
                let (moves, keys) = (&mut moves[..count], &mut keys[..count]);
                let m = pick_bulk(&position, &view, moves, keys, i, &mut quiets);
                m.expect("generated in full").to_string()
            })
            .collect();
        assert_eq!(quiets, Quiets::Keyed);

        // The table move, the winning tacticals by key, the killers newest first, then the
        // quiet with the best history.
        assert_eq!(
            &order[..7],
            &["a1b1", "b7a8q", "e4d5", "a1a7", "g1g2", "g1h1", "g1f2"]
        );
        // Under-promotions last, in generation order; before them the losing tacticals by
        // key; before those the quiet with the worst history.
        let under: Vec<String> = generated
            .as_slice()
            .iter()
            .filter(|m| m.promotion().is_some_and(|kind| kind != PieceKind::Queen))
            .map(ToString::to_string)
            .collect();
        assert_eq!(under.len(), 6);
        assert_eq!(&order[count - 6..], under.as_slice());
        assert_eq!(&order[count - 9..count - 6], &["a1c1", "b7b8q", "g1a7"]);
        // Every other quiet has no history and keeps generation order.
        let middle = &order[7..count - 9];
        let quiets: Vec<String> = generated
            .as_slice()
            .iter()
            .filter(|&&m| is_quiet(m))
            .map(ToString::to_string)
            .filter(|m| !["a1b1", "g1g2", "g1h1", "g1f2", "a1c1"].contains(&m.as_str()))
            .collect();
        assert_eq!(middle, quiets.as_slice());
    }

    /// What `negamax` makes of one node's moves, full or staged (D-14): the sequence picked,
    /// and, if the quiets are dropped at pick `drop_at`, whether futility's fail-soft bound
    /// would count one as skipped. History is trained before every pick by `train`.
    fn node_sequence(
        position: &Position,
        tt_move: Option<Move>,
        killers: [Move; 2],
        excluded: Move,
        staged_generation: bool,
        drop_at: Option<usize>,
        train: &dyn Fn(usize, &mut ButterflyHistory),
    ) -> (Vec<Move>, Option<bool>) {
        let mut history = ButterflyHistory::new();
        let continuation = ContinuationHistory::new();
        let mut list = MoveList::new();
        let mut keys = [0; MoveList::CAPACITY];
        let staged = [tt_move.unwrap_or(Move::NONE), killers[0], killers[1]];
        let (mut end, mut quiets) = if staged_generation {
            let end = stage_tacticals(position, &mut list, &mut keys, tt_move, killers);
            (end, Quiets::Ungenerated)
        } else {
            movegen::generate(position, &mut list);
            score_moves(position, list.as_slice(), tt_move, killers, &mut keys);
            (list.len(), Quiets::Unkeyed)
        };
        let mut order = Vec::new();
        let mut skipped = None;
        for i in 0.. {
            train(i, &mut history);
            if Some(i) == drop_at {
                let moves = &mut list.as_mut_slice()[i..end];
                let (kept, mut dropped) = drop_quiets(moves, &mut keys[i..end], excluded);
                end = i + kept;
                if !dropped && quiets == Quiets::Ungenerated {
                    dropped = quiet_left(position, &mut list, staged, excluded);
                }
                skipped = Some(dropped);
                quiets = Quiets::Keyed;
            }
            let view = QuietHistory {
                butterfly: &history,
                continuation: &continuation,
                contexts: [None, None],
            };
            let picked = loop {
                if i < end {
                    let moves = &mut list.as_mut_slice()[..end];
                    if let Some(m) =
                        pick_bulk(position, &view, moves, &mut keys[..end], i, &mut quiets)
                    {
                        break Some(m);
                    }
                } else if quiets != Quiets::Ungenerated {
                    break None;
                }
                quiets = Quiets::Keyed;
                end = stage_quiets(position, &view, &mut list, &mut keys, staged);
            };
            match picked {
                Some(m) => order.push(m),
                None => break,
            }
        }
        (order, skipped)
    }

    #[test]
    fn staged_generation_yields_the_full_lists_sequence() {
        // INVARIANT 11, over every position of the corpus that isn't in check: table moves
        // quiet, tactical or absent; killers legal here, foreign or missing; history full of
        // ties and trained between picks; and the quiets sometimes dropped part-way, with the
        // excluded move a quiet the stages hold or one they don't.
        let corpus = include_str!("../../tests/data/position-corpus.tsv");
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |bound: usize| {
            state = movegen::test_support::xorshift(state);
            usize::try_from(state % u64::try_from(bound.max(1)).unwrap()).unwrap()
        };
        let mut checked = 0;
        let mut skips = 0;
        for line in corpus.lines().filter(|line| !line.starts_with('#')) {
            let position = fen::parse(line.split('\t').nth(1).unwrap()).unwrap();
            if movegen::CheckInfo::new(&position).in_check() {
                continue;
            }
            let mut full = MoveList::new();
            movegen::generate(&position, &mut full);
            let quiet: Vec<Move> = full
                .as_slice()
                .iter()
                .copied()
                .filter(|&m| is_quiet(m))
                .collect();
            let tactical: Vec<Move> = full
                .as_slice()
                .iter()
                .copied()
                .filter(|&m| !is_quiet(m))
                .collect();
            let any = |moves: &[Move], r: usize| {
                moves
                    .get(r % moves.len().max(1))
                    .copied()
                    .unwrap_or(Move::NONE)
            };
            let tt_move = match next(3) {
                0 => None,
                1 => Some(any(&quiet, next(1 << 16))),
                _ => Some(any(&tactical, next(1 << 16))),
            }
            .filter(|&m| m != Move::NONE);
            // A foreign killer: a quiet encoding from another position, usually not pseudo-legal.
            let foreign = Move::new(
                crate::board::Square::new(u8::try_from(next(64)).unwrap()).unwrap(),
                crate::board::Square::new(u8::try_from(next(64)).unwrap()).unwrap(),
                movegen::MoveFlag::Quiet,
            );
            let second = [any(&quiet, next(1 << 16)), foreign, Move::NONE][next(3)];
            let mut killers = [any(&quiet, next(1 << 16)), second];
            if killers[0] == killers[1] {
                killers[1] = Move::NONE;
            }
            let excluded = [
                Move::NONE,
                tt_move.unwrap_or(Move::NONE),
                any(&quiet, next(1 << 16)),
            ][next(3)];
            let drop_at = (next(2) == 0).then(|| next(full.len() + 2));
            let seed = u64::try_from(next(usize::MAX)).unwrap();
            let side = position.side_to_move();
            let quiet_for_training = quiet.clone();
            let train = move |i: usize, history: &mut ButterflyHistory| {
                if i == 0 {
                    // Ties everywhere: three values over all the quiets.
                    for (j, &m) in quiet_for_training.iter().enumerate() {
                        let value = i32::try_from((seed >> (j % 60)) % 3).unwrap() * 10 - 10;
                        *history.entry_mut(side, m) = value;
                    }
                } else if !quiet_for_training.is_empty() {
                    let j = usize::try_from(seed.rotate_left(u32::try_from(i).unwrap()) % 997)
                        .unwrap()
                        % quiet_for_training.len();
                    let m = quiet_for_training[j];
                    *history.entry_mut(side, m) += i32::try_from(i).unwrap() * 7;
                }
            };
            let bulk = node_sequence(
                &position, tt_move, killers, excluded, false, drop_at, &train,
            );
            let staged =
                node_sequence(&position, tt_move, killers, excluded, true, drop_at, &train);
            let label = fen::serialize(&position);
            assert_eq!(
                staged, bulk,
                "{label}: tt {tt_move:?} killers {killers:?} drop {drop_at:?}"
            );
            if drop_at.is_none() {
                assert_eq!(bulk.0.len(), full.len(), "{label}: every move is picked");
            }
            checked += 1;
            skips += usize::from(bulk.1 == Some(true));
        }
        assert!(checked >= 9_000, "{checked}");
        assert!(skips > 1_000, "{skips}");
    }
}
