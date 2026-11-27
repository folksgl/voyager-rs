//! Perft: count the leaf nodes of the legal move tree (D-40).
//!
//! Perft is the only practical proof that a move generator is right, and under D-12 it needs
//! care to be a proof at all: the counts go through the same [`is_legal`](super::is_legal)
//! filter the search uses, so a filter bug agrees with itself. What breaks the circle here is
//! that every count in [`STANDARD_SUITE`] comes from **outside** this program — Stockfish 19's
//! `go perft`, python-chess 1.11.2 and the Chess Programming Wiki's `Perft_Results` table, which
//! agree on every number — and that the [`PerftMode::Checked`] mode compares the lazy filter
//! against making every move.
//!
//! # Modes
//!
//! - [`PerftMode::Bulk`] counts the legal moves at the last ply without playing them. It is
//!   what `go perft` runs and what the speed gate measures.
//! - [`PerftMode::Full`] plays every leaf move, so make/unmake is exercised at the leaves too —
//!   D-40's objection to making bulk counting the authoritative mode.
//! - [`PerftMode::Checked`] is `Full`, plus two comparisons at every node. Each pseudo-legal
//!   move's `is_legal` answer is checked against making the move and testing the king
//!   ([`is_legal_by_making`]). At an in-check node, the evasion generator is checked against
//!   full generation (INVARIANT 12, below). The first disagreement ends the run with the moves
//!   that led to it.
//!
//! # In-check nodes
//!
//! Every mode generates the way the search does: [`evasions`](super::evasions) when the side to
//! move is in check, [`generate`](super::generate) otherwise (D-20). The external counts in
//! [`STANDARD_SUITE`] therefore check the evasion generator too, in every mode. `Checked` also
//! generates the full list at each in-check node, which no other mode does. It runs the
//! `is_legal` comparison over that full list, so the oracle sees every pseudo-legal move as
//! before. Then it requires two things: every evasion is a move `generate` produces, and
//! every legal move `generate` produces is an evasion. Together those make the two filtered
//! sets equal, which is D-20's set-equality requirement.
//!
//! D-40's **authoritative** run is `Checked` over the `RayWalk` backend, built under the
//! `perft` cargo profile (optimized, with debug assertions on), so `Position::assert_consistent`
//! and the `Undo` key oracles run at every make and unmake and no magic table participates. It
//! is unhashed: nothing here caches a count.
//!
//! [`perft_stats`] counts what the leaves contain — captures, en passant, castles, promotions,
//! checks, discovered and double checks, checkmates — in the Chess Programming Wiki's columns.
//! A disagreement there names the rule that is wrong, which a bare total cannot.

use std::fmt;

use thiserror::Error;

use super::evasions::evasions_with;
use super::generate::generate_with;
use super::legality::{is_legal_by_making, is_legal_with};
use super::{CheckInfo, Gen, Move, MoveFlag, MoveList, SlidingAttacks, make_move, unmake_move};
use crate::board::Position;

/// How a perft run counts its leaves, and what it checks on the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PerftMode {
    /// Count the legal moves at the last ply without playing them.
    Bulk,
    /// Play every leaf move.
    Full,
    /// Play every leaf move, check `is_legal` against making every pseudo-legal move, and check
    /// the evasion generator against full generation at every in-check node.
    Checked,
}

/// The first disagreement a [`PerftMode::Checked`] run found.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Error)]
pub enum PerftMismatch {
    /// `is_legal` and making the move disagreed about one move.
    #[error(
        "after `{}`, is_legal says {lazy} but making the move says {eager} for `{mv}`",
        spell(.path)
    )]
    Legality {
        /// The moves from the root to the position where the two disagreed.
        path: Vec<Move>,
        /// The move they disagreed about.
        mv: Move,
        /// What `is_legal` answered.
        lazy: bool,
        /// What making the move answered.
        eager: bool,
    },
    /// At an in-check node, the evasion generator and full generation disagreed (INVARIANT 12).
    #[error(
        "after `{}`, evasions miss the legal moves `{}` and add moves generate does not make: `{}`",
        spell(.path),
        spell(.missing),
        spell(.extra)
    )]
    Evasions {
        /// The moves from the root to the in-check position.
        path: Vec<Move>,
        /// Legal moves full generation makes that the evasion generator does not.
        missing: Vec<Move>,
        /// Evasions that full generation does not make, so not pseudo-legal moves at all.
        extra: Vec<Move>,
    },
}

/// A move list as UCI tokens separated by spaces, ready for `position … moves`.
fn spell(path: &[Move]) -> String {
    let tokens: Vec<String> = path.iter().map(Move::to_string).collect();
    tokens.join(" ")
}

/// The moves a node tries: evasions when the side to move is in check, every pseudo-legal
/// move otherwise. This is the generation the search does (D-20).
fn node_moves<S: SlidingAttacks>(position: &Position, check_info: &CheckInfo, list: &mut MoveList) {
    if check_info.in_check() {
        evasions_with::<S>(position, check_info, list);
    } else {
        generate_with::<S>(position, list);
    }
}

/// [`node_moves`] for a [`PerftMode::Checked`] node. Before filling `list` it compares
/// `is_legal` with making the move for every pseudo-legal move. At an in-check node it also
/// compares the evasions with full generation. `path` is the line to `position`, for the report.
fn checked_node_moves<S: SlidingAttacks>(
    position: &mut Position,
    check_info: &CheckInfo,
    path: &[Move],
    list: &mut MoveList,
) -> Result<(), PerftMismatch> {
    generate_with::<S>(position, list);
    let mut legal = MoveList::new();
    for &m in list.as_slice() {
        let lazy = is_legal_with::<S>(position, check_info, m);
        compare::<S>(position, m, lazy, path)?;
        if lazy {
            legal.push(m);
        }
    }
    if !check_info.in_check() {
        return Ok(());
    }
    let mut evading = MoveList::new();
    evasions_with::<S>(position, check_info, &mut evading);
    let missing: Vec<Move> = legal
        .as_slice()
        .iter()
        .copied()
        .filter(|m| !evading.as_slice().contains(m))
        .collect();
    let extra: Vec<Move> = evading
        .as_slice()
        .iter()
        .copied()
        .filter(|m| !list.as_slice().contains(m))
        .collect();
    if !missing.is_empty() || !extra.is_empty() {
        return Err(PerftMismatch::Evasions {
            path: path.to_vec(),
            missing,
            extra,
        });
    }
    evasions_with::<S>(position, check_info, list);
    Ok(())
}

/// The number of leaf nodes `depth` plies below `position`, bulk-counted over the shipped
/// backend.
///
/// `position` is restored before returning.
///
/// ```
/// use voyager::board::Position;
/// use voyager::movegen::perft;
///
/// assert_eq!(perft(&mut Position::startpos(), 3), 8_902);
/// ```
pub fn perft(position: &mut Position, depth: u8) -> u64 {
    // The predicate never fires, so the count is never abandoned.
    bulk::<Gen>(position, depth, &|| false).unwrap_or_default()
}

/// Perft with divide, as `go perft` runs it: calls `report` with each legal root move and the
/// leaf count beneath it, and returns the total.
///
/// `should_stop` is polled before each subtree of depth two or more is expanded; once it
/// answers `true` the count is abandoned and this returns `None`, so `stop` and `quit` never
/// wait on a deep perft (D-37). At depth 0 there are no root moves to divide, so this reports
/// nothing and returns 1. `position` is restored before returning.
pub fn divide(
    position: &mut Position,
    depth: u8,
    should_stop: impl Fn() -> bool,
    mut report: impl FnMut(Move, u64),
) -> Option<u64> {
    if depth == 0 {
        return Some(1);
    }
    let check_info = CheckInfo::new(position);
    let mut list = MoveList::new();
    node_moves::<Gen>(position, &check_info, &mut list);
    let mut total = 0;
    for &m in list.as_slice() {
        if !is_legal_with::<Gen>(position, &check_info, m) {
            continue;
        }
        let undo = make_move(position, m);
        let nodes = bulk::<Gen>(position, depth - 1, &should_stop);
        unmake_move(position, m, undo);
        let nodes = nodes?;
        report(m, nodes);
        total += nodes;
    }
    Some(total)
}

/// Perft with divide in any mode, over any backend: the function `examples/perft.rs` drives.
///
/// # Errors
///
/// Only [`PerftMode::Checked`] can fail: it returns the first [`PerftMismatch`] it finds.
pub fn divide_with<S: SlidingAttacks>(
    position: &mut Position,
    depth: u8,
    mode: PerftMode,
    mut report: impl FnMut(Move, u64),
) -> Result<u64, PerftMismatch> {
    if depth == 0 {
        return Ok(1);
    }
    let check_info = CheckInfo::new_with::<S>(position);
    let mut list = MoveList::new();
    let mut path = Vec::new();
    if mode == PerftMode::Checked {
        checked_node_moves::<S>(position, &check_info, &path, &mut list)?;
    } else {
        node_moves::<S>(position, &check_info, &mut list);
    }
    let mut total = 0;
    for &m in list.as_slice() {
        if !is_legal_with::<S>(position, &check_info, m) {
            continue;
        }
        let undo = make_move(position, m);
        let nodes = match mode {
            PerftMode::Bulk => Ok(bulk::<S>(position, depth - 1, &|| false).unwrap_or_default()),
            PerftMode::Full => Ok(full::<S>(position, depth - 1)),
            PerftMode::Checked => {
                path.push(m);
                let nodes = checked::<S>(position, depth - 1, &mut path);
                path.pop();
                nodes
            }
        };
        unmake_move(position, m, undo);
        let nodes = nodes?;
        report(m, nodes);
        total += nodes;
    }
    Ok(total)
}

/// Bulk-counted leaves below `position`, or `None` if `stop` asked for the count to be
/// abandoned.
fn bulk<S: SlidingAttacks>(
    position: &mut Position,
    depth: u8,
    stop: &impl Fn() -> bool,
) -> Option<u64> {
    if depth == 0 {
        return Some(1);
    }
    let check_info = CheckInfo::new_with::<S>(position);
    let mut list = MoveList::new();
    node_moves::<S>(position, &check_info, &mut list);
    let mut nodes = 0;
    if depth == 1 {
        for &m in list.as_slice() {
            if is_legal_with::<S>(position, &check_info, m) {
                nodes += 1;
            }
        }
        return Some(nodes);
    }
    if stop() {
        return None;
    }
    for &m in list.as_slice() {
        if !is_legal_with::<S>(position, &check_info, m) {
            continue;
        }
        let undo = make_move(position, m);
        let below = bulk::<S>(position, depth - 1, stop);
        unmake_move(position, m, undo);
        nodes += below?;
    }
    Some(nodes)
}

/// Leaves below `position`, with every leaf move played.
fn full<S: SlidingAttacks>(position: &mut Position, depth: u8) -> u64 {
    if depth == 0 {
        return 1;
    }
    let check_info = CheckInfo::new_with::<S>(position);
    let mut list = MoveList::new();
    node_moves::<S>(position, &check_info, &mut list);
    let mut nodes = 0;
    for &m in list.as_slice() {
        if !is_legal_with::<S>(position, &check_info, m) {
            continue;
        }
        let undo = make_move(position, m);
        nodes += full::<S>(position, depth - 1);
        unmake_move(position, m, undo);
    }
    nodes
}

/// [`full`], with [`checked_node_moves`]' comparisons at every node.
fn checked<S: SlidingAttacks>(
    position: &mut Position,
    depth: u8,
    path: &mut Vec<Move>,
) -> Result<u64, PerftMismatch> {
    if depth == 0 {
        return Ok(1);
    }
    let check_info = CheckInfo::new_with::<S>(position);
    let mut list = MoveList::new();
    checked_node_moves::<S>(position, &check_info, path, &mut list)?;
    let mut nodes = 0;
    for &m in list.as_slice() {
        if !is_legal_with::<S>(position, &check_info, m) {
            continue;
        }
        let undo = make_move(position, m);
        path.push(m);
        let below = checked::<S>(position, depth - 1, path);
        path.pop();
        unmake_move(position, m, undo);
        nodes += below?;
    }
    Ok(nodes)
}

/// Fails if `lazy`, the filter's answer for `m`, differs from making `m`.
fn compare<S: SlidingAttacks>(
    position: &mut Position,
    m: Move,
    lazy: bool,
    path: &[Move],
) -> Result<(), PerftMismatch> {
    let eager = is_legal_by_making::<S>(position, m);
    if lazy == eager {
        Ok(())
    } else {
        Err(PerftMismatch::Legality {
            path: path.to_vec(),
            mv: m,
            lazy,
            eager,
        })
    }
}

/// What the leaves of a perft tree contain, in the Chess Programming Wiki's columns.
///
/// The definitions are the ones the wiki's `Perft_Results` tables use, confirmed against
/// python-chess, which reproduces those tables cell for cell under them:
///
/// - `captures` includes en passant;
/// - `promotions` counts each of the four promotion moves;
/// - `checks` counts every move that gives check;
/// - `discovered_checks` counts checks where the moved piece's destination is not one of the
///   checking squares;
/// - `double_checks` counts checks by two pieces;
/// - `checkmates` counts checks that leave no legal reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PerftStats {
    /// Leaf nodes.
    pub nodes: u64,
    /// Leaf moves that capture, en passant included.
    pub captures: u64,
    /// Leaf moves that capture en passant.
    pub en_passant: u64,
    /// Leaf moves that castle.
    pub castles: u64,
    /// Leaf moves that promote, one per promotion piece.
    pub promotions: u64,
    /// Leaf moves that give check.
    pub checks: u64,
    /// Checks given by a piece other than the one that moved.
    pub discovered_checks: u64,
    /// Checks by two pieces at once.
    pub double_checks: u64,
    /// Checks that leave no legal reply.
    pub checkmates: u64,
}

impl std::ops::AddAssign for PerftStats {
    fn add_assign(&mut self, other: Self) {
        self.nodes += other.nodes;
        self.captures += other.captures;
        self.en_passant += other.en_passant;
        self.castles += other.castles;
        self.promotions += other.promotions;
        self.checks += other.checks;
        self.discovered_checks += other.discovered_checks;
        self.double_checks += other.double_checks;
        self.checkmates += other.checkmates;
    }
}

/// The breakdown of the leaves `depth` plies below `position`. Every leaf is played, so this
/// runs at [`PerftMode::Full`] speed or slower.
///
/// `position` is restored before returning.
pub fn perft_stats<S: SlidingAttacks>(position: &mut Position, depth: u8) -> PerftStats {
    if depth == 0 {
        return PerftStats {
            nodes: 1,
            ..PerftStats::default()
        };
    }
    let check_info = CheckInfo::new_with::<S>(position);
    let mut list = MoveList::new();
    node_moves::<S>(position, &check_info, &mut list);
    let mut stats = PerftStats::default();
    for &m in list.as_slice() {
        if !is_legal_with::<S>(position, &check_info, m) {
            continue;
        }
        let undo = make_move(position, m);
        if depth == 1 {
            stats += leaf::<S>(position, m);
        } else {
            stats += perft_stats::<S>(position, depth - 1);
        }
        unmake_move(position, m, undo);
    }
    stats
}

/// The breakdown of one leaf: `m` has just been played to reach `position`.
fn leaf<S: SlidingAttacks>(position: &Position, m: Move) -> PerftStats {
    let mut stats = PerftStats {
        nodes: 1,
        captures: u64::from(m.is_capture()),
        en_passant: u64::from(m.flag() == MoveFlag::EnPassant),
        castles: u64::from(matches!(
            m.flag(),
            MoveFlag::KingCastle | MoveFlag::QueenCastle
        )),
        promotions: u64::from(m.is_promotion()),
        ..PerftStats::default()
    };
    let reply = CheckInfo::new_with::<S>(position);
    if reply.in_check() {
        stats.checks = 1;
        stats.discovered_checks = u64::from(!reply.checkers().contains(m.to()));
        stats.double_checks = u64::from(reply.checkers().more_than_one());
        let mut list = MoveList::new();
        evasions_with::<S>(position, &reply, &mut list);
        let escapes = list
            .as_slice()
            .iter()
            .any(|&r| is_legal_with::<S>(position, &reply, r));
        stats.checkmates = u64::from(!escapes);
    }
    stats
}

/// One position of D-40's standard suite, with the counts an outside oracle gives for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerftCase {
    /// A short name for what the position exercises.
    pub name: &'static str,
    /// The position.
    pub fen: &'static str,
    /// Leaf counts at depth 1, 2, …: index 0 is depth 1.
    pub nodes: &'static [u64],
    /// Leaf breakdowns at depth 1, 2, …, where an oracle provides them.
    pub stats: &'static [ExpectedStats],
}

/// One depth's leaf breakdown as an oracle gives it. A `None` is a cell no oracle settles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpectedStats {
    /// Leaf moves that capture, en passant included.
    pub captures: u64,
    /// Leaf moves that capture en passant.
    pub en_passant: u64,
    /// Leaf moves that castle.
    pub castles: u64,
    /// Leaf moves that promote.
    pub promotions: u64,
    /// Leaf moves that give check.
    pub checks: u64,
    /// Discovered checks, where known.
    pub discovered_checks: Option<u64>,
    /// Double checks, where known.
    pub double_checks: Option<u64>,
    /// Checkmates.
    pub checkmates: u64,
}

impl ExpectedStats {
    /// The names of the columns where `actual` disagrees with this expectation; empty when it
    /// agrees everywhere the expectation is known.
    #[must_use]
    pub fn mismatches(&self, actual: &PerftStats) -> Vec<&'static str> {
        let known = [
            ("captures", Some(self.captures), actual.captures),
            ("en passant", Some(self.en_passant), actual.en_passant),
            ("castles", Some(self.castles), actual.castles),
            ("promotions", Some(self.promotions), actual.promotions),
            ("checks", Some(self.checks), actual.checks),
            (
                "discovered checks",
                self.discovered_checks,
                actual.discovered_checks,
            ),
            ("double checks", self.double_checks, actual.double_checks),
            ("checkmates", Some(self.checkmates), actual.checkmates),
        ];
        known
            .into_iter()
            .filter(|&(_, expected, actual)| expected.is_some_and(|e| e != actual))
            .map(|(name, _, _)| name)
            .collect()
    }
}

impl fmt::Display for PerftStats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "nodes {} captures {} ep {} castles {} promotions {} checks {} discovered {} \
             double {} mates {}",
            self.nodes,
            self.captures,
            self.en_passant,
            self.castles,
            self.promotions,
            self.checks,
            self.discovered_checks,
            self.double_checks,
            self.checkmates
        )
    }
}

/// Shorthand for the suite tables below: a fully known breakdown.
const fn known(row: [u64; 8]) -> ExpectedStats {
    ExpectedStats {
        captures: row[0],
        en_passant: row[1],
        castles: row[2],
        promotions: row[3],
        checks: row[4],
        discovered_checks: Some(row[5]),
        double_checks: Some(row[6]),
        checkmates: row[7],
    }
}

/// A breakdown with the discovered and double columns unknown.
const fn partial(row: [u64; 6]) -> ExpectedStats {
    ExpectedStats {
        captures: row[0],
        en_passant: row[1],
        castles: row[2],
        promotions: row[3],
        checks: row[4],
        discovered_checks: None,
        double_checks: None,
        checkmates: row[5],
    }
}

/// The promotion-and-castling position's breakdowns, shared with its mirror image.
///
/// The wiki gives no discovered or double columns for this position; depths 1–4 have them
/// from python-chess alone, and depths 5–6 leave them unknown.
const PROMO_CASTLE_STATS: &[ExpectedStats] = &[
    known([0, 0, 0, 0, 0, 0, 0, 0]),
    known([87, 0, 6, 48, 10, 0, 0, 0]),
    known([1_021, 4, 0, 120, 38, 2, 0, 22]),
    known([131_393, 0, 7_795, 60_032, 15_492, 19, 0, 5]),
    partial([2_046_173, 6_512, 0, 329_464, 200_568, 50_562]),
    partial([210_369_132, 212, 10_882_006, 81_102_984, 26_973_664, 81_076]),
];

/// D-40's standard suite: the Chess Programming Wiki's `Perft_Results` positions 1–6, with
/// position 4 also mirrored, named for what each exercises.
///
/// # Provenance
///
/// No count here comes from recall or from this program. Checked 2026-11-26:
///
/// - **Totals at depths 1–5** agree across Stockfish 19 (`go perft`), python-chess 1.11.2 and
///   the wiki's table. Depth 6 (7 for `ep-pins`) agrees across Stockfish and the wiki. The
///   deepest entries — startpos depth 7, `ep-pins` depth 8, `middlegame` depth 6 — are the
///   wiki's alone.
/// - **Breakdowns** are the wiki's tables. python-chess reproduces them cell for cell through
///   startpos depth 5, kiwipete depth 4, `ep-pins` depth 5 and `promo-castle` depth 4; the
///   deeper rows are the wiki's alone, with one exception.
/// - **Kiwipete at depth 5** is where the wiki and python-chess part company, in two cells.
///   The wiki prints 19,883 discovered and 2,637 double checks, and flags the second itself
///   ("may be 2645 instead of 2637"). python-chess, counting every one of the 193,690,690
///   leaves, gives 19,895 and 2,645, and agrees with the wiki on every other column of that
///   row. The independent implementation's values are the ones used here.
pub const STANDARD_SUITE: &[PerftCase] = &[
    PerftCase {
        name: "startpos",
        fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
        nodes: &[
            20,
            400,
            8_902,
            197_281,
            4_865_609,
            119_060_324,
            3_195_901_860,
        ],
        stats: &[
            known([0, 0, 0, 0, 0, 0, 0, 0]),
            known([0, 0, 0, 0, 0, 0, 0, 0]),
            known([34, 0, 0, 0, 12, 0, 0, 0]),
            known([1_576, 0, 0, 0, 469, 0, 0, 8]),
            known([82_719, 258, 0, 0, 27_351, 6, 0, 347]),
            known([2_812_008, 5_248, 0, 0, 809_099, 329, 46, 10_828]),
        ],
    },
    PerftCase {
        name: "kiwipete",
        fen: "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        nodes: &[48, 2_039, 97_862, 4_085_603, 193_690_690, 8_031_647_685],
        stats: &[
            known([8, 0, 2, 0, 0, 0, 0, 0]),
            known([351, 1, 91, 0, 3, 0, 0, 0]),
            known([17_102, 45, 3_162, 0, 993, 0, 0, 1]),
            known([757_163, 1_929, 128_013, 15_172, 25_523, 42, 6, 43]),
            // python-chess's discovered and double counts; see the provenance note above.
            known([
                35_043_416, 73_365, 4_993_637, 8_392, 3_309_887, 19_895, 2_645, 30_171,
            ]),
            known([
                1_558_445_089,
                3_577_504,
                184_513_607,
                56_627_920,
                92_238_050,
                568_417,
                54_948,
                360_003,
            ]),
        ],
    },
    PerftCase {
        name: "ep-pins",
        fen: "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        nodes: &[
            14,
            191,
            2_812,
            43_238,
            674_624,
            11_030_083,
            178_633_661,
            3_009_794_393,
        ],
        stats: &[
            known([1, 0, 0, 0, 2, 0, 0, 0]),
            known([14, 0, 0, 0, 10, 0, 0, 0]),
            known([209, 2, 0, 0, 267, 3, 0, 0]),
            known([3_348, 123, 0, 0, 1_680, 106, 0, 17]),
            known([52_051, 1_165, 0, 0, 52_950, 1_292, 3, 0]),
            known([940_350, 33_325, 0, 7_552, 452_473, 26_067, 0, 2_733]),
        ],
    },
    PerftCase {
        name: "promo-castle",
        fen: "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
        nodes: &[6, 264, 9_467, 422_333, 15_833_292, 706_045_033],
        stats: PROMO_CASTLE_STATS,
    },
    PerftCase {
        name: "promo-castle-mirrored",
        fen: "r2q1rk1/pP1p2pp/Q4n2/bbp1p3/Np6/1B3NBn/pPPP1PPP/R3K2R b KQ - 0 1",
        nodes: &[6, 264, 9_467, 422_333, 15_833_292, 706_045_033],
        stats: PROMO_CASTLE_STATS,
    },
    PerftCase {
        name: "underpromo",
        fen: "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
        nodes: &[44, 1_486, 62_379, 2_103_487, 89_941_194],
        stats: &[],
    },
    PerftCase {
        name: "middlegame",
        fen: "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
        nodes: &[46, 2_079, 89_890, 3_894_594, 164_075_551, 6_923_051_137],
        stats: &[],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movegen::{Magic, RayWalk};
    use crate::notation::fen;

    fn case(name: &str) -> &'static PerftCase {
        STANDARD_SUITE
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("no suite case {name}"))
    }

    fn root(case: &PerftCase) -> Position {
        fen::parse(case.fen).unwrap_or_else(|e| panic!("{}: {e}", case.name))
    }

    /// Runs `case` in `mode` over `S` at every depth up to `max_depth`, against its counts.
    fn check_counts<S: SlidingAttacks>(name: &str, mode: PerftMode, max_depth: u8) {
        let case = case(name);
        let mut position = root(case);
        let before = position.clone(); // CLONE-OK: rec 3.6 — test scaffolding
        for depth in 1..=max_depth {
            let expected = case.nodes[usize::from(depth - 1)];
            let mut reported = 0;
            let total = divide_with::<S>(&mut position, depth, mode, |_, n| reported += n)
                .unwrap_or_else(|e| panic!("{name} at depth {depth}: {e}"));
            assert_eq!(total, expected, "{name} at depth {depth} ({mode:?})");
            assert_eq!(reported, total, "{name}: divide must sum to the total");
        }
        assert_eq!(position, before, "{name}: perft must restore the position");
    }

    #[test]
    fn depth_zero_is_one_node() {
        let mut position = Position::startpos();
        assert_eq!(perft(&mut position, 0), 1);
        assert_eq!(
            divide(&mut position, 0, || false, |_, _| panic!("no root moves")),
            Some(1)
        );
        assert_eq!(perft_stats::<Magic>(&mut position, 0).nodes, 1);
    }

    #[test]
    fn the_suite_in_bulk_mode() {
        // T0's share of the suite: depths a debug build covers in about a second. The depth-5
        // run is `standard_suite_to_depth_5` below, under --release.
        for (name, depth) in [
            ("startpos", 4),
            ("kiwipete", 3),
            ("ep-pins", 4),
            ("promo-castle", 3),
            ("promo-castle-mirrored", 3),
            ("underpromo", 3),
            ("middlegame", 3),
        ] {
            check_counts::<Magic>(name, PerftMode::Bulk, depth);
        }
    }

    #[test]
    fn the_suite_with_every_leaf_played() {
        for (name, depth) in [
            ("startpos", 3),
            ("kiwipete", 2),
            ("ep-pins", 3),
            ("promo-castle", 2),
            ("promo-castle-mirrored", 2),
            ("underpromo", 2),
            ("middlegame", 2),
        ] {
            check_counts::<Magic>(name, PerftMode::Full, depth);
        }
    }

    #[test]
    fn the_suite_checked_on_the_ray_walk() {
        // A small slice of D-40's authoritative run: no magic table, and the lazy filter
        // compared with making every pseudo-legal move at every node.
        for case in STANDARD_SUITE {
            check_counts::<RayWalk>(case.name, PerftMode::Checked, 2);
        }
    }

    #[test]
    fn the_breakdowns_match_the_oracle() {
        for (name, depth) in [
            ("startpos", 3),
            ("kiwipete", 2),
            ("ep-pins", 3),
            ("promo-castle", 2),
        ] {
            let case = case(name);
            let mut position = root(case);
            for d in 1..=depth {
                let stats = perft_stats::<Magic>(&mut position, d);
                assert_eq!(stats.nodes, case.nodes[usize::from(d - 1)], "{name} d{d}");
                let expected = case.stats[usize::from(d - 1)];
                assert!(
                    expected.mismatches(&stats).is_empty(),
                    "{name} d{d}: {:?} differ; got {stats}",
                    expected.mismatches(&stats)
                );
            }
        }
    }

    #[test]
    fn divide_reports_each_root_move_once_and_sums_to_the_total() {
        let mut position = Position::startpos();
        let mut seen = Vec::new();
        let total = divide(&mut position, 2, || false, |m, n| seen.push((m, n))).unwrap();
        assert_eq!(total, 400);
        assert_eq!(seen.len(), 20);
        assert!(seen.iter().all(|&(_, n)| n == 20));
        assert_eq!(position, Position::startpos());
    }

    #[test]
    fn a_stop_request_abandons_the_count_and_restores_the_position() {
        let mut position = Position::startpos();
        let mut reported = 0;
        assert_eq!(
            divide(&mut position, 4, || true, |_, _| reported += 1),
            None
        );
        assert_eq!(reported, 0);
        assert_eq!(position, Position::startpos());
        // A predicate that never fires changes nothing.
        assert_eq!(divide(&mut position, 3, || false, |_, _| {}), Some(8_902));
    }

    #[test]
    fn a_mismatch_names_the_path_to_reproduce_it() {
        let mismatch = PerftMismatch::Legality {
            path: vec!["e2e4".parse().unwrap(), "e7e5".parse().unwrap()],
            mv: "e1e2".parse().unwrap(),
            lazy: true,
            eager: false,
        };
        assert_eq!(
            mismatch.to_string(),
            "after `e2e4 e7e5`, is_legal says true but making the move says false for `e1e2`"
        );
        let mismatch = PerftMismatch::Evasions {
            path: vec!["f2f3".parse().unwrap(), "e7e5".parse().unwrap()],
            missing: vec!["g2g4".parse().unwrap()],
            extra: vec![],
        };
        assert_eq!(
            mismatch.to_string(),
            "after `f2f3 e7e5`, evasions miss the legal moves `g2g4` and add moves generate \
             does not make: ``"
        );
    }

    #[test]
    fn every_mode_counts_from_an_in_check_root() {
        // The root is in check, so its moves come from the evasion generator: a pinned
        // blocker, en passant taking the checking pawn, and a capturing promotion that takes a
        // knight. Counts to depth 4 from python-chess 1.11.2, generated 2026-11-27.
        let cases: [(&str, [u64; 4]); 3] = [
            ("4r1k1/8/8/b7/8/8/3N4/4K3 w - - 0 1", [3, 69, 590, 14_037]),
            ("8/8/8/3pP3/4K3/8/8/k7 w - d6 0 1", [8, 29, 214, 1_269]),
            ("2n4k/1P2K3/8/8/8/8/8/8 w - - 0 1", [11, 54, 600, 3_783]),
        ];
        for (record, counts) in cases {
            let mut position = fen::parse(record).unwrap();
            for mode in [PerftMode::Bulk, PerftMode::Full, PerftMode::Checked] {
                for (depth, expected) in (1..).zip(counts) {
                    let nodes = divide_with::<RayWalk>(&mut position, depth, mode, |_, _| {});
                    assert_eq!(nodes, Ok(expected), "{record} {mode:?} d{depth}");
                }
            }
            let mut total = 0;
            divide(&mut position, 3, || false, |_, n| total += n);
            assert_eq!(total, counts[2], "{record} divide");
        }
    }

    #[test]
    fn the_suite_is_well_formed() {
        for case in STANDARD_SUITE {
            let position = root(case);
            assert_eq!(fen::serialize(&position), case.fen, "{}", case.name);
            assert!(case.nodes.len() >= 5, "{}: T1 needs depth 5", case.name);
            assert!(case.stats.len() <= case.nodes.len(), "{}", case.name);
        }
    }

    #[test]
    #[ignore = "T1, per push in CI: depth 5 for the whole suite; `cargo test --profile perft -p voyager --lib -- --ignored`"]
    fn standard_suite_to_depth_5() {
        for case in STANDARD_SUITE {
            check_counts::<Magic>(case.name, PerftMode::Bulk, 5);
        }
    }
}
