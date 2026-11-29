//! D-33's Syzygy tablebases, probed through `pyrrhic-rs`: WDL inside the search, DTZ at the
//! root.
//!
//! # The crate, and the two rules it imposes
//!
//! `pyrrhic-rs` (MIT) is a transliteration of the Pyrrhic and Fathom probing code (both MIT),
//! with a safe wrapper over `unsafe` internals and process-wide state. Two of its properties
//! shape this module:
//! - **One instance per process.** Opening tables while another [`Syzygy`] is alive fails with
//!   [`SyzygyError::AlreadyOpen`]. Changing `SyzygyPath` drops the old instance first.
//! - **DTZ is single-handle only.** The root probe refuses to run once the crate's own handle
//!   has been cloned. So [`Syzygy`] isn't `Clone`, and the search threads share it by
//!   reference, the way they share the transposition table. WDL probes are safe from any
//!   number of threads at once.
//!
//! # How the search uses it
//!
//! - **WDL** at a node below the root, outside quiescence, when the position has few enough
//!   pieces, no castling rights and a halfmove clock of 0: a win or loss becomes a score in
//!   D-26's tablebase band, exempt from mate-ply adjustment (INVARIANT 16). A cursed win or
//!   blessed loss is a draw, because the fifty-move rule makes it one.
//! - **DTZ** at the root: the root's best move by distance to zeroing is played without a
//!   search. It always converts, and never runs into the fifty-move rule.

use pyrrhic_rs::{
    DtzProbeValue, EngineAdapter, Piece as TbPiece, TBError, TableBases, WdlProbeResult,
};
use thiserror::Error;

use super::draw_score;
use crate::board::{Bitboard, Color, PieceKind, Position, Square};
use crate::eval::score::TB_WIN;
use crate::movegen::{
    self, CheckInfo, Magic, Move, MoveList, SlidingAttacks, king_attacks, knight_attacks,
    pawn_attacks,
};

/// Why tables couldn't be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SyzygyError {
    /// Another set of tables is still open in this process.
    #[error("Syzygy tables are already open; close them first")]
    AlreadyOpen,
    /// The path holds no Syzygy tables.
    #[error("no Syzygy tables found")]
    NoTables,
    /// The tables couldn't be read.
    #[error("the Syzygy tables couldn't be initialised")]
    InitFailed,
    /// A directory contains a `:`, which `pyrrhic-rs` would read as a separator: on Windows, a
    /// drive letter.
    #[error(
        "a Syzygy directory can't contain ':'; leave out the drive letter (\\syzygy on the engine's drive)"
    )]
    Colon,
}

/// What separates the directories in `SyzygyPath`: `;` on Windows, where a drive letter is
/// followed by `:`, and `:` elsewhere. Other engines use the same convention.
pub const PATH_SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

/// `path`'s directories, split on `separator` and rejoined the only way `pyrrhic-rs` 0.2.0 reads
/// them: `:`-separated on every platform, with no empty segment. It reads past its buffer on an
/// empty segment (a trailing `:`), and never releases its one-instance flag after an empty
/// path, so neither reaches it. A directory with a `:` of its own can't be passed at all.
fn prober_path(path: &str, separator: char) -> Result<String, SyzygyError> {
    let directories: Vec<&str> = path
        .split(separator)
        .filter(|directory| !directory.trim().is_empty())
        .collect();
    if directories.is_empty() {
        return Err(SyzygyError::NoTables);
    }
    if directories.iter().any(|directory| directory.contains(':')) {
        return Err(SyzygyError::Colon);
    }
    Ok(directories.join(":"))
}

/// A position's tablebase result for the side to move, with the fifty-move rule applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wdl {
    /// The side to move wins.
    Win,
    /// A draw, including a win or loss the fifty-move rule turns into one.
    Draw,
    /// The side to move loses.
    Loss,
}

impl Wdl {
    /// The result `probe` gives, cursed wins and blessed losses counted as draws.
    const fn from_probe(probe: WdlProbeResult) -> Self {
        match probe {
            WdlProbeResult::Win => Self::Win,
            WdlProbeResult::Loss => Self::Loss,
            WdlProbeResult::CursedWin | WdlProbeResult::Draw | WdlProbeResult::BlessedLoss => {
                Self::Draw
            }
        }
    }
}

/// Open Syzygy tables. Shared by reference, never cloned (see the module docs).
pub struct Syzygy {
    /// The crate's handle.
    tables: TableBases<Adapter>,
    /// The most pieces, kings included, the open tables cover.
    max_pieces: u32,
}

impl core::fmt::Debug for Syzygy {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Syzygy")
            .field("max_pieces", &self.max_pieces)
            .finish_non_exhaustive()
    }
}

impl Syzygy {
    /// Opens the tables under `path`, a list of directories separated by [`PATH_SEPARATOR`].
    ///
    /// # Errors
    ///
    /// [`SyzygyError::AlreadyOpen`] while another [`Syzygy`] is alive, [`SyzygyError::NoTables`]
    /// when the path holds no tables, [`SyzygyError::Colon`] when a directory contains a `:`,
    /// and [`SyzygyError::InitFailed`] when the tables can't be read.
    pub fn open(path: &str) -> Result<Self, SyzygyError> {
        let path = prober_path(path, PATH_SEPARATOR)?;
        let tables = TableBases::<Adapter>::new(&path).map_err(|error| match error {
            TBError::AlreadyInitialized => SyzygyError::AlreadyOpen,
            TBError::BadPath => SyzygyError::NoTables,
            _ => SyzygyError::InitFailed,
        })?;
        // `pyrrhic-rs` 0.2.0 registers every table name whether or not its file exists (its
        // `test_tb` reports a missing file as -1, which its caller reads as present), so its
        // own `max_pieces` is always 7 and a wrong path opens without complaint. What is
        // really there is found by probing one position per piece count instead. A table
        // whose file is missing fails once and is remembered as missing.
        let mut tables = Self {
            tables,
            max_pieces: 7,
        };
        tables.max_pieces = SAMPLES
            .iter()
            .take_while(|sample| {
                crate::notation::fen::parse(sample)
                    .is_ok_and(|position| tables.probe_wdl(&position).is_some())
            })
            .count()
            .try_into()
            .map_or(0, |found: u32| found + 2);
        if tables.max_pieces < 3 {
            return Err(SyzygyError::NoTables);
        }
        Ok(tables)
    }

    /// The most pieces, kings included, the open tables cover.
    #[must_use]
    pub const fn max_pieces(&self) -> u32 {
        self.max_pieces
    }

    /// Whether `position` is small enough to probe, and has no castling rights. One popcount
    /// and one comparison, read from the position's own state (D-33).
    fn covers(&self, position: &Position) -> bool {
        position.occupied().count() <= self.max_pieces && position.castling().is_empty()
    }

    /// The WDL result of `position` for the side to move, or `None` when it isn't covered or
    /// its halfmove clock isn't 0. With moves since the last capture or pawn move, WDL alone
    /// can't say whether the fifty-move rule intervenes.
    #[must_use]
    pub fn probe_wdl(&self, position: &Position) -> Option<Wdl> {
        if position.halfmove_clock() != 0 || !self.covers(position) {
            return None;
        }
        let [white, black, kings, queens, rooks, bishops, knights, pawns] = boards(position);
        self.tables
            .probe_wdl(
                white,
                black,
                kings,
                queens,
                rooks,
                bishops,
                knights,
                pawns,
                ep_square(position),
                position.side_to_move() == Color::White,
            )
            .ok()
            .map(Wdl::from_probe)
    }

    /// The root's best move by distance to zeroing, and the root's result, or `None` when the
    /// position isn't covered, has no legal move, or the probe fails. The fifty-move rule is
    /// taken into account from the position's halfmove clock.
    ///
    /// Not safe to call while other threads probe: only a single-threaded search calls it,
    /// and `search_threads` hands every root it covers to that path before starting helpers.
    #[must_use]
    pub fn probe_root(&self, position: &Position) -> Option<(Move, Wdl)> {
        if !self.covers(position) {
            return None;
        }
        let [white, black, kings, queens, rooks, bishops, knights, pawns] = boards(position);
        let probe = self
            .tables
            .probe_root(
                white,
                black,
                kings,
                queens,
                rooks,
                bishops,
                knights,
                pawns,
                u32::from(position.halfmove_clock()),
                ep_square(position),
                position.side_to_move() == Color::White,
            )
            .ok()?;
        let DtzProbeValue::DtzResult(best) = probe.root else {
            return None;
        };
        let promotion = match best.promotion {
            TbPiece::Queen => Some(PieceKind::Queen),
            TbPiece::Rook => Some(PieceKind::Rook),
            TbPiece::Bishop => Some(PieceKind::Bishop),
            TbPiece::Knight => Some(PieceKind::Knight),
            TbPiece::Pawn | TbPiece::King => None,
        };
        let m = legal_move(position, best.from_square, best.to_square, promotion)?;
        Some((m, Wdl::from_probe(best.wdl)))
    }
}

/// The score of a tablebase result `ply` plies from the root, from the side to move's point of
/// view: a win or loss in D-26's tablebase band, nearer the edge the sooner it is reached, and
/// a draw through `draw_score` (INVARIANT 18).
#[must_use]
pub(crate) const fn score(wdl: Wdl, ply: usize) -> i32 {
    // `ply` is below `MAX_PLY`, so this stays in the band.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        reason = "ply < MAX_PLY = 256"
    )]
    let ply = ply as i32;
    match wdl {
        Wdl::Win => TB_WIN - ply,
        Wdl::Loss => -(TB_WIN - ply),
        Wdl::Draw => draw_score(0),
    }
}

/// One position per piece count, 3 to 7, each in a table every complete set of that size
/// holds: the largest that probes is the largest the open tables cover. Knights only, none
/// able to capture: a probe resolves captures first, and a winning one would answer without
/// reading the position's own table.
const SAMPLES: [&str; 5] = [
    "k7/8/8/8/8/8/8/4K1N1 w - - 0 1",
    "k7/8/8/8/8/8/8/n3K1N1 w - - 0 1",
    "k7/8/8/8/8/8/8/n3KNN1 w - - 0 1",
    "kn6/8/8/8/8/8/8/n3KNN1 w - - 0 1",
    "kn6/8/8/8/8/8/8/n2NKNN1 w - - 0 1",
];

/// The legal move from `from` to `to` with `promotion`, matched against the engine's own
/// generator rather than rebuilt from the squares (D-38's rule for move tokens).
fn legal_move(position: &Position, from: u8, to: u8, promotion: Option<PieceKind>) -> Option<Move> {
    let check_info = CheckInfo::new(position);
    let mut list = MoveList::new();
    movegen::generate(position, &mut list);
    list.as_slice().iter().copied().find(|&m| {
        m.from().index() == from
            && m.to().index() == to
            && m.promotion() == promotion
            && movegen::is_legal(position, &check_info, m)
    })
}

/// The bitboards the crate takes: white, black, then kings, queens, rooks, bishops, knights
/// and pawns of both colours.
fn boards(position: &Position) -> [u64; 8] {
    let kind = |kind| position.by_kind(kind).bits();
    [
        position.by_color(Color::White).bits(),
        position.by_color(Color::Black).bits(),
        kind(PieceKind::King),
        kind(PieceKind::Queen),
        kind(PieceKind::Rook),
        kind(PieceKind::Bishop),
        kind(PieceKind::Knight),
        kind(PieceKind::Pawn),
    ]
}

/// The en passant square as the crate takes it: its index, or 0 for none.
fn ep_square(position: &Position) -> u32 {
    position
        .en_passant()
        .map_or(0, |square| u32::from(square.index()))
}

/// The engine's attack generation, as the crate asks for it.
#[derive(Debug, Clone, Copy)]
struct Adapter;

impl Adapter {
    /// The square at `index`. The crate only passes squares in `0..64`.
    fn square(index: u64) -> Square {
        Square::ALL[usize::try_from(index % 64).unwrap_or(0)]
    }
}

impl EngineAdapter for Adapter {
    fn pawn_attacks(color: pyrrhic_rs::Color, square: u64) -> u64 {
        let color = match color {
            pyrrhic_rs::Color::White => Color::White,
            pyrrhic_rs::Color::Black => Color::Black,
        };
        pawn_attacks(color, Self::square(square)).bits()
    }

    fn knight_attacks(square: u64) -> u64 {
        knight_attacks(Self::square(square)).bits()
    }

    fn bishop_attacks(square: u64, occupied: u64) -> u64 {
        Magic::bishop_attacks(Self::square(square), Bitboard::from_bits(occupied)).bits()
    }

    fn rook_attacks(square: u64, occupied: u64) -> u64 {
        Magic::rook_attacks(Self::square(square), Bitboard::from_bits(occupied)).bits()
    }

    fn queen_attacks(square: u64, occupied: u64) -> u64 {
        Self::bishop_attacks(square, occupied) | Self::rook_attacks(square, occupied)
    }

    fn king_attacks(square: u64) -> u64 {
        king_attacks(Self::square(square)).bits()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::movegen::RayWalk;
    use crate::notation::fen;
    use std::sync::{Mutex, MutexGuard};

    /// Serialises every test that opens tables: the crate allows one instance per process.
    static OPEN: Mutex<()> = Mutex::new(());

    /// The lock every test that opens tables holds: the prober allows one set per process.
    pub(crate) fn lock() -> MutexGuard<'static, ()> {
        OPEN.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Open tables, and the lock that keeps them the only ones. The tables close before the
    /// lock is released: fields drop in declaration order.
    pub(crate) struct Open {
        /// The tables.
        pub(crate) tables: Syzygy,
        /// Held until the tables have closed.
        _guard: MutexGuard<'static, ()>,
    }

    /// The tables under `VOYAGER_SYZYGY`, or `None` when the variable isn't set.
    pub(crate) fn tables() -> Option<Open> {
        let path = std::env::var("VOYAGER_SYZYGY").ok()?;
        let guard = lock();
        let tables = Syzygy::open(&path).expect("VOYAGER_SYZYGY holds Syzygy tables");
        Some(Open {
            tables,
            _guard: guard,
        })
    }

    #[test]
    fn the_adapter_is_the_engines_attack_generation() {
        let occupancies = [0, 0x0000_0018_2400_0000, 0x00FF_0000_0000_FF00, u64::MAX];
        for square in Square::ALL {
            let index = u64::from(square.index());
            assert_eq!(
                Adapter::knight_attacks(index),
                knight_attacks(square).bits()
            );
            assert_eq!(Adapter::king_attacks(index), king_attacks(square).bits());
            assert_eq!(
                Adapter::pawn_attacks(pyrrhic_rs::Color::Black, index),
                pawn_attacks(Color::Black, square).bits()
            );
            for occupied in occupancies {
                let occupancy = Bitboard::from_bits(occupied);
                assert_eq!(
                    Adapter::queen_attacks(index, occupied),
                    (RayWalk::rook_attacks(square, occupancy)
                        | RayWalk::bishop_attacks(square, occupancy))
                    .bits()
                );
            }
        }
    }

    #[test]
    fn paths_reach_the_prober_colon_separated_and_without_empty_segments() {
        assert_eq!(prober_path("/a::/b:", ':'), Ok("/a:/b".to_owned()));
        assert_eq!(prober_path(" : ", ':'), Err(SyzygyError::NoTables));
        // Windows: `;` separates, and a drive letter's `:` can't be passed on.
        assert_eq!(
            prober_path("\\syzygy;;tb\\345;", ';'),
            Ok("\\syzygy:tb\\345".to_owned())
        );
        assert_eq!(prober_path("C:\\syzygy", ';'), Err(SyzygyError::Colon));
        assert_eq!(prober_path(";", ';'), Err(SyzygyError::NoTables));
    }

    #[test]
    fn a_path_without_tables_is_reported() {
        let _guard = lock();
        // Empty segments included: a trailing `:` once sent the prober past its buffer.
        for path in ["/no/such/syzygy/dir", "/no/such/dir:", ":", "", " : "] {
            assert_eq!(
                Syzygy::open(path).err(),
                Some(SyzygyError::NoTables),
                "{path:?}"
            );
        }
        // And the prober is still usable afterwards.
        assert_eq!(Syzygy::open("/no/such").err(), Some(SyzygyError::NoTables));
    }

    #[test]
    fn known_results() {
        // Bound whole: a `..` pattern would drop the lock at the end of the `let`.
        let Some(open) = tables() else {
            eprintln!("VOYAGER_SYZYGY unset: skipped");
            return;
        };
        let tables = &open.tables;
        assert_eq!(tables.max_pieces(), 5);
        let cases = [
            ("8/8/8/4k3/8/8/8/4KQ2 w - - 0 1", Some(Wdl::Win)),
            ("8/8/8/4k3/8/8/8/4KQ2 b - - 0 1", Some(Wdl::Loss)),
            ("8/8/3r4/5k2/8/8/2R5/4K3 w - - 0 1", Some(Wdl::Draw)),
            ("8/8/8/4k3/8/8/8/2B1KN2 w - - 0 1", Some(Wdl::Win)),
            // Not probed: a halfmove clock above 0, castling rights, too many pieces.
            ("8/8/8/4k3/8/8/8/4KQ2 w - - 1 1", None),
            ("4k3/8/8/8/8/8/8/R3K3 w Q - 0 1", None),
            ("4k3/8/8/8/8/8/PP6/RN2K3 w - - 0 1", None),
        ];
        for (text, expected) in cases {
            assert_eq!(
                tables.probe_wdl(&fen::parse(text).unwrap()),
                expected,
                "{text}"
            );
        }
    }

    /// Every legal KPK position with a halfmove clock of 0, against S7.3's bitbase. Each
    /// checks the other: they were built by different code from nothing in common.
    #[test]
    fn wdl_agrees_with_the_kpk_bitbase() {
        // Bound whole: a `..` pattern would drop the lock at the end of the `let`.
        let Some(open) = tables() else {
            eprintln!("VOYAGER_SYZYGY unset: skipped");
            return;
        };
        let tables = &open.tables;
        let mut checked = 0;
        for index in 0..super::super::kpk::POSITIONS {
            let Some(position) = super::super::kpk::tests::position(index) else {
                continue;
            };
            let strong_to_move = position.side_to_move() == Color::White;
            let expected = match (super::super::kpk::probe(&position), strong_to_move) {
                (Some(true), true) => Wdl::Win,
                (Some(true), false) => Wdl::Loss,
                _ => Wdl::Draw,
            };
            let text = {
                let mut buf = [0; fen::MAX_FEN_LEN];
                fen::write_into(&position, &mut buf).to_owned()
            };
            assert_eq!(tables.probe_wdl(&position), Some(expected), "{text}");
            checked += 1;
        }
        assert!(checked > 150_000, "{checked}");
    }

    #[test]
    fn the_root_move_converts_or_holds() {
        // Bound whole: a `..` pattern would drop the lock at the end of the `let`.
        let Some(open) = tables() else {
            eprintln!("VOYAGER_SYZYGY unset: skipped");
            return;
        };
        let tables = &open.tables;
        // Mate in one with the queen, and only one: Qb8#.
        let mate = fen::parse("7k/8/6K1/8/8/8/8/1Q6 w - - 0 1").unwrap();
        let (m, wdl) = tables.probe_root(&mate).unwrap();
        assert_eq!(wdl, Wdl::Win);
        assert_eq!(m.to_string(), "b1b8");
        // KRvKR: a draw, and the move keeps it.
        let drawn = fen::parse("8/8/3r4/5k2/8/8/2R5/4K3 w - - 0 1").unwrap();
        assert_eq!(
            tables.probe_root(&drawn).map(|(_, wdl)| wdl),
            Some(Wdl::Draw)
        );
        // Checkmated: no move.
        let mated = fen::parse("7k/6Q1/6K1/8/8/8/8/8 b - - 0 1").unwrap();
        assert_eq!(tables.probe_root(&mated), None);
    }
}
