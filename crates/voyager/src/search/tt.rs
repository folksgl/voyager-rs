//! The transposition table (D-19): the only search data threads share (INVARIANT 19).
//!
//! The table is a flat array of 64-byte [buckets](Bucket), one cache line each, and every bucket
//! holds four 16-byte entries. The array is `voyager_sys::CacheLines`, on memory Linux backs
//! with huge pages, and [`TranspositionTable::prefetch`] starts loading a bucket ahead of its
//! probe (D-19, amended 2026-12-02). An entry is two `AtomicU64` words:
//!
//! | Word | Contents |
//! | --- | --- |
//! | `data` | move (bits 0–15), score (16–31), static eval (32–47), depth (48–55), bound (56–57), generation (58–63) |
//! | `check` | `key ^ data` |
//!
//! **Verification.** A probe accepts an entry only when `check ^ data` equals the full 64-bit
//! key. One comparison rejects both kinds of wrong answer:
//! - a different position that landed in the same bucket;
//! - a torn entry, read halfway through another thread's store.
//!
//! The words are loaded and stored with `Relaxed` atomics. A race is therefore defined behaviour
//! in safe Rust, and on x86-64 it compiles to the plain `mov` the C++ version uses (D-19's
//! departure from D-2).
//!
//! **The bucket** for a key is the high half of `key × bucket count` (D-19, amended
//! 2026-11-27). That is a multiply and a shift, and it works for any number of buckets, so a
//! `Hash` value that isn't a power of two still uses all the memory it asked for.
//!
//! **What the API enforces:**
//! - [`TranspositionTable::store`] takes the search window, never a bound. The bound is derived
//!   inside, at this single store site (INVARIANT 13).
//! - A stored move comes back only through [`TtHit::best_move`], which runs
//!   [`movegen::is_pseudo_legal`] first (INVARIANT 15). The caller still runs `is_legal` before
//!   playing it.
//! - Mate scores are ply-adjusted on the way in and on the way out. The tablebase band is
//!   exempt (INVARIANT 16).
//!
//! What it leaves to the search: checking the abort flag before a store (INVARIANT 29).

use std::fmt;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use voyager_sys::{CacheLine, CacheLines, LINE_WORDS};

use crate::board::{Key, Position};
use crate::eval::score::{MATE, MATE_IN_MAX_PLY, MAX_PLY};
use crate::movegen::{self, Move};

/// Entries per bucket (CONSTANTS, D-19).
const ENTRIES: usize = 4;

/// One cache line of four entries, each `[data, check]`: words `2i` and `2i + 1` of the line.
///
/// The alignment is the line's own (D-19), because a bare `Vec<AtomicU64>` can't promise it.
type Bucket = CacheLine;

const _: () = assert!(LINE_WORDS == 2 * ENTRIES);

/// The entries of `bucket`, each `[data, check]`.
fn entries(bucket: &Bucket) -> &[[AtomicU64; 2]] {
    bucket.0.as_chunks::<2>().0
}

/// How many entries `hashfull` samples. 250 buckets, so the count is already in permille.
const HASHFULL_SAMPLE: usize = 1000;
const _: () = assert!(HASHFULL_SAMPLE.is_multiple_of(ENTRIES));

/// Stored depth is `depth + DEPTH_OFFSET`, so quiescence can store depths 0 and −1 in a `u8`.
const DEPTH_OFFSET: i32 = 1;
/// The shallowest storable depth.
const DEPTH_MIN: i32 = -DEPTH_OFFSET;
/// The deepest storable depth. Deeper results are stored as this, which no search reaches:
/// iterative deepening stops at 255 plies.
const DEPTH_MAX: i32 = u8::MAX as i32 - DEPTH_OFFSET;

/// A keep margin no entry can beat: with it, [`TranspositionTable::store`] always overwrites.
pub(crate) const KEEP_NOTHING: i32 = DEPTH_MAX - DEPTH_MIN;

/// The bits of the generation counter an entry keeps. The table's `age` wraps at 256; entries
/// compare its low six bits.
const GENERATION_MASK: u8 = 0x3F;

/// The static-eval field's "none". It lies outside every D-26 band, since |score| ≤ 32001.
const EVAL_NONE: i16 = i16::MIN;

const SCORE_SHIFT: u32 = 16;
const EVAL_SHIFT: u32 = 32;
const DEPTH_SHIFT: u32 = 48;
const BOUND_SHIFT: u32 = 56;
const GENERATION_SHIFT: u32 = 58;
const _: () = assert!(GENERATION_SHIFT + GENERATION_MASK.count_ones() == u64::BITS);

/// What a stored score says about the position's true value.
///
/// The discriminants are the stored codes. Code 0 marks an empty slot, so a zeroed entry
/// never hits, not even for a probe whose key is 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bound {
    /// The search failed low: the true value is at most the score.
    Upper = 1,
    /// The search failed high: the true value is at least the score.
    Lower = 2,
    /// The score is the true value at this depth.
    Exact = 3,
}

impl Bound {
    /// The bound a fail-soft score proves against the window it was searched with (D-17).
    ///
    /// This is the only place a bound is chosen. A pruned return is stored with the bound its
    /// score actually proves against the original window, never with one a return path asserts
    /// (INVARIANT 13).
    const fn from_window(score: i32, alpha: i32, beta: i32) -> Self {
        if score <= alpha {
            Self::Upper
        } else if score >= beta {
            Self::Lower
        } else {
            Self::Exact
        }
    }
}

/// An entry's `data` word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Data(u64);

// Every cast below narrows a field that a shift and mask have already cut to its width.
#[allow(clippy::cast_possible_truncation)]
impl Data {
    /// Packs one entry. `score` is already in table form (see [`to_tt`]).
    fn pack(
        mv: Move,
        score: i32,
        static_eval: Option<i32>,
        depth: i32,
        bound: Bound,
        generation: u8,
    ) -> Self {
        debug_assert!(score.abs() <= MATE, "table score {score} is outside ±MATE");
        let eval = static_eval.map_or(EVAL_NONE, |e| {
            debug_assert!(narrow(e) != EVAL_NONE, "static eval {e} collides with none");
            narrow(e)
        });
        let depth = (depth.clamp(DEPTH_MIN, DEPTH_MAX) + DEPTH_OFFSET).cast_unsigned();
        Self(
            u64::from(mv.bits())
                | u64::from(narrow(score).cast_unsigned()) << SCORE_SHIFT
                | u64::from(eval.cast_unsigned()) << EVAL_SHIFT
                | u64::from(depth) << DEPTH_SHIFT
                | (bound as u64) << BOUND_SHIFT
                | u64::from(generation & GENERATION_MASK) << GENERATION_SHIFT,
        )
    }

    const fn mv(self) -> Move {
        Move::from_bits(self.0 as u16)
    }

    /// The score in table form.
    fn score(self) -> i32 {
        i32::from(((self.0 >> SCORE_SHIFT) as u16).cast_signed())
    }

    fn static_eval(self) -> Option<i32> {
        let eval = ((self.0 >> EVAL_SHIFT) as u16).cast_signed();
        (eval != EVAL_NONE).then_some(i32::from(eval))
    }

    fn depth(self) -> i32 {
        i32::from((self.0 >> DEPTH_SHIFT) as u8) - DEPTH_OFFSET
    }

    /// The bound, or `None` for an empty slot.
    const fn bound(self) -> Option<Bound> {
        match (self.0 >> BOUND_SHIFT) & 0b11 {
            1 => Some(Bound::Upper),
            2 => Some(Bound::Lower),
            3 => Some(Bound::Exact),
            _ => None,
        }
    }

    const fn generation(self) -> u8 {
        (self.0 >> GENERATION_SHIFT) as u8
    }

    const fn with_move(self, mv: Move) -> Self {
        Self(self.0 & !0xFFFF | mv.bits() as u64)
    }
}

/// `value` as an `i16`, saturating. Every caller's value already fits; the saturation only
/// keeps a bug from wrapping a win into a loss.
fn narrow(value: i32) -> i16 {
    i16::try_from(value).unwrap_or(if value < 0 { i16::MIN } else { i16::MAX })
}

/// `ply` as an `i32`. The search never goes deeper than `MAX_PLY`.
fn ply_i32(ply: usize) -> i32 {
    debug_assert!(ply <= MAX_PLY as usize, "ply {ply} is past MAX_PLY");
    i32::try_from(ply).map_or(MAX_PLY, |p| p.min(MAX_PLY))
}

/// A search score as stored: a mate score is converted from "distance from the root" to
/// "distance from this node" (INVARIANT 16). Tablebase and normal scores pass unchanged.
const fn to_tt(score: i32, ply: i32) -> i32 {
    if score >= MATE_IN_MAX_PLY {
        score + ply
    } else if score <= -MATE_IN_MAX_PLY {
        score - ply
    } else {
        score
    }
}

/// The inverse of [`to_tt`]: a stored mate distance, seen from a node `ply` plies from the root.
///
/// The result never leaves the mate band. A mate found far from a node can be probed deep
/// enough that its distance from the root passes `MAX_PLY`. The score then stays at the
/// band's edge, still a mate, rather than falling into the tablebase band.
fn from_tt(stored: i32, ply: i32) -> i32 {
    if stored >= MATE_IN_MAX_PLY {
        (stored - ply).max(MATE_IN_MAX_PLY)
    } else if stored <= -MATE_IN_MAX_PLY {
        (stored + ply).min(-MATE_IN_MAX_PLY)
    } else {
        stored
    }
}

/// A verified entry: what a probe found for the position's key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TtHit {
    /// Private: [`TtHit::best_move`] validates it first (INVARIANT 15).
    mv: Move,
    /// The score, ply-adjusted for the probing node.
    pub score: i32,
    /// The static evaluation stored with it, or `None` if there wasn't one (a node in check).
    pub static_eval: Option<i32>,
    /// The depth the score was searched to. Quiescence stores 0 or less.
    pub depth: i32,
    /// What the score proves.
    pub bound: Bound,
}

impl TtHit {
    /// The stored best move, if it is pseudo-legal in `position`. The caller still runs
    /// `is_legal` before playing it.
    ///
    /// Two positions that share a 64-bit key are indistinguishable to the table, so the stored
    /// move can be garbage in the position at hand (D-19).
    #[must_use]
    pub fn best_move(&self, position: &Position) -> Option<Move> {
        (self.mv != Move::NONE && movegen::is_pseudo_legal(position, self.mv)).then_some(self.mv)
    }
}

/// A shared transposition table.
pub struct TranspositionTable {
    /// The entries, on memory huge pages can back (D-19).
    buckets: CacheLines,
    /// The size the table was asked for, in mebibytes.
    megabytes: usize,
    /// Incremented once per search and stored in each entry for replacement (D-19).
    age: AtomicU8,
}

impl fmt::Debug for TranspositionTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranspositionTable")
            .field("megabytes", &self.megabytes)
            .field("buckets", &self.buckets.len())
            .field("age", &self.age())
            .finish_non_exhaustive()
    }
}

impl TranspositionTable {
    /// The `Hash` option's default size, in mebibytes (D-36).
    pub const DEFAULT_MEGABYTES: usize = 16;

    /// An empty table of `megabytes` mebibytes: `megabytes × 16384` buckets, at least one.
    ///
    /// Every page is written as the table is built (D-19 accepts this), so a large `Hash`
    /// costs its time here rather than during the first search.
    #[must_use]
    pub fn new(megabytes: usize) -> Self {
        let len = (megabytes.saturating_mul(1 << 20) / size_of::<Bucket>()).max(1);
        let buckets = CacheLines::zeroed(len);
        Self {
            buckets,
            megabytes,
            age: AtomicU8::new(0),
        }
    }

    /// The size the table was asked for, in mebibytes.
    #[must_use]
    pub const fn megabytes(&self) -> usize {
        self.megabytes
    }

    /// Empties the table and resets its age. `ucinewgame` requires this (INVARIANT 30).
    pub fn clear(&self) {
        for word in self.buckets.iter().flat_map(|b| &b.0) {
            word.store(0, Ordering::Relaxed);
        }
        self.age.store(0, Ordering::Relaxed);
    }

    /// Marks the start of a new search, so older entries become preferred for replacement.
    pub fn new_search(&self) {
        self.age.fetch_add(1, Ordering::Relaxed);
    }

    /// The current age: the number of searches since the last clear, wrapping.
    #[must_use]
    pub fn age(&self) -> u8 {
        self.age.load(Ordering::Relaxed)
    }

    /// The generation entries are stamped with: the age's low six bits.
    fn generation(&self) -> u8 {
        self.age() & GENERATION_MASK
    }

    /// The bucket `key` lives in: the high half of `key × len`, which is always below `len`.
    // The shifted product is below `len`, which is a `usize`, so the cast is exact.
    #[allow(clippy::cast_possible_truncation)]
    fn bucket(&self, key: Key) -> &Bucket {
        let index = (u128::from(key.bits()) * self.buckets.len() as u128) >> 64;
        &self.buckets[index as usize]
    }

    /// Starts loading `key`'s bucket into the cache, so that a probe soon after finds it there.
    /// The search calls it as soon as a move is made, ahead of the child's probe.
    pub fn prefetch(&self, key: Key) {
        voyager_sys::prefetch(self.bucket(key));
    }

    /// Looks up `key` from a node `ply` plies from the root.
    #[must_use]
    pub fn probe(&self, key: Key, ply: usize) -> Option<TtHit> {
        let bucket = self.bucket(key);
        entries(bucket).iter().find_map(|entry| {
            let data = Data(entry[0].load(Ordering::Relaxed));
            let check = entry[1].load(Ordering::Relaxed);
            let bound = data.bound()?;
            (check ^ data.0 == key.bits()).then(|| TtHit {
                mv: data.mv(),
                score: from_tt(data.score(), ply_i32(ply)),
                static_eval: data.static_eval(),
                depth: data.depth(),
                bound,
            })
        })
    }

    /// Stores a search result for `key`: the single store site of INVARIANT 13.
    ///
    /// `alpha` and `beta` are the **original** window the node was searched with. The bound
    /// is derived here from where `score` falls against it, so no return path can store one
    /// it didn't prove. `mv` is the node's best move, or [`Move::NONE`] if it has none (a fail
    /// low), in which case an earlier move stored for the same key is kept.
    ///
    /// What the caller owes the table:
    /// - It checks the abort flag first. A score from an abandoned subtree is not a bound on
    ///   anything (INVARIANT 29).
    /// - It passes the window as it was **before** anything at the node narrowed it, mate
    ///   distance pruning included. A narrowed window would label a score `Exact` that only
    ///   bounds the true value.
    /// - A score in the mate band must be a real mate distance from the root. Any score at
    ///   or past `MATE_IN_MAX_PLY` is ply-shifted as one, so a pruning margin that lands there
    ///   must be clamped below the band first.
    ///
    /// Which slot it takes:
    /// 1. the slot already holding `key`, unless the result there is kept;
    /// 2. otherwise the first empty slot;
    /// 3. otherwise the slot with the lowest `depth + 2 × (stored this search)` (D-19). Ties go
    ///    to the first, so replacement is deterministic.
    ///
    /// **A kept result.** A result for `key` from this search stays when it is more than
    /// `keep_margin` plies deeper than the new one (D-19), and `store` returns `true`. It stays
    /// whole, so its move and score still belong together, except that an entry with no move
    /// takes the new result's.
    // The arguments are the entry's fields plus the window its bound is derived from. Bundling
    // them into a struct would only move the same list to every call site.
    #[allow(clippy::too_many_arguments)]
    pub fn store(
        &self,
        key: Key,
        ply: usize,
        mv: Move,
        score: i32,
        static_eval: Option<i32>,
        depth: i32,
        alpha: i32,
        beta: i32,
        keep_margin: i32,
    ) -> bool {
        let generation = self.generation();
        let bucket = self.bucket(key);

        let mut same = None;
        let mut empty = None;
        let mut weakest = (0, i32::MAX);
        for (i, entry) in entries(bucket).iter().enumerate() {
            let data = Data(entry[0].load(Ordering::Relaxed));
            if data.bound().is_none() {
                empty = empty.or(Some(i));
                continue;
            }
            if entry[1].load(Ordering::Relaxed) ^ data.0 == key.bits() {
                same = Some((i, data));
                break;
            }
            let worth = data.depth() + 2 * i32::from(data.generation() == generation);
            if worth < weakest.1 {
                weakest = (i, worth);
            }
        }

        let bound = Bound::from_window(score, alpha, beta);
        let mut data = Data::pack(
            mv,
            to_tt(score, ply_i32(ply)),
            static_eval,
            depth,
            bound,
            generation,
        );
        let mut kept = false;
        let slot = match (same, empty) {
            (Some((i, old)), _) => {
                kept = old.generation() == generation && old.depth() > depth + keep_margin;
                if kept {
                    if mv == Move::NONE || old.mv() != Move::NONE {
                        return true;
                    }
                    data = old.with_move(mv);
                } else if mv == Move::NONE {
                    data = data.with_move(old.mv());
                }
                i
            }
            (None, Some(i)) => i,
            (None, None) => weakest.0,
        };
        let entry = &entries(bucket)[slot];
        entry[0].store(data.0, Ordering::Relaxed);
        entry[1].store(key.bits() ^ data.0, Ordering::Relaxed);
        kept
    }

    /// How full the table is, in permille, as `info hashfull` reports it: the share of the
    /// first 1000 entries that were stored during the current search.
    #[must_use]
    pub fn hashfull(&self) -> u32 {
        let generation = self.generation();
        let sampled = self.buckets.iter().take(HASHFULL_SAMPLE / ENTRIES);
        let total = sampled.len() * ENTRIES;
        let used = sampled
            .flat_map(entries)
            .map(|entry| Data(entry[0].load(Ordering::Relaxed)))
            .filter(|d| d.bound().is_some() && d.generation() == generation)
            .count();
        u32::try_from(used * 1000 / total).unwrap_or(1000)
    }
}

impl Default for TranspositionTable {
    fn default() -> Self {
        Self::new(Self::DEFAULT_MEGABYTES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Square;
    use crate::eval::score::{TB_WIN, TB_WIN_IN_MAX_PLY};
    use crate::movegen::MoveFlag;
    use crate::notation::fen;

    /// A 1 MiB table has 2¹⁴ buckets, so a key's bucket is its top 14 bits.
    const SHIFT_1MIB: u32 = 50;

    /// The `n`th key in bucket `b` of a 1 MiB table. `n` starts at 1, so no key is 0.
    fn key_in(b: u64, n: u64) -> Key {
        Key::from_bits(b << SHIFT_1MIB | n)
    }

    fn bucket_index(tt: &TranspositionTable, key: Key) -> usize {
        let base = tt.buckets.as_ptr() as usize;
        (std::ptr::from_ref(tt.bucket(key)) as usize - base) / size_of::<Bucket>()
    }

    /// Stores an exact score (the window brackets it) at ply 0.
    fn put(tt: &TranspositionTable, key: Key, mv: Move, score: i32, depth: i32) {
        let (alpha, beta) = (score - 1, score + 1);
        tt.store(
            key,
            0,
            mv,
            score,
            Some(score),
            depth,
            alpha,
            beta,
            KEEP_NOTHING,
        );
    }

    fn quiet(from: Square, to: Square) -> Move {
        Move::new(from, to, MoveFlag::Quiet)
    }

    #[test]
    fn a_bucket_is_one_cache_line() {
        assert_eq!(size_of::<Bucket>(), 64);
        assert_eq!(align_of::<Bucket>(), 64);
    }

    #[test]
    fn every_field_round_trips_through_the_data_word() {
        let moves = [0, 1, u16::MAX].map(Move::from_bits);
        let scores = [MATE, -MATE, TB_WIN, -TB_WIN, 0, 1, -1];
        let evals = [
            None,
            Some(TB_WIN_IN_MAX_PLY - 1),
            Some(-(TB_WIN_IN_MAX_PLY - 1)),
            Some(0),
        ];
        let depths = [
            (-1, -1),
            (0, 0),
            (254, 254),
            (255, 254),
            (1000, 254),
            (-5, -1),
        ];
        let bounds = [Bound::Upper, Bound::Lower, Bound::Exact];
        for mv in moves {
            for score in scores {
                for eval in evals {
                    for (depth, stored) in depths {
                        for bound in bounds {
                            for generation in [0, 1, 63, 64, 255] {
                                let d = Data::pack(mv, score, eval, depth, bound, generation);
                                let got = (
                                    d.mv(),
                                    d.score(),
                                    d.static_eval(),
                                    d.depth(),
                                    d.bound(),
                                    d.generation(),
                                );
                                let want = (
                                    mv,
                                    score,
                                    eval,
                                    stored,
                                    Some(bound),
                                    generation & GENERATION_MASK,
                                );
                                assert_eq!(got, want, "{d:#018x?}");
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(Data(0).bound(), None, "a zeroed entry must read as empty");
    }

    #[test]
    fn a_stored_entry_probes_back_and_a_neighbour_misses() {
        let tt = TranspositionTable::new(1);
        let (key, neighbour) = (key_in(7, 1), key_in(7, 2));
        assert_eq!(bucket_index(&tt, key), bucket_index(&tt, neighbour));
        let mv = quiet(Square::G1, Square::F3);
        tt.store(key, 3, mv, 42, Some(-17), 9, 0, 100, KEEP_NOTHING);

        let hit = tt.probe(key, 3).expect("the entry was just stored");
        assert_eq!(
            hit,
            TtHit {
                mv,
                score: 42,
                static_eval: Some(-17),
                depth: 9,
                bound: Bound::Exact
            }
        );
        assert_eq!(tt.probe(neighbour, 3), None);
        assert_eq!(
            tt.probe(Key::from_bits(0), 0),
            None,
            "an empty slot never hits"
        );
    }

    #[test]
    fn a_torn_entry_is_rejected() {
        let tt = TranspositionTable::new(1);
        let (a, b) = (key_in(3, 1), key_in(3, 2));
        let data_a = Data::pack(quiet(Square::E2, Square::E4), 10, None, 4, Bound::Exact, 0).0;
        let data_b = Data::pack(quiet(Square::D2, Square::D4), -10, None, 5, Bound::Lower, 0).0;
        let bucket = tt.bucket(a);
        // A's data word with B's check word: a store from B landed between A's two writes.
        entries(bucket)[0][0].store(data_a, Ordering::Relaxed);
        entries(bucket)[0][1].store(b.bits() ^ data_b, Ordering::Relaxed);
        assert_eq!(tt.probe(a, 0), None);
        assert_eq!(tt.probe(b, 0), None);
        // The check word completes, and the entry becomes readable.
        entries(bucket)[0][1].store(a.bits() ^ data_a, Ordering::Relaxed);
        assert!(tt.probe(a, 0).is_some());
    }

    #[test]
    fn the_bound_is_what_the_score_proves_against_the_window() {
        use Bound::{Exact, Lower, Upper};
        // (score, alpha, beta, bound)
        let cases = [
            (-50, -10, 10, Upper),
            (-10, -10, 10, Upper),
            (-9, -10, 10, Exact),
            (0, -10, 10, Exact),
            (9, -10, 10, Exact),
            (10, -10, 10, Lower),
            (500, -10, 10, Lower),
            // A null window: every score proves one side or the other.
            (4, 4, 5, Upper),
            (5, 4, 5, Lower),
            // A degenerate window. The score is exact, but `<= alpha` is tested first, so it is
            // stored as an upper bound: sound, only weaker. Pinned so a refactor can't drift.
            (7, 7, 7, Upper),
        ];
        let tt = TranspositionTable::new(1);
        for (i, (score, alpha, beta, bound)) in cases.into_iter().enumerate() {
            assert_eq!(Bound::from_window(score, alpha, beta), bound, "case {i}");
            let key = key_in(i as u64, 1);
            tt.store(
                key,
                0,
                Move::NONE,
                score,
                None,
                1,
                alpha,
                beta,
                KEEP_NOTHING,
            );
            assert_eq!(tt.probe(key, 0).unwrap().bound, bound, "stored case {i}");
        }
    }

    #[test]
    fn replacement_follows_depth_plus_twice_the_age_match() {
        let tt = TranspositionTable::new(1);
        let key = |n| key_in(11, n);
        let slot_of = |k: Key| {
            let bucket = tt.bucket(k);
            (0..ENTRIES).find(|&i| {
                let data = entries(bucket)[i][0].load(Ordering::Relaxed);
                entries(bucket)[i][1].load(Ordering::Relaxed) ^ data == k.bits() && data != 0
            })
        };

        // Empty slots fill in order.
        for (n, depth) in [(1, 5), (2, 3), (3, 7), (4, 3)] {
            put(&tt, key(n), Move::NONE, 0, depth);
        }
        assert_eq!(
            (1..=4).map(|n| slot_of(key(n))).collect::<Vec<_>>(),
            [Some(0), Some(1), Some(2), Some(3)]
        );

        // Full and all current: the shallowest goes, ties to the first (key 2 over key 4).
        put(&tt, key(5), Move::NONE, 0, 9);
        assert_eq!(slot_of(key(5)), Some(1));
        assert!(tt.probe(key(2), 0).is_none() && tt.probe(key(4), 0).is_some());

        // A new search: every resident loses its +2. Key 6 at depth 1 now competes on depth
        // alone; it evicts key 4 (depth 3), the weakest.
        tt.new_search();
        put(&tt, key(6), Move::NONE, 0, 1);
        assert_eq!(slot_of(key(6)), Some(3));

        // The case only the age term decides: an old entry at depth 2 (worth 2) against a
        // current one at depth 1 (worth 1 + 2 = 3). On depth alone the current one would go.
        let tt2 = TranspositionTable::new(1);
        let k2 = |n| key_in(12, n);
        for (n, depth) in [(1, 2), (2, 20), (3, 20), (4, 20)] {
            put(&tt2, k2(n), Move::NONE, 0, depth);
        }
        tt2.new_search();
        // Re-storing key 2 overwrites it in place, so it becomes current at depth 1.
        put(&tt2, k2(2), Move::NONE, 0, 1);
        put(&tt2, k2(5), Move::NONE, 0, 1);
        assert!(
            tt2.probe(k2(1), 0).is_none(),
            "the old depth-2 entry (worth 2) should go"
        );
        assert!(
            tt2.probe(k2(2), 0).is_some(),
            "the current depth-1 entry (worth 3) should stay"
        );
        assert!(tt2.probe(k2(5), 0).is_some());
    }

    #[test]
    fn a_same_key_store_overwrites_in_place_and_keeps_a_known_move() {
        let tt = TranspositionTable::new(1);
        let (a, b) = (key_in(5, 1), key_in(5, 2));
        let mv = quiet(Square::B1, Square::C3);
        put(&tt, a, mv, 30, 8);
        put(&tt, b, Move::NONE, 0, 1);
        // A shallower fail-low for A, with no best move: same slot, new score, old move.
        tt.store(a, 0, Move::NONE, -40, None, 2, -20, 20, KEEP_NOTHING);
        let hit = tt.probe(a, 0).unwrap();
        assert_eq!(
            (hit.mv, hit.score, hit.depth, hit.bound),
            (mv, -40, 2, Bound::Upper)
        );
        assert_eq!(hit.static_eval, None);
        assert_eq!(
            entries(tt.bucket(a))[0][0].load(Ordering::Relaxed)
                ^ entries(tt.bucket(a))[0][1].load(Ordering::Relaxed),
            a.bits()
        );
        // A real new move replaces the old one.
        let other = quiet(Square::G1, Square::F3);
        put(&tt, a, other, 30, 8);
        assert_eq!(tt.probe(a, 0).unwrap().mv, other);
        assert!(tt.probe(b, 0).is_some(), "the neighbour is untouched");
    }

    #[test]
    fn a_same_key_store_keeps_a_much_deeper_result_from_this_search() {
        const MARGIN: i32 = 3;
        let (old_move, new_move) = (quiet(Square::B1, Square::C3), quiet(Square::G1, Square::F3));
        // (old depth, new depth, a search in between, old move, new move, kept, move after)
        let cases = [
            // The margin's edge, against a new result at depth 5.
            (8, 5, false, old_move, new_move, false, new_move),
            (9, 5, false, old_move, new_move, true, old_move),
            // Quiescence over the main search.
            (4, 0, false, old_move, new_move, true, old_move),
            (3, 0, false, old_move, new_move, false, new_move),
            // A deeper new result always overwrites.
            (5, 9, false, old_move, new_move, false, new_move),
            // So does any result over one from an earlier search.
            (20, 1, true, old_move, new_move, false, new_move),
            // Whichever result has a move supplies it, kept or not.
            (9, 5, false, Move::NONE, new_move, true, new_move),
            (9, 5, false, old_move, Move::NONE, true, old_move),
            (8, 5, false, old_move, Move::NONE, false, old_move),
        ];
        for (i, (old, new, aged, before, mv, kept, after)) in cases.into_iter().enumerate() {
            let tt = TranspositionTable::new(1);
            let key = key_in(7, 1);
            put(&tt, key, before, 30, old);
            if aged {
                tt.new_search();
            }
            let returned = tt.store(key, 0, mv, -40, Some(-40), new, -20, 20, MARGIN);
            let hit = tt.probe(key, 0).unwrap();
            assert_eq!(returned, kept, "case {i}");
            assert_eq!(hit.mv, after, "case {i}");
            let expected = if kept {
                (30, Some(30), old, Bound::Exact)
            } else {
                (-40, Some(-40), new, Bound::Upper)
            };
            assert_eq!(
                (hit.score, hit.static_eval, hit.depth, hit.bound),
                expected,
                "case {i}"
            );
        }
    }

    #[test]
    fn mate_scores_are_ply_adjusted_and_tablebase_scores_are_not() {
        // A mate 7 plies from the root, found at ply 3: 4 plies from the node.
        let mate = MATE - 7;
        assert_eq!(to_tt(mate, 3), MATE - 4);
        assert_eq!(from_tt(to_tt(mate, 3), 3), mate, "same node, same score");
        assert_eq!(
            from_tt(MATE - 4, 10),
            MATE - 14,
            "the same mate seen from ply 10"
        );
        assert_eq!(from_tt(MATE - 4, 0), MATE - 4, "and from the root");

        // Losses mirror wins.
        assert_eq!(to_tt(-mate, 3), -(MATE - 4));
        assert_eq!(from_tt(-(MATE - 4), 10), -(MATE - 14));

        // The band's edges. MATE_IN_MAX_PLY is a mate and moves; one below it is TB_WIN, which
        // the tablebase loop below shows does not.
        assert_eq!(to_tt(MATE_IN_MAX_PLY, 5), MATE_IN_MAX_PLY + 5);
        assert_eq!(to_tt(-MATE_IN_MAX_PLY, 5), -(MATE_IN_MAX_PLY + 5));
        assert_eq!(MATE_IN_MAX_PLY - 1, TB_WIN);
        // The deepest legitimate mate stays within ±MATE.
        assert_eq!(to_tt(MATE - MAX_PLY, MAX_PLY), MATE);
        assert_eq!(to_tt(-(MATE - MAX_PLY), MAX_PLY), -MATE);

        // A far mate probed deep stays a mate.
        assert_eq!(from_tt(MATE_IN_MAX_PLY + 1, 200), MATE_IN_MAX_PLY);
        assert_eq!(from_tt(-(MATE_IN_MAX_PLY + 1), 200), -MATE_IN_MAX_PLY);

        // Tablebase and normal scores never move (INVARIANT 16).
        for score in [
            TB_WIN,
            TB_WIN_IN_MAX_PLY,
            -TB_WIN,
            -TB_WIN_IN_MAX_PLY,
            0,
            123,
            -31_486,
        ] {
            for ply in [0, 1, 37, 256] {
                assert_eq!(to_tt(score, ply), score);
                assert_eq!(from_tt(score, ply), score);
            }
        }

        // Through the table itself.
        let tt = TranspositionTable::new(1);
        let key = key_in(9, 1);
        tt.store(key, 3, Move::NONE, mate, None, 5, -MATE, MATE, KEEP_NOTHING);
        assert_eq!(tt.probe(key, 3).unwrap().score, mate);
        assert_eq!(tt.probe(key, 10).unwrap().score, MATE - 14);
    }

    #[test]
    fn the_stored_move_comes_back_only_where_it_is_pseudo_legal() {
        let tt = TranspositionTable::new(1);
        let start = Position::startpos();
        let elsewhere = fen::parse("4k3/8/8/8/8/8/8/4K3 w - - 0 1").unwrap();
        let key = key_in(2, 1);
        let mv = quiet(Square::G1, Square::F3);
        put(&tt, key, mv, 0, 1);
        let hit = tt.probe(key, 0).unwrap();
        assert_eq!(hit.best_move(&start), Some(mv));
        assert_eq!(
            hit.best_move(&elsewhere),
            None,
            "a colliding position has no knight on g1"
        );

        // A later store with no move keeps the known one.
        put(&tt, key, Move::NONE, 0, 1);
        assert_eq!(tt.probe(key, 0).unwrap().best_move(&start), Some(mv));

        // An entry that never had a move has none to give.
        put(&tt, key_in(2, 2), Move::NONE, 0, 1);
        assert_eq!(tt.probe(key_in(2, 2), 0).unwrap().best_move(&start), None);
    }

    #[test]
    fn hashfull_counts_this_search_and_clear_empties_everything() {
        let tt = TranspositionTable::new(1);
        assert_eq!(tt.hashfull(), 0);
        for b in 0..250 {
            for n in 1..=4 {
                put(&tt, key_in(b, n), Move::NONE, 0, 1);
            }
        }
        assert_eq!(tt.hashfull(), 1000);
        // Half a bucket past the sample changes nothing.
        put(&tt, key_in(250, 1), Move::NONE, 0, 1);
        assert_eq!(tt.hashfull(), 1000);

        tt.new_search();
        assert_eq!(tt.hashfull(), 0, "last search's entries don't count");
        put(&tt, key_in(0, 1), Move::NONE, 0, 1);
        assert_eq!(tt.hashfull(), 1);

        tt.clear();
        assert_eq!((tt.age(), tt.hashfull()), (0, 0));
        assert!((0..250).all(|b| (1..=4).all(|n| tt.probe(key_in(b, n), 0).is_none())));
    }

    #[test]
    fn clear_resets_the_age() {
        let tt = TranspositionTable::new(32);
        assert_eq!(tt.megabytes(), 32);
        tt.new_search();
        tt.new_search();
        assert_eq!(tt.age(), 2);
        tt.clear();
        assert_eq!(tt.age(), 0);
    }

    #[test]
    fn the_table_uses_every_bucket_it_was_asked_for() {
        for mb in [1, 3, 16, 48] {
            let tt = TranspositionTable::new(mb);
            let len = tt.buckets.len();
            assert_eq!(len, mb * 16_384, "{mb} MiB");
            assert_eq!(bucket_index(&tt, Key::from_bits(0)), 0);
            assert_eq!(bucket_index(&tt, Key::from_bits(u64::MAX)), len - 1);
        }
        assert_eq!(TranspositionTable::new(0).buckets.len(), 1, "never empty");
    }

    /// The fields a stress-test entry carries, as a function of its key alone.
    // Each cast takes a masked slice of the key, narrower than its target.
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    fn payload(key: u64) -> (Move, i32, Option<i32>, i32) {
        let score = (key >> 16 & 0x3FFF) as i32 - 8192;
        let eval = (key >> 32 & 0x3FFF) as i32 - 8192;
        let depth = (key >> 48 & 0x7F) as i32;
        (Move::from_bits(key as u16), score, Some(eval), depth)
    }

    #[test]
    fn concurrent_stores_never_yield_a_wrong_hit() {
        const THREADS: u64 = 4;
        const OPS: usize = 100_000;
        const KEYS: u64 = 131_072; // 2^17, twice the entries of a 1 MiB table: constant eviction
        let tt = TranspositionTable::new(1);
        let hits = std::thread::scope(|s| {
            let workers: Vec<_> = (0..THREADS)
                .map(|t| {
                    let tt = &tt;
                    s.spawn(move || {
                        let mut x = 0x9E37_79B9_7F4A_7C15_u64 ^ (t + 1);
                        let mut hits = 0_u32;
                        for _ in 0..OPS {
                            // board::zobrist's (12, 25, 27) xorshift: INVARIANT 7's CI grep
                            // rejects bare shifts by the direction offsets, 7 and 17 among them.
                            x ^= x << 12;
                            x ^= x >> 25;
                            x ^= x << 27;
                            // Spread KEYS keys across the whole table with a fixed odd multiplier.
                            let key = (x % KEYS).wrapping_mul(0xD6E8_FEB8_6659_FD93) | 1;
                            let (mv, score, eval, depth) = payload(key);
                            if x >> 63 == 0 {
                                tt.store(
                                    Key::from_bits(key),
                                    0,
                                    mv,
                                    score,
                                    eval,
                                    depth,
                                    score - 1,
                                    score + 1,
                                    KEEP_NOTHING,
                                );
                            } else if let Some(hit) = tt.probe(Key::from_bits(key), 0) {
                                hits += 1;
                                assert_eq!(
                                    (hit.mv, hit.score, hit.static_eval, hit.depth, hit.bound),
                                    (mv, score, eval, depth, Bound::Exact),
                                    "key {key:#x}"
                                );
                            }
                        }
                        hits
                    })
                })
                .collect();
            workers.into_iter().map(|w| w.join().unwrap()).sum::<u32>()
        });
        assert!(hits > 0, "the probes should have found something");
    }
}
