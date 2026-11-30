//! Move ordering for the main search (D-21): the table move, winning captures, killers,
//! quiets by history, losing captures, and under-promotions last. A quiet's history is its
//! butterfly entry plus its continuation-history entries after the moves one and two plies
//! before it (S3). A capture's or queen promotion's is its capture-history entry (S5). Both are
//! read through [`OrderingHistory`].
//!
//! The primitives come from [`movegen`]: [`movegen::see`] partitions the tactical moves (a
//! capture or a promotion) into winning (SEE ≥ 0) and losing, and [`movegen::tactical_key`],
//! weighted so that capture history can outweigh the attacker but not the victim, plus capture
//! history orders each part. SEE never filters a move here: a losing capture is still searched,
//! after the quiets. Filtering is quiescence's (D-20).
//!
//! Neither history is read at node entry. The bulk pick ([`pick_bulk`]) adds capture history
//! once the table move is behind it, and keys the quiets once the killers are, which are the
//! moments a staged picker would generate each (INVARIANT 11).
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

/// The base of the winning-tactical band (SEE ≥ 0), plus [`movegen::tactical_key`].
const GOOD_TACTICAL: i32 = 1 << 28;

/// The key of the second killer. The first is one higher.
const KILLER: i32 = 1 << 27;

/// The base of the losing-tactical band (SEE < 0), plus [`movegen::tactical_key`]. Below
/// every quiet, whose keys are history values.
const BAD_TACTICAL: i32 = -(1 << 28);

/// The key of every under-promotion, capturing or not: last.
const UNDER_PROMOTION: i32 = -(1 << 29);

/// The weight of [`movegen::tactical_key`] in a tactical move's key (CONSTANTS, D-21, S5). One
/// victim step of the key (8) is then [`HISTORY_MAX`]: capture history can outweigh the attacker
/// entirely, and at saturation can only tie a capture of the next victim.
const CAPTURE_KEY_SCALE: i32 = 2_048;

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

/// The key quiescence orders a capture or queen promotion `m` by (D-20, S5q): the main search's
/// key inside a tactical band, [`movegen::tactical_key`] × [`CAPTURE_KEY_SCALE`] plus capture
/// history. Quiescence reads capture history and never trains it.
pub(crate) fn capture_key(position: &Position, m: Move, captures: &CaptureHistory) -> i32 {
    movegen::tactical_key(position, m) * CAPTURE_KEY_SCALE + captures.get(position, m)
}

/// Whether `m` is a tactical move that capture history orders (S5): a capture or a queen
/// promotion. An under-promotion ranks last whatever happens, so it has no history.
pub(crate) fn is_keyed_tactical(m: Move) -> bool {
    !is_quiet(m) && m.promotion().is_none_or(|kind| kind == PieceKind::Queen)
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

/// The number of capture-history columns: the victim's [`PieceKind::index`], pawn to queen, and
/// the king's, which no capture takes, for a queen promotion that captures nothing.
const VICTIMS: usize = 6;

/// Capture history (D-21, S5), indexed `[piece_to][victim]`: how often a capture or queen
/// promotion has caused a cutoff, by the piece that made it, where it went and what it took.
/// It shares the quiet tables' bonus and gravity (INVARIANT 22).
pub(crate) struct CaptureHistory {
    /// Row: the move's [`piece_to`]. Column: the victim, as [`VICTIMS`] describes. On the heap,
    /// about 18 KB.
    table: Box<[[i32; VICTIMS]]>,
}

impl CaptureHistory {
    /// An empty table: every entry 0.
    pub(crate) fn new() -> Self {
        Self {
            table: vec![[0; VICTIMS]; PIECE_TO].into_boxed_slice(),
        }
    }

    /// Sets every entry back to 0.
    pub(crate) fn clear(&mut self) {
        self.table.fill([0; VICTIMS]);
    }

    /// The entry of the tactical move `m` in `position`, before `m` is made.
    pub(crate) fn get(&self, position: &Position, m: Move) -> i32 {
        let (row, column) = Self::index(position, m);
        self.table[row][column]
    }

    /// The move `cut` caused a cutoff at `depth` in `position`, after the moves in `tried`
    /// failed to. `cut` gains [`history_bonus`] if it is a capture or a queen promotion
    /// ([`is_keyed_tactical`]), and each such move in `tried` loses it, whatever `cut` was.
    /// Anything else in `tried`, including [`Move::NONE`], is skipped.
    pub(crate) fn update(&mut self, position: &Position, cut: Move, tried: &[Move], depth: i32) {
        let bonus = history_bonus(depth);
        if is_keyed_tactical(cut) {
            gravity(self.entry_mut(position, cut), bonus);
        }
        for &m in tried {
            if m != Move::NONE && m != cut && is_keyed_tactical(m) {
                gravity(self.entry_mut(position, m), -bonus);
            }
        }
    }

    fn entry_mut(&mut self, position: &Position, m: Move) -> &mut i32 {
        let (row, column) = Self::index(position, m);
        &mut self.table[row][column]
    }

    fn index(position: &Position, m: Move) -> (usize, usize) {
        let victim =
            movegen::captured_kind(position, m).map_or(PieceKind::King.index(), PieceKind::index);
        (piece_to(position, m), victim)
    }
}

/// What orders the moves at one node beyond their bands: butterfly history plus continuation
/// history after the moves one and two plies before (S3) for a quiet, and capture history for a
/// capture or queen promotion (S5). Each part stays within `±HISTORY_MAX`, so a quiet's sum
/// stays inside the quiet band, between the killers and the losing captures, and a tactical
/// move's key stays inside its own band.
#[derive(Clone, Copy)]
pub(crate) struct OrderingHistory<'a> {
    /// Butterfly history.
    pub(crate) butterfly: &'a ButterflyHistory,
    /// Continuation history.
    pub(crate) continuation: &'a ContinuationHistory,
    /// Capture history.
    pub(crate) captures: &'a CaptureHistory,
    /// The [`piece_to`] of the moves one and two plies before the node, if known.
    pub(crate) contexts: [Option<usize>; 2],
}

impl OrderingHistory<'_> {
    /// The quiet `m`'s history score in `position`.
    fn quiet(&self, position: &Position, m: Move) -> i32 {
        let to = piece_to(position, m);
        self.butterfly.get(position.side_to_move(), m)
            + self.continuation.get(self.contexts[0], to)
            + self.continuation.get(self.contexts[1], to)
    }
}

/// Which histories [`pick_bulk`] has read at one node so far. Both start unread.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LateReads {
    /// Capture history, added to the tactical moves' keys once the table move is taken.
    pub(crate) tacticals: bool,
    /// Quiet history, which keys the quiets once the killers are taken.
    pub(crate) quiets: bool,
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

/// The ordering key of the pseudo-legal `m` (D-21) at node entry. Higher sorts first, and the
/// bands are disjoint: the table move; captures and queen promotions with SEE ≥ 0, by
/// [`movegen::tactical_key`] × [`CAPTURE_KEY_SCALE`]; the two killers, newest first; the other
/// quiets by history, within `±HISTORY_MAX`; captures and queen promotions with SEE < 0, by
/// the same key; and under-promotions. Capture history is added later, by [`pick_bulk`].
fn key(
    position: &Position,
    m: Move,
    tt_move: Option<Move>,
    killers: [Move; 2],
    history: &OrderingHistory<'_>,
) -> i32 {
    if Some(m) == tt_move {
        return TT_MOVE;
    }
    if let Some(kind) = m.promotion()
        && kind != PieceKind::Queen
    {
        return UNDER_PROMOTION;
    }
    if !is_quiet(m) {
        let base = if movegen::see(position, m) >= 0 {
            GOOD_TACTICAL
        } else {
            BAD_TACTICAL
        };
        return base + movegen::tactical_key(position, m) * CAPTURE_KEY_SCALE;
    }
    if m == killers[0] {
        KILLER + 1
    } else if m == killers[1] {
        KILLER
    } else {
        history.quiet(position, m)
    }
}

/// Copies `generated` into `moves`, with each move's ordering key in `keys`, and returns how
/// many there are. [`pick`] then yields them in D-21's order, ties in generation order.
pub(crate) fn score_moves(
    position: &Position,
    generated: &MoveList,
    tt_move: Option<Move>,
    killers: [Move; 2],
    history: &OrderingHistory<'_>,
    moves: &mut [Move; MoveList::CAPACITY],
    keys: &mut [i32; MoveList::CAPACITY],
) -> usize {
    let generated = generated.as_slice();
    for (i, &m) in generated.iter().enumerate() {
        moves[i] = m;
        keys[i] = key(position, m, tt_move, killers, history);
    }
    generated.len()
}

/// The index of the highest-keyed of `keys[i..]`, the earliest of equal keys. Moves nothing.
pub(super) fn best_index(keys: &[i32], i: usize) -> usize {
    let mut best = i;
    for j in i + 1..keys.len() {
        if keys[j] > keys[best] {
            best = j;
        }
    }
    best
}

/// Brings `moves[best]` to index `i` and returns it. The moves it passes over shift up one
/// place rather than being swapped, so they keep their relative order.
pub(super) fn take(moves: &mut [Move], keys: &mut [i32], i: usize, best: usize) -> Move {
    moves[i..=best].rotate_right(1);
    keys[i..=best].rotate_right(1);
    moves[i]
}

/// Selection pick: brings the highest-keyed of `moves[i..]` to index `i` and returns it. Of
/// equal keys the earliest wins, and the others keep their relative order ([`take`]). The
/// sequence is that of a stable sort by key: a total order (INVARIANT 11's rule). `moves[..i]`
/// is left as the sequence so far.
pub(crate) fn pick(moves: &mut [Move], keys: &mut [i32], i: usize) -> Move {
    let best = best_index(keys, i);
    take(moves, keys, i, best)
}

/// The main search's bulk pick (D-14, D-21): [`pick`], except that history is read late, and
/// `read` records which reads have happened.
/// - The first time the best remaining key falls below the table move's, capture history is
///   added to every capture and queen promotion still in `moves[i..]` (S5). The table move has
///   been taken by then, because its key is higher, so every tactical move left is keyed by its
///   band and [`movegen::tactical_key`] alone.
/// - The first time it falls below the killers, every quiet still in `moves[i..]` is keyed again
///   from quiet history as it stands now. The killers have all been taken by then, so every
///   quiet left is in the history band.
///
/// The late reads are what let the staged picker match this sequence exactly (INVARIANT 11).
/// The picker can't key a move before it generates it, and by then the moves searched first
/// have trained history below this node.
pub(super) fn pick_bulk(
    position: &Position,
    history: &OrderingHistory<'_>,
    moves: &mut [Move],
    keys: &mut [i32],
    i: usize,
    read: &mut LateReads,
) -> Move {
    let mut best = best_index(keys, i);
    if !read.tacticals && keys[best] < TT_MOVE {
        read.tacticals = true;
        for (&m, key) in moves[i..].iter().zip(&mut keys[i..]) {
            if is_keyed_tactical(m) {
                *key += history.captures.get(position, m);
            }
        }
        best = best_index(keys, i);
    }
    if !read.quiets && keys[best] < KILLER {
        read.quiets = true;
        for (&m, key) in moves[i..].iter().zip(&mut keys[i..]) {
            if is_quiet(m) {
                *key = history.quiet(position, m);
            }
        }
        best = best_index(keys, i);
    }
    take(moves, keys, i, best)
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
    fn pick_is_a_stable_sort_by_key() {
        let mut list = MoveList::new();
        movegen::generate(&Position::startpos(), &mut list);
        let generated = &list.as_slice()[..5];
        let mut moves = generated.to_vec();
        let mut keys = vec![0, 2, 1, 2, 0];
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
        let initial = [GOOD_TACTICAL, 0, 0, 0, KILLER];
        let mut history = ButterflyHistory::new();
        let continuation = ContinuationHistory::new();
        let captures = CaptureHistory::new();
        let mut moves = m.to_vec();
        let mut keys = initial.to_vec();
        let mut read = LateReads::default();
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
            let view = OrderingHistory {
                butterfly: &history,
                continuation: &continuation,
                captures: &captures,
                contexts: [None, None],
            };
            order.push(pick_bulk(
                &position, &view, &mut moves, &mut keys, i, &mut read,
            ));
        }
        assert!(read.quiets);
        assert_eq!(order, [m[0], m[4], m[3], m[2], m[1]]);

        // `pick` never reads history: the stable sort of the initial keys.
        let mut moves = m.to_vec();
        let mut keys = initial.to_vec();
        let order: Vec<Move> = (0..5).map(|i| pick(&mut moves, &mut keys, i)).collect();
        assert_eq!(order, [m[0], m[4], m[1], m[2], m[3]]);
    }

    /// The generated moves of `position` and the ordering keys `score_moves` gives them, with
    /// `tt_move`, no killers and empty histories.
    fn entry_keys(position: &Position, tt_move: Option<Move>) -> (Vec<Move>, Vec<i32>) {
        let mut generated = MoveList::new();
        movegen::generate(position, &mut generated);
        let (butterfly, continuation, captures) = (
            ButterflyHistory::new(),
            ContinuationHistory::new(),
            CaptureHistory::new(),
        );
        let view = OrderingHistory {
            butterfly: &butterfly,
            continuation: &continuation,
            captures: &captures,
            contexts: [None, None],
        };
        let mut moves = [Move::NONE; MoveList::CAPACITY];
        let mut keys = [0; MoveList::CAPACITY];
        let count = score_moves(
            position,
            &generated,
            tt_move,
            [Move::NONE; 2],
            &view,
            &mut moves,
            &mut keys,
        );
        (moves[..count].to_vec(), keys[..count].to_vec())
    }

    /// Four captures of the e5 queen (by the d4 and f4 pawns, the c4 knight and the e1 queen)
    /// and the d4 pawn's capture of the c5 rook. All five win by SEE.
    const CAPTURES: &str = "4k3/8/8/2r1q3/2NP1P2/8/8/4QK2 w - - 0 1";

    #[test]
    fn the_bulk_pick_adds_capture_history_once_the_table_move_is_taken() {
        let position = fen::parse(CAPTURES).unwrap();
        let mv = |uci| find(&position, uci);
        let tt_move = mv("f1g1");
        let (mut moves, mut keys) = entry_keys(&position, Some(tt_move));
        let (butterfly, continuation) = (ButterflyHistory::new(), ContinuationHistory::new());
        let mut captures = CaptureHistory::new();
        let mut read = LateReads::default();
        let mut order = Vec::new();
        for i in 0..6 {
            if i == 1 {
                // What the table move's search taught capture history: enough for queen takes
                // queen to pass both pawns that take it, not enough for pawn takes rook to.
                *captures.entry_mut(&position, mv("e1e5")) = 10_000;
                *captures.entry_mut(&position, mv("d4c5")) = 16_000;
            }
            if i == 2 {
                // Too late: the tactical moves were keyed when the first of them was picked.
                *captures.entry_mut(&position, mv("c4e5")) = HISTORY_MAX;
            }
            let view = OrderingHistory {
                butterfly: &butterfly,
                continuation: &continuation,
                captures: &captures,
                contexts: [None, None],
            };
            order.push(pick_bulk(
                &position, &view, &mut moves, &mut keys, i, &mut read,
            ));
            // The table move is taken without reading anything.
            assert_eq!(read.tacticals, i >= 1, "pick {i}");
        }
        // The two pawns that take the queen tie, and keep generation order.
        let generated: Vec<Move> = entry_keys(&position, None).0;
        let pawns: Vec<Move> = generated
            .iter()
            .copied()
            .filter(|&m| m == mv("d4e5") || m == mv("f4e5"))
            .collect();
        let expected = [
            tt_move,
            mv("e1e5"),
            pawns[0],
            pawns[1],
            mv("d4c5"),
            mv("c4e5"),
        ];
        assert_eq!(order, expected);
        assert!(!read.quiets);

        // Without a table move, the first pick reads capture history: as if at node entry.
        let (mut moves, mut keys) = entry_keys(&position, None);
        let view = OrderingHistory {
            butterfly: &butterfly,
            continuation: &continuation,
            captures: &captures,
            contexts: [None, None],
        };
        let mut read = LateReads::default();
        let first = pick_bulk(&position, &view, &mut moves, &mut keys, 0, &mut read);
        assert!(read.tacticals);
        assert_eq!(first, mv("c4e5"));
    }

    #[test]
    fn capture_history_outweighs_the_attacker_but_not_the_victim() {
        // `tactical_key` lies within [−5, 88].
        const LOWEST: i32 = -5 * CAPTURE_KEY_SCALE - HISTORY_MAX;
        const HIGHEST: i32 = 88 * CAPTURE_KEY_SCALE + HISTORY_MAX;
        let position = fen::parse(CAPTURES).unwrap();
        let (moves, keys) = entry_keys(&position, None);
        let key = |uci: &str| keys[moves.iter().position(|m| m.to_string() == uci).unwrap()];
        // Queen takes queen, with history worth more than four attacker steps, passes pawn
        // takes queen; pawn takes rook, at saturation, only ties it.
        assert!(key("e1e5") + 4 * CAPTURE_KEY_SCALE + 1 > key("d4e5"));
        assert_eq!(key("d4c5") + HISTORY_MAX, key("d4e5"));

        // Whatever its history, a tactical move stays in its band.
        const {
            assert!(GOOD_TACTICAL + HIGHEST < TT_MOVE);
            assert!(GOOD_TACTICAL + LOWEST > KILLER + 1);
            // Below the lowest quiet: three tables at their floor.
            assert!(BAD_TACTICAL + HIGHEST < -3 * HISTORY_MAX);
            assert!(BAD_TACTICAL + LOWEST > UNDER_PROMOTION);
        };
    }

    #[test]
    fn quiescence_keys_add_capture_history_to_the_weighted_mvv_lva_key() {
        let position = fen::parse(CAPTURES).unwrap();
        let mv = |uci| find(&position, uci);
        let mut captures = CaptureHistory::new();
        *captures.entry_mut(&position, mv("e1e5")) = 10_000;
        for (uci, history) in [("e1e5", 10_000), ("d4e5", 0), ("d4c5", 0)] {
            let m = mv(uci);
            let expected = movegen::tactical_key(&position, m) * CAPTURE_KEY_SCALE + history;
            assert_eq!(capture_key(&position, m, &captures), expected, "{uci}");
        }
        // Enough history puts queen takes queen ahead of pawn takes queen.
        let key = |uci| capture_key(&position, mv(uci), &captures);
        assert!(key("e1e5") > key("d4e5"));
    }

    #[test]
    fn capture_history_rewards_a_tactical_cut_and_penalizes_the_tacticals_tried() {
        let position = fen::parse("4k3/1P6/8/3p4/4P3/8/8/4K3 w - - 0 1").unwrap();
        let [capture, promotion, under, quiet] =
            ["e4d5", "b7b8q", "b7b8n", "e1d1"].map(|uci| find(&position, uci));
        let bonus = history_bonus(3);

        // A capture cuts after a queen promotion, an under-promotion and a quiet failed to.
        let mut captures = CaptureHistory::new();
        captures.update(
            &position,
            capture,
            &[Move::NONE, promotion, under, quiet],
            3,
        );
        assert_eq!(captures.get(&position, capture), bonus);
        // The under-promotion shares the queen promotion's entry, but isn't trained: the entry
        // took one penalty, not two.
        assert_eq!(captures.get(&position, promotion), -bonus);

        // A quiet cut rewards nothing here, and still penalizes the tactical moves tried.
        let mut captures = CaptureHistory::new();
        captures.update(&position, quiet, &[capture, promotion], 3);
        assert_eq!(captures.get(&position, capture), -bonus);
        assert_eq!(captures.get(&position, promotion), -bonus);

        // An under-promotion that cuts trains nothing.
        let mut captures = CaptureHistory::new();
        captures.update(&position, under, &[], 3);
        assert_eq!(captures.get(&position, promotion), 0);

        // The victim is its own axis: the same pawn move taking a knight is untouched.
        captures.update(&position, capture, &[], 3);
        let knight = fen::parse("4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1").unwrap();
        assert_eq!(captures.get(&knight, find(&knight, "e4d5")), 0);

        captures.clear();
        assert_eq!(captures.get(&position, capture), 0);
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
        let captures = CaptureHistory::new();
        let score = |contexts, m| {
            OrderingHistory {
                butterfly: &butterfly,
                continuation: &continuation,
                captures: &captures,
                contexts,
            }
            .quiet(&position, m)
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
        let mut moves = [Move::NONE; MoveList::CAPACITY];
        let mut keys = [0; MoveList::CAPACITY];
        let continuation = ContinuationHistory::new();
        let captures = CaptureHistory::new();
        let view = OrderingHistory {
            butterfly: &history,
            continuation: &continuation,
            captures: &captures,
            contexts: [None, None],
        };
        let count = score_moves(
            &position,
            &generated,
            Some(tt_move),
            killers,
            &view,
            &mut moves,
            &mut keys,
        );
        assert_eq!(count, generated.len());
        let order: Vec<String> = (0..count)
            .map(|i| pick(&mut moves[..count], &mut keys[..count], i).to_string())
            .collect();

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
}
