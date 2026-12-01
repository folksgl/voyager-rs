//! `OpenBench`'s `genfens` mode: opening positions for self-play data generation.
//!
//! `OpenBench`'s DATAGEN workloads (D-29's self-play data, D-41's harness) build each game's
//! opening by running the engine as `voyager "genfens N seed S book <None|path> [extra]" quit`.
//! The engine prints `N` lines of `info string genfens <FEN>` and exits
//! (`Client/genfens.py` at `OpenBench` `8b53673`). The client allows 15 s between lines.
//!
//! [`generate`] plays [`Options::plies`] or one more uniformly random legal moves from the
//! starting position, so either side can be to move. It drops a playout that reaches a
//! position with no legal move. It then searches the position to [`Options::depth`] and keeps
//! it only if the score is within [`Options::max_cp`] of level. That filter drops the openings
//! a random move has already decided. The output depends only on the seed: the table and the
//! thread's learned state are cleared before every search, as `bench` clears them.
//!
//! Only `book None` is accepted. Reading a book would mean file I/O outside `main.rs`, and
//! Voyager's DATAGEN preset uses none. Anything after the book is accepted and ignored.
//!
//! # Layering
//!
//! Like [`crate::bench`], this sits at the top. It drives [`crate::search`] directly on a worker
//! with `search::SEARCH_STACK`, and nothing in the library depends on it. It does no
//! I/O: the binary prints what [`generate`] hands it.

use std::thread;

use crate::board::Position;
use crate::eval::Network;
use crate::movegen::{CheckInfo, Move, MoveList, generate as pseudo_legal, is_legal, make_move};
use crate::notation::fen;
use crate::search::{self, Limits, SEARCH_STACK, Shared, Signals, ThreadData, TranspositionTable};

/// The transposition table size each filter search uses, in mebibytes.
pub const HASH_MB: usize = 16;

/// How many playouts [`generate`] may try per position asked for before it gives up. From the
/// starting position about half the playouts pass, so this is reached only by a bug.
const ATTEMPTS_PER_POSITION: usize = 1000;

/// How openings are made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Random plies from the starting position: this many or one more, chosen per playout.
    pub plies: u32,
    /// The filter search's depth.
    pub depth: u32,
    /// The largest absolute score, in centipawns from the side to move's view, kept.
    pub max_cp: i32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            plies: 8,
            depth: 8,
            max_cp: 400,
        }
    }
}

/// A `genfens` request as `OpenBench` sends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    /// How many positions to print.
    pub count: usize,
    /// The seed: one per client thread and workload.
    pub seed: u64,
}

/// Why `genfens` could not run.
#[derive(Debug, thiserror::Error)]
pub enum GenfensError {
    /// The request isn't `genfens N seed S book B [extra]`.
    #[error("expected `genfens N seed S book None [extra]`, got {0:?}")]
    Request(String),
    /// The request names a book, which this mode doesn't read.
    #[error("genfens reads no book: use `book None` (got {0:?})")]
    Book(String),
    /// The worker thread could not be started.
    #[error("could not start the genfens thread: {0}")]
    Spawn(String),
    /// Too many playouts failed the filter in a row. Never expected from the starting position.
    #[error("no position passed the filter in {0} playouts")]
    Exhausted(usize),
}

/// Parses `OpenBench`'s argument, `genfens N seed S book B [extra…]`.
///
/// ```
/// use voyager::genfens::{Request, parse_request};
///
/// let request = parse_request("genfens 32 seed 1234 book None").unwrap();
/// assert_eq!(request, Request { count: 32, seed: 1234 });
/// assert!(parse_request("genfens 32 seed 1234 book Books/x.epd").is_err());
/// ```
///
/// # Errors
///
/// [`GenfensError::Request`] for anything else, and [`GenfensError::Book`] for a book other
/// than `None`.
pub fn parse_request(text: &str) -> Result<Request, GenfensError> {
    let bad = || GenfensError::Request(text.to_owned());
    let words: Vec<&str> = text.split_whitespace().collect();
    let ["genfens", count, "seed", seed, "book", book, ..] = words[..] else {
        return Err(bad());
    };
    let count = count.parse().map_err(|_| bad())?;
    let seed = seed.parse().map_err(|_| bad())?;
    if !book.eq_ignore_ascii_case("none") {
        return Err(GenfensError::Book(book.to_owned()));
    }
    Ok(Request { count, seed })
}

/// Makes `request.count` openings and calls `each` with each one's FEN, in order.
///
/// # Errors
///
/// [`GenfensError::Spawn`] if the worker thread can't be started, and
/// [`GenfensError::Exhausted`] if the filter rejects far more playouts than it should.
pub fn generate(
    net: &Network,
    request: &Request,
    options: &Options,
    mut each: impl FnMut(&str) + Send,
) -> Result<(), GenfensError> {
    thread::scope(|scope| {
        let worker = thread::Builder::new()
            .name("genfens".to_owned())
            .stack_size(SEARCH_STACK)
            .spawn_scoped(scope, || {
                let tt = TranspositionTable::new(HASH_MB);
                let signals = Signals::new();
                let shared = Shared {
                    signals: &signals,
                    tt: &tt,
                    net,
                    syzygy: None,
                };
                let mut td = ThreadData::new();
                let limits = Limits {
                    depth: Some(options.depth),
                    ..Limits::default()
                };
                let mut rng = SplitMix64(request.seed);
                let budget = request.count.saturating_mul(ATTEMPTS_PER_POSITION);
                let (mut made, mut attempts) = (0, 0);
                while made < request.count {
                    if attempts == budget {
                        return Err(GenfensError::Exhausted(attempts));
                    }
                    attempts += 1;
                    let plies = options.plies + u32::from(rng.next() & 1 == 1);
                    let Some(position) = random_playout(&mut rng, plies) else {
                        continue;
                    };
                    tt.clear();
                    td.clear();
                    let mut score = None;
                    search::search(&position, &[], &limits, shared, &mut td, |report| {
                        if report.depth > 0 {
                            score = Some(report.score);
                        }
                    });
                    if score.is_some_and(|s| s.abs() <= options.max_cp) {
                        each(&fen::serialize(&position));
                        made += 1;
                    }
                }
                Ok(())
            })
            .map_err(|error| GenfensError::Spawn(error.to_string()))?;
        // The worker never panics short of a bug; if it does, the panic carries on here.
        worker
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// `plies` uniformly random legal moves from the starting position, or `None` if the game
/// ends on the way or the final position has no legal move.
fn random_playout(rng: &mut SplitMix64, plies: u32) -> Option<Position> {
    let mut position = Position::startpos();
    let mut legal = Vec::new();
    for _ in 0..plies {
        legal_moves(&position, &mut legal);
        if legal.is_empty() {
            return None;
        }
        let m = legal[rng.below(legal.len())];
        let _undo = make_move(&mut position, m);
    }
    legal_moves(&position, &mut legal);
    (!legal.is_empty()).then_some(position)
}

/// Writes the legal moves of `position` into `out`, replacing what was there.
fn legal_moves(position: &Position, out: &mut Vec<Move>) {
    let mut list = MoveList::new();
    pseudo_legal(position, &mut list);
    let check_info = CheckInfo::new(position);
    out.clear();
    out.extend(
        list.as_slice()
            .iter()
            .copied()
            .filter(|&m| is_legal(position, &check_info, m)),
    );
}

/// `SplitMix64`: a small, well-mixed generator; the seed alone fixes the sequence.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A value in `0..n`, for `n` a move count.
    fn below(&mut self, n: usize) -> usize {
        let n = u64::try_from(n).unwrap_or(u64::MAX);
        usize::try_from(self.next() % n).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn openings(seed: u64, count: usize, options: &Options) -> Vec<String> {
        let net = crate::eval::net::load().unwrap();
        let mut out = Vec::new();
        generate(&net, &Request { count, seed }, options, |f| {
            out.push(f.to_owned());
        })
        .unwrap();
        out
    }

    /// Shallow, so the tests stay quick in a debug build.
    const SHALLOW: Options = Options {
        plies: 8,
        depth: 3,
        max_cp: 400,
    };

    #[test]
    fn the_request_is_parsed_as_openbench_sends_it() {
        assert_eq!(
            parse_request("genfens 64 seed 123456 book None").unwrap(),
            Request {
                count: 64,
                seed: 123_456
            }
        );
        // Extra arguments are accepted and ignored.
        assert_eq!(
            parse_request("genfens 1 seed 0 book None extra args").unwrap(),
            Request { count: 1, seed: 0 }
        );
        assert!(matches!(
            parse_request("genfens 1 seed 0 book Books/8moves_v3.epd"),
            Err(GenfensError::Book(_))
        ));
        for bad in [
            "genfens",
            "genfens x seed 1 book None",
            "genfens 1 seed -1 book None",
            "bench",
        ] {
            let parsed = parse_request(bad);
            assert!(matches!(parsed, Err(GenfensError::Request(_))), "{bad}");
        }
    }

    #[test]
    fn openings_are_deterministic_by_seed() {
        let a = openings(7, 6, &SHALLOW);
        assert_eq!(a.len(), 6);
        assert_eq!(a, openings(7, 6, &SHALLOW));
        assert_ne!(a, openings(8, 6, &SHALLOW));
    }

    #[test]
    fn every_opening_is_a_canonical_playable_and_level_position() {
        let net = crate::eval::net::load().unwrap();
        let tt = TranspositionTable::new(HASH_MB);
        let signals = Signals::new();
        let shared = Shared {
            signals: &signals,
            tt: &tt,
            net: &net,
            syzygy: None,
        };
        let limits = Limits {
            depth: Some(SHALLOW.depth),
            ..Limits::default()
        };
        let mut td = ThreadData::new();
        let mut sides = [0; 2];
        for record in openings(11, 12, &SHALLOW) {
            let position = fen::parse(&record).unwrap();
            assert_eq!(fen::serialize(&position), record, "canonical");
            let mut legal = Vec::new();
            legal_moves(&position, &mut legal);
            assert!(!legal.is_empty(), "{record} has a legal move");
            let black = position.side_to_move() == crate::board::Color::Black;
            let ply = u32::from(position.fullmove_number()) * 2 - 2 + u32::from(black);
            assert!((8..=9).contains(&ply), "{record} is 8 or 9 plies in");
            sides[usize::from(black)] += 1;
            // The same search on a cleared table reproduces the filter's score.
            tt.clear();
            td.clear();
            let mut score = 0;
            search::search(&position, &[], &limits, shared, &mut td, |r| {
                score = r.score;
            });
            assert!(score.abs() <= SHALLOW.max_cp, "{record}: {score}");
        }
        assert!(
            sides[0] > 0 && sides[1] > 0,
            "both sides get to move first: {sides:?}"
        );
    }
}
