//! Strength limiting (D-46): a search that plays a weaker move on purpose, at a stated level.
//!
//! A strength search is the ordinary search with four differences, all switched on by
//! [`Limits::strength`](super::Limits::strength):
//!
//! - it searches at most a level's node budget, single-threaded, without tablebases, from a
//!   cleared transposition table and thread state, so its result depends only on the root;
//! - before depth 1 it scores each root move by the static evaluation of the position after it
//!   (depth 0), which sees no reply at all, not even a capture;
//! - every root move gets the full window at every depth, so each has an exact score;
//! - the move it plays is drawn from the last completed iteration's root scores: each move's
//!   [`utility`] (its winning chances, roughly) sets its weight `exp((U − U_max) / τ)`.
//!
//! The level's temperature τ is how far from the best move it strays. The node budget is how
//! far it sees. A committed table maps a rating to both ([`TABLE`]).
//!
//! **The book.** A rated level opens from a book of what Lichess Rapid players of its rating
//! chose in common positions, in their proportions ([`Settings::book`]). While the position is
//! in the book, the level plays a move drawn from it, by the same seed and key, without
//! searching. A [`Level::Fixed`] level opens from it only if its settings say so.
//!
//! **Replay.** The move depends only on the scores of the deepest iteration `d` whose
//! cumulative node count `C_d` (the `nodes` of its [`Report`](super::Report)) is below the
//! budget, or of depth 0 when even depth 1 didn't finish, plus the seed and the root's key.
//! Depth 0 always completes. So one search at a large budget, logging each iteration's
//! [`Report::root_scores`](super::Report::root_scores), predicts the move at every smaller
//! budget exactly. That is how the table is fitted (`examples/strength_log.rs`).
//!
//! **Determinism.** The draw is a stateless function of the seed and the root's key, and the
//! weights use only basic IEEE operations (a private `exp`, no libm), so the same root and
//! seed give the same move on every platform, the browser's WebAssembly included.

use crate::board::Key;
use crate::eval::score::{MATE, MATE_IN_MAX_PLY, TB_WIN, TB_WIN_IN_MAX_PLY};
use crate::movegen::{Move, MoveList};

pub(crate) mod book;

/// How a search limits its strength (D-46).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Strength {
    /// The level to play at.
    pub level: Level,
    /// The game's seed. With the root's key, it fixes which move is drawn: the same position
    /// and seed always give the same move, and a new seed per game varies the games.
    pub seed: u64,
}

/// A strength level: a rating, looked up in [`TABLE`], or the two numbers directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// A Lichess Rapid rating, clamped to [`ELO_MIN`]`..=`[`ELO_MAX`] and interpolated
    /// between the table's rows. It opens from the book of its rating's players.
    Elo(u32),
    /// A node budget and temperature, for calibration and tests.
    Fixed(Settings),
}

impl Level {
    /// The node budget and temperature this level plays with.
    #[must_use]
    pub fn settings(self) -> Settings {
        match self {
            Self::Fixed(settings) => settings,
            Self::Elo(elo) => interpolate(elo),
        }
    }
}

/// What a level means to the search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// The most nodes the search may spend (depth 0 always completes, whatever this is).
    pub nodes: u64,
    /// The temperature τ, in millionths of a [`utility`] point. 0 always plays the best move.
    pub temperature: u32,
    /// The rating whose players' book it opens from, or `None` to search every move. The book
    /// pools ratings into groups (800–1099, …, 2300–2699); a rating outside them has no book.
    pub book: Option<u32>,
}

/// One row of [`TABLE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// The Lichess Rapid rating the row plays at.
    pub elo: u32,
    /// Its node budget.
    pub nodes: u64,
    /// Its temperature, in millionths of a utility point.
    pub temperature: u32,
}

/// The ratings and what they mean: rows in increasing rating, nodes not decreasing.
///
/// Calibration v2, 2026-12-08 (D-46's amendment, `docs/strength.md`). The settings were fitted by
/// `tools/strength/fit2.py` to 3.96 million positions from Lichess Rapid games: off the book, a
/// setting's mean loss of expected score (by Stockfish 19) equals that of the players of a given
/// rating, and its budget is the cheapest under which their moves are as likely as under any,
/// rising smoothly. The ratings are where those settings measured, not the players they were
/// matched to: `tools/strength/anchor_games.py` played them against 13 reproduced Lichess bots
/// rated by people, and `tools/strength/relabel.py` gave each row the rating it played at. A
/// setting matched to players rated 600 plays at about 800; one matched to 2300 plays at about
/// 2050. Rows up to 2000 are measured to within about 20 to 35 points (95%). Above that no
/// bot was rated high enough to measure them, and they carry the offset the strongest measured
/// settings showed. Strength rises at every row, and `tests/strength_calibration.rs` re-checks
/// for drift.
pub const TABLE: [Row; 32] = [
    Row {
        elo: 800,
        nodes: 556,
        temperature: 96_782,
    },
    Row {
        elo: 850,
        nodes: 724,
        temperature: 88_458,
    },
    Row {
        elo: 900,
        nodes: 757,
        temperature: 76_830,
    },
    Row {
        elo: 950,
        nodes: 1_024,
        temperature: 71_379,
    },
    Row {
        elo: 1000,
        nodes: 1_351,
        temperature: 66_690,
    },
    Row {
        elo: 1050,
        nodes: 2_048,
        temperature: 65_590,
    },
    Row {
        elo: 1100,
        nodes: 2_048,
        temperature: 59_396,
    },
    Row {
        elo: 1150,
        nodes: 2_048,
        temperature: 54_239,
    },
    Row {
        elo: 1200,
        nodes: 3_099,
        temperature: 53_813,
    },
    Row {
        elo: 1250,
        nodes: 4_981,
        temperature: 53_052,
    },
    Row {
        elo: 1300,
        nodes: 5_793,
        temperature: 50_363,
    },
    Row {
        elo: 1350,
        nodes: 6_912,
        temperature: 47_666,
    },
    Row {
        elo: 1400,
        nodes: 8_192,
        temperature: 45_633,
    },
    Row {
        elo: 1450,
        nodes: 10_021,
        temperature: 43_354,
    },
    Row {
        elo: 1500,
        nodes: 11_585,
        temperature: 41_007,
    },
    Row {
        elo: 1550,
        nodes: 11_585,
        temperature: 37_893,
    },
    Row {
        elo: 1600,
        nodes: 13_601,
        temperature: 36_095,
    },
    Row {
        elo: 1650,
        nodes: 16_384,
        temperature: 34_401,
    },
    Row {
        elo: 1700,
        nodes: 17_628,
        temperature: 31_900,
    },
    Row {
        elo: 1750,
        nodes: 26_531,
        temperature: 31_276,
    },
    Row {
        elo: 1800,
        nodes: 38_562,
        temperature: 30_681,
    },
    Row {
        elo: 1850,
        nodes: 54_707,
        temperature: 30_082,
    },
    Row {
        elo: 1900,
        nodes: 65_536,
        temperature: 28_693,
    },
    Row {
        elo: 1950,
        nodes: 73_545,
        temperature: 26_888,
    },
    Row {
        elo: 2000,
        nodes: 92_682,
        temperature: 25_751,
    },
    Row {
        elo: 2050,
        nodes: 94_651,
        temperature: 23_951,
    },
    Row {
        elo: 2100,
        nodes: 133_856,
        temperature: 22_544,
    },
    Row {
        elo: 2150,
        nodes: 189_301,
        temperature: 21_507,
    },
    Row {
        elo: 2200,
        nodes: 267_712,
        temperature: 21_012,
    },
    Row {
        elo: 2250,
        nodes: 378_603,
        temperature: 20_386,
    },
    Row {
        elo: 2300,
        nodes: 524_288,
        temperature: 19_934,
    },
    Row {
        elo: 2347,
        nodes: 524_288,
        temperature: 18_571,
    },
];

/// The lowest rating [`TABLE`] covers.
pub const ELO_MIN: u32 = TABLE[0].elo;
/// The highest rating [`TABLE`] covers.
pub const ELO_MAX: u32 = TABLE[TABLE.len() - 1].elo;
/// The rating a fresh `UCI_Elo` holds: Lichess's starting rating.
pub const ELO_DEFAULT: u32 = 1500;

/// The transposition table size, in MiB, the table was fitted with. Replacement in a table of
/// another size can change a search's nodes, so a caller that wants calibrated play gives a
/// strength search a table of this size.
pub const HASH_MB: usize = 16;

/// The centipawn scale of the winning-chances curve: the net's own, `sigmoid(cp / SCALE)`
/// being what best predicts its training games' results.
pub const CP_SCALE: i32 = 280;
const _: () = assert!(voyager_nnue::SCALE == CP_SCALE);

/// The weight of the slower curve that keeps a won position worth improving.
pub const KAPPA: f64 = 0.05;

/// The centipawn scale of that slower curve.
pub const PROGRESS_SCALE: i32 = 1000;

/// One root move's exact score in an iteration, and the reply its line expects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RootScore {
    /// The move.
    pub mv: Move,
    /// Its score from the side to move's point of view, as the search returns it.
    pub score: i32,
    /// The first move of its principal variation after it, if the line has one.
    pub reply: Option<Move>,
}

impl RootScore {
    const NONE: Self = Self {
        mv: Move::NONE,
        score: 0,
        reply: None,
    };
}

/// A fixed buffer of root scores, one per legal move at most: the search allocates nothing
/// (INVARIANT 20).
pub(crate) struct RootScores {
    scores: [RootScore; MoveList::CAPACITY],
    len: usize,
}

impl RootScores {
    /// An empty buffer.
    pub(crate) const fn new() -> Self {
        Self {
            scores: [RootScore::NONE; MoveList::CAPACITY],
            len: 0,
        }
    }

    /// Empties the buffer.
    pub(crate) const fn clear(&mut self) {
        self.len = 0;
    }

    /// Appends `score`. A root has fewer legal moves than the buffer holds.
    pub(crate) fn push(&mut self, score: RootScore) {
        if let Some(slot) = self.scores.get_mut(self.len) {
            *slot = score;
            self.len += 1;
        }
    }

    /// The scores held.
    pub(crate) fn as_slice(&self) -> &[RootScore] {
        &self.scores[..self.len]
    }

    /// Replaces the contents with `from`'s scores, in the order of `order`. A move `from`
    /// doesn't hold is skipped.
    pub(crate) fn fill_in_order(&mut self, from: &Self, order: &[Move]) {
        self.clear();
        for &m in order {
            if let Some(&score) = from.as_slice().iter().find(|s| s.mv == m) {
                self.push(score);
            }
        }
    }
}

/// A strength search's root scores (D-46). `ThreadData` keeps them boxed, so that the state a
/// full-strength search uses keeps its layout.
pub(crate) struct Buffers {
    /// The iteration under way, in search order.
    pub(crate) current: RootScores,
    /// The last completed iteration, in generation order.
    pub(crate) completed: RootScores,
}

impl Buffers {
    /// Empty buffers, on the heap.
    pub(crate) fn boxed() -> Box<Self> {
        Box::new(Self {
            current: RootScores::new(),
            completed: RootScores::new(),
        })
    }

    /// Empties both.
    pub(crate) const fn clear(&mut self) {
        self.current.clear();
        self.completed.clear();
    }

    /// Keeps the iteration that just completed, in `order`.
    pub(crate) fn complete(&mut self, order: &[Move]) {
        self.completed.fill_in_order(&self.current, order);
    }
}

/// The utility of a root score: the side to move's winning chances, plus a little for being
/// further ahead, so that a won position still has a best move.
///
/// Strictly ordered by band: every centipawn score is worth less than every tablebase win,
/// which is worth less than every mate, and a shorter mate more than a longer one. It is
/// antisymmetric, `U(−s) = 1 − U(s)`, so a draw (0, INVARIANT 18) is worth exactly ½, a lost
/// position prefers the longest resistance, and a won one avoids repetitions.
#[must_use]
pub fn utility(score: i32) -> f64 {
    if score < 0 {
        return 1.0 - utility(score.saturating_neg());
    }
    if score >= MATE_IN_MAX_PLY {
        let plies = (MATE - score).max(1);
        1.0 + KAPPA * (1.0 + 1.0 / f64::from(plies))
    } else if score >= TB_WIN_IN_MAX_PLY {
        let plies = TB_WIN - score;
        1.0 + KAPPA * (0.5 + 1.0 / (4.0 * f64::from(plies + 1)))
    } else {
        let cp = f64::from(score);
        sigmoid(cp / f64::from(CP_SCALE)) + KAPPA * (sigmoid(cp / f64::from(PROGRESS_SCALE)) - 0.5)
    }
}

/// `1 / (1 + e^−x)`.
fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + exp(-x))
}

/// Each score's weight relative to the best, `exp((U − U_max) / τ)`, in order.
fn weights(scores: &[RootScore], temperature: u32) -> impl Iterator<Item = f64> + '_ {
    let top = scores
        .iter()
        .map(|s| utility(s.score))
        .fold(f64::NEG_INFINITY, f64::max);
    let tau = f64::from(temperature) / 1e6;
    scores
        .iter()
        .map(move |s| exp((utility(s.score) - top) / tau))
}

/// The best score's index, the first of equals.
fn best_index(scores: &[RootScore]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, s) in scores.iter().enumerate() {
        if best.is_none_or(|b| s.score > scores[b].score) {
            best = Some(i);
        }
    }
    best
}

/// The probability of each move being drawn at `temperature`, into `out` (which must be as
/// long as `scores`). At temperature 0 the best move, the first of equals, has it all.
pub fn probabilities(scores: &[RootScore], temperature: u32, out: &mut [f64]) {
    out.fill(0.0);
    if temperature == 0 {
        if let Some(slot) = best_index(scores).and_then(|i| out.get_mut(i)) {
            *slot = 1.0;
        }
        return;
    }
    let total: f64 = weights(scores, temperature).sum();
    for (slot, w) in out.iter_mut().zip(weights(scores, temperature)) {
        *slot = w / total;
    }
}

/// The move a strength search plays: drawn from `scores` at `temperature`, by the seed and the
/// root's key. `None` when there are no scores.
#[must_use]
pub fn choose(scores: &[RootScore], temperature: u32, seed: u64, key: Key) -> Option<RootScore> {
    let best = best_index(scores)?;
    if temperature == 0 {
        return Some(scores[best]);
    }
    let total: f64 = weights(scores, temperature).sum();
    let target = draw(seed, key) * total;
    let mut sum = 0.0;
    for (s, w) in scores.iter().zip(weights(scores, temperature)) {
        sum += w;
        if sum > target {
            return Some(*s);
        }
    }
    scores.last().copied()
}

/// A number in `[0, 1)` that depends only on `seed` and `key`.
#[must_use]
pub fn draw(seed: u64, key: Key) -> f64 {
    let mixed = SplitMix64(seed).next() ^ key.bits();
    let bits = SplitMix64(mixed).next() >> 11;
    #[allow(
        clippy::cast_precision_loss,
        reason = "53 bits, which an f64 holds exactly"
    )]
    let numerator = bits as f64;
    numerator / 9_007_199_254_740_992.0
}

/// `SplitMix64`: a small, well-mixed generator; the seed alone fixes the sequence.
pub(crate) struct SplitMix64(pub(crate) u64);

impl SplitMix64 {
    /// The next value.
    pub(crate) const fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A value in `0..n`, for `n` a move count.
    pub(crate) fn below(&mut self, n: usize) -> usize {
        let n = u64::try_from(n).unwrap_or(u64::MAX);
        usize::try_from(self.next() % n).unwrap_or(0)
    }
}

/// `1 / n!` for `n` in `0..14`: the Taylor coefficients of `e^r`.
const INVERSE_FACTORIALS: [f64; 14] = [
    1.0,
    1.0,
    1.0 / 2.0,
    1.0 / 6.0,
    1.0 / 24.0,
    1.0 / 120.0,
    1.0 / 720.0,
    1.0 / 5_040.0,
    1.0 / 40_320.0,
    1.0 / 362_880.0,
    1.0 / 3_628_800.0,
    1.0 / 39_916_800.0,
    1.0 / 479_001_600.0,
    1.0 / 6_227_020_800.0,
];

/// `e^x` from basic IEEE operations only, so that it gives the same bits everywhere: the
/// platforms' own `exp` may differ in the last place. `x = k·ln 2 + r` with `|r| ≤ ln 2 / 2`,
/// `e^r` by its Taylor series to degree 13 (error below 10⁻¹⁷), then scaled by `2^k`. Below
/// −700 it returns 0, where no weight matters.
fn exp(x: f64) -> f64 {
    // fdlibm's split of ln 2: `k * LN2_HI` is exact for |k| < 2¹¹.
    const LN2_HI: f64 = 0.693_147_180_369_123_8;
    const LN2_LO: f64 = 1.908_214_929_270_587_7e-10;
    if x.is_nan() || x < -700.0 {
        return 0.0;
    }
    let x = x.min(700.0);
    let k = (x * std::f64::consts::LOG2_E).round();
    let r = (x - k * LN2_HI) - k * LN2_LO;
    let mut taylor = INVERSE_FACTORIALS[13];
    for &c in INVERSE_FACTORIALS[..13].iter().rev() {
        taylor = taylor * r + c;
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "k is a whole number in -1010..=1010"
    )]
    let k = k as i64;
    let biased = u64::try_from(k + 1023).unwrap_or(0);
    taylor * f64::from_bits(biased << 52)
}

/// [`Level::Elo`]'s settings: the rating clamped to the table, then linear between the rows
/// around it, in integers.
fn interpolate(elo: u32) -> Settings {
    let elo = elo.clamp(ELO_MIN, ELO_MAX);
    let above = TABLE.partition_point(|row| row.elo <= elo);
    let low = TABLE[above - 1];
    let Some(&high) = TABLE.get(above).filter(|_| low.elo != elo) else {
        return Settings {
            nodes: low.nodes,
            temperature: low.temperature,
            book: Some(elo),
        };
    };
    let (offset, span) = (elo - low.elo, high.elo - low.elo);
    Settings {
        nodes: lerp(low.nodes, high.nodes, offset, span),
        temperature: u32::try_from(lerp(
            u64::from(low.temperature),
            u64::from(high.temperature),
            offset,
            span,
        ))
        .unwrap_or(u32::MAX),
        book: Some(elo),
    }
}

/// `from + (to − from) · offset / span`, rounded towards `from`, in either direction.
fn lerp(from: u64, to: u64, offset: u32, span: u32) -> u64 {
    let (offset, span) = (u128::from(offset), u128::from(span.max(1)));
    let (from_wide, to_wide) = (u128::from(from), u128::from(to));
    let value = if to_wide >= from_wide {
        from_wide + (to_wide - from_wide) * offset / span
    } else {
        from_wide - (from_wide - to_wide) * offset / span
    };
    u64::try_from(value).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::fen;

    fn scores(values: &[i32]) -> Vec<RootScore> {
        let moves = ["e2e4", "d2d4", "g1f3", "c2c4", "b1c3", "g2g3"];
        values
            .iter()
            .zip(moves)
            .map(|(&score, m)| RootScore {
                mv: m.parse().unwrap(),
                score,
                reply: None,
            })
            .collect()
    }

    fn start_key() -> Key {
        fen::parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1")
            .unwrap()
            .key()
    }

    #[test]
    fn splitmix64_matches_the_reference_sequence() {
        // Vigna's splitmix64.c from seed 1234567.
        let mut rng = SplitMix64(1_234_567);
        let expected = [
            6_457_827_717_110_365_317,
            3_203_168_211_198_807_973,
            9_817_491_932_198_370_423,
            4_593_380_528_125_082_431,
            16_408_922_859_458_223_821,
        ];
        for value in expected {
            assert_eq!(rng.next(), value);
        }
    }

    #[test]
    fn exp_agrees_with_the_platforms_to_a_few_ulp() {
        let mut x = -699.5;
        while x < 50.0 {
            let (ours, std) = (exp(x), x.exp());
            assert!(
                (ours - std).abs() <= 4.0 * f64::EPSILON * std,
                "{x}: {ours} vs {std}"
            );
            x += 0.173;
        }
        assert_eq!(exp(0.0).to_bits(), 1.0_f64.to_bits());
        assert_eq!(exp(-701.0), 0.0);
        assert_eq!(exp(f64::NEG_INFINITY), 0.0);
    }

    #[test]
    fn utility_is_ordered_by_band_and_antisymmetric() {
        assert_eq!(utility(0).to_bits(), 0.5_f64.to_bits());
        for s in -4000..4000 {
            assert!(utility(s) < utility(s + 1), "{s}");
        }
        let largest_cp = TB_WIN_IN_MAX_PLY - 1;
        let ladder = [
            largest_cp,
            TB_WIN_IN_MAX_PLY,
            TB_WIN - 1,
            TB_WIN,
            MATE_IN_MAX_PLY,
            MATE - 2,
            MATE - 1,
        ];
        for pair in ladder.windows(2) {
            assert!(utility(pair[0]) < utility(pair[1]), "{pair:?}");
        }
        for s in [1, 37, 900, largest_cp, TB_WIN - 3, MATE - 5] {
            let sum = utility(s) + utility(-s);
            assert!((sum - 1.0).abs() < 1e-12, "{s}: {sum}");
        }
    }

    #[test]
    fn the_table_is_ordered_and_interpolates_in_integers() {
        for pair in TABLE.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            assert!(low.elo < high.elo && low.nodes <= high.nodes);
        }
        let row = |r: Row| Settings {
            nodes: r.nodes,
            temperature: r.temperature,
            book: Some(r.elo),
        };
        let last = TABLE[TABLE.len() - 1];
        let cases = [
            (0, row(TABLE[0])),
            (ELO_MIN, row(TABLE[0])),
            (1000, row(TABLE[4])),
            // Between 800 (556 nodes, 96,782) and 850 (724, 88,458), 33 points in: each value
            // rounds towards the lower row's, up for the nodes and down for the temperature.
            (
                833,
                Settings {
                    nodes: 666,
                    temperature: 91_289,
                    book: Some(833),
                },
            ),
            // Between 1100 and 1150, at the same budget: only the temperature moves.
            (
                1120,
                Settings {
                    nodes: 2_048,
                    temperature: 57_334,
                    book: Some(1120),
                },
            ),
            (ELO_MAX, row(last)),
            (u32::MAX, row(last)),
        ];
        for (elo, expected) in cases {
            assert_eq!(Level::Elo(elo).settings(), expected, "{elo}");
        }
        let fixed = Settings {
            nodes: 9,
            temperature: 7,
            book: None,
        };
        assert_eq!(Level::Fixed(fixed).settings(), fixed);
    }

    #[test]
    fn probabilities_sum_to_one_and_follow_the_scores() {
        let list = scores(&[30, -200, 31, 0, 31]);
        let mut p = vec![0.0; list.len()];
        probabilities(&list, 20_000, &mut p);
        assert!((p.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        assert!(p[1] < p[3] && p[3] < p[0] && p[0] < p[2]);
        assert_eq!(p[2].to_bits(), p[4].to_bits());
        probabilities(&list, 0, &mut p);
        assert_eq!(p, [0.0, 0.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn choose_is_a_function_of_seed_and_key() {
        let list = scores(&[30, -200, 31, 0, 31]);
        let key = start_key();
        assert_eq!(choose(&[], 50_000, 1, key), None);
        for seed in 0..50 {
            assert_eq!(
                choose(&list, 50_000, seed, key),
                choose(&list, 50_000, seed, key)
            );
            // Temperature 0: the best, the first of equals; a tiny one, the best too.
            assert_eq!(choose(&list, 0, seed, key), Some(list[2]));
            let tiny = choose(&list, 1, seed, key).unwrap();
            assert_eq!(tiny.score, 31);
        }
    }

    #[test]
    fn choose_draws_by_the_probabilities() {
        let list = scores(&[30, -200, 31, 0, 31, -40]);
        let temperature = 30_000;
        let mut p = vec![0.0; list.len()];
        probabilities(&list, temperature, &mut p);
        let key = start_key();
        let trials = 4_000_u32;
        let mut counts = vec![0_u32; list.len()];
        for seed in 0..u64::from(trials) {
            let chosen = choose(&list, temperature, seed, key).unwrap();
            let i = list.iter().position(|s| *s == chosen).unwrap();
            counts[i] += 1;
        }
        for (i, (&count, &prob)) in counts.iter().zip(&p).enumerate() {
            let expected = prob * f64::from(trials);
            let sd = (expected * (1.0 - prob)).sqrt();
            assert!(
                (f64::from(count) - expected).abs() <= 5.0 * sd + 1.0,
                "move {i}: {count} draws, {expected:.0} expected"
            );
        }
    }

    #[test]
    fn draws_are_uniform_enough() {
        let key = start_key();
        let n = 10_000_u32;
        let mean = (0..u64::from(n)).map(|seed| draw(seed, key)).sum::<f64>() / f64::from(n);
        assert!((mean - 0.5).abs() < 0.02, "{mean}");
        assert!((0..1000).all(|seed| (0.0..1.0).contains(&draw(seed, key))));
    }

    #[test]
    fn root_scores_refill_in_a_given_order() {
        let list = scores(&[1, 2, 3]);
        let mut from = RootScores::new();
        for &s in list.iter().rev() {
            from.push(s);
        }
        let order: Vec<Move> = list.iter().map(|s| s.mv).collect();
        let mut to = RootScores::new();
        to.fill_in_order(&from, &order);
        assert_eq!(to.as_slice(), list.as_slice());
    }
}
