//! D-39's `bench`: the engine's functional signature.
//!
//! `voyager bench` searches every position in [`POSITIONS`] to [`DEPTH`], single-threaded, in a
//! [`HASH_MB`] transposition table, and prints the total node count. That count is the
//! signature: a speedup must leave it byte-identical (INVARIANT 37), and changing the list, the
//! depth or the table size needs a version bump (INVARIANT 35). The binary prints exactly one
//! `Nodes searched: <N>` line, which D-44's timing harness, `examples/timing.rs`, reads to check
//! the count before it compares wall-clock times. Each functional commit records its count as
//! a `Bench: <N>` line in the commit message, and `docs/benchmarks.md` keeps the history.
//!
//! `voyager bench <MiB>` runs the same search in a table of another size, for measuring speed at
//! the hash sizes rating lists use. Its count is not the signature: a different table size
//! replaces different entries.
//!
//! [`run`] clears the table and the thread's learned state before **every** position, the same
//! pair `ucinewgame` clears (INVARIANT 30). So each position's count depends on nothing searched
//! before it. One position's count can be reproduced alone, with `ucinewgame`, `position fen`
//! and `go depth`, which is how a moved signature gets bisected.
//!
//! [`DEPTH`] was sized on 2026-11-27 for the unpruned engine: the deepest depth whose 50
//! positions take about 10 s in one release run (depth 6: 38.6M nodes in 10.0 s; depth 7 is
//! about five times that). Once selectivity makes it too shallow, raise it with a version bump.
//!
//! Raised to 12 on 2026-11-28, with version 0.2.0, after S6.7. By then depth 6 searched 255k
//! nodes in 0.2 s. Depth 12 searches 6.16M in about 3 s. Singular extensions (S6.8) start at
//! depth 8, which a depth-6 bench never reaches, so they would have moved nothing.
//!
//! # How the list was chosen
//!
//! By a fixed count at a fixed stride over the real-game rows of D-43's position corpus, run
//! once on 2026-11-27. The input was the committed sample,
//! `crates/voyager/tests/data/position-corpus.tsv` (format 1, python-chess 1.11.2, seed
//! 20261126, 7,000 `game` rows). The selection is game row 1 and every 140th game row after it,
//! in file order: rows 1, 141, …, 6861, 50 positions in all.
//!
//! ```sh
//! grep -v '^#' crates/voyager/tests/data/position-corpus.tsv \
//!   | awk -F'\t' '$1=="game" && ++n % 140 == 1 { print $2 }'
//! ```
//!
//! No filter was applied, and none was needed. The stride picked no terminal positions and no
//! duplicates. The positions run from move 3 to move 66 and include in-check positions and en
//! passant squares.
//!
//! # Why the FENs are committed, not the rule
//!
//! The corpus is generated, and rebuilding it is a normal event (INVARIANT 39). If `bench` ran
//! the rule, a rebuild could change which positions are searched, and the signature would move
//! without a line of engine code changing. So the rule is recorded here for auditing, and the
//! list is what counts. **Never re-run the rule to refresh the list.** After a corpus rebuild,
//! the command above will print different FENs, and this list stays as it is.
//!
//! # Layering
//!
//! `bench` sits at the top. [`run`] drives [`crate::search`] directly, on a worker with
//! [`crate::control`]'s explicit stack size (INVARIANT 21), and nothing in the library depends on
//! this module. It does no I/O: the binary prints what [`run`] reports.

use std::thread;
use std::time::{Duration, Instant};

use crate::eval::Network;
use crate::notation::fen;
use crate::search::{self, Limits, SEARCH_STACK, Shared, Signals, ThreadData, TranspositionTable};

/// The depth `bench` searches every position to. Part of the signature (INVARIANT 35).
pub const DEPTH: u32 = 12;
const _: () = assert!(DEPTH >= 1);

/// The transposition table size `bench` searches with, in mebibytes. Part of the signature
/// (INVARIANT 35), and deliberately not tied to the `Hash` option's default.
pub const HASH_MB: usize = 16;

/// What one `bench` run measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    /// Nodes searched over every position: the signature, at [`DEPTH`].
    pub nodes: u64,
    /// Wall-clock time for the whole run.
    pub elapsed: Duration,
    /// The search statistics, summed over every position (D-39's `stats` build).
    #[cfg(feature = "stats")]
    pub stats: search::Stats,
}

/// Why `bench` could not run.
#[derive(Debug, thiserror::Error)]
pub enum BenchError {
    /// The worker thread could not be started.
    #[error("could not start the bench thread: {0}")]
    Spawn(String),
    /// A committed position didn't parse. The list's tests rule this out; skipping it instead
    /// would move the signature silently.
    #[error("bench position {index} does not parse: {reason}")]
    Position {
        /// Its index in [`POSITIONS`].
        index: usize,
        /// The FEN parser's error.
        reason: String,
    },
}

/// Searches every position in [`POSITIONS`] to `depth` in a table of `hash_mb` mebibytes,
/// calling `each(index, nodes)` after each one, in order, and returns the totals.
///
/// Only `depth == DEPTH` with `hash_mb == HASH_MB` is the signature. The parameters exist so
/// tests can run shallow and speed can be measured at larger table sizes.
///
/// # Errors
///
/// [`BenchError::Spawn`] if the worker thread can't be started, and [`BenchError::Position`] if
/// a committed position doesn't parse.
pub fn run(
    net: &Network,
    depth: u32,
    hash_mb: usize,
    mut each: impl FnMut(usize, u64) + Send,
) -> Result<Summary, BenchError> {
    thread::scope(|scope| {
        let worker = thread::Builder::new()
            .name("bench".to_owned())
            .stack_size(SEARCH_STACK)
            .spawn_scoped(scope, || {
                let tt = TranspositionTable::new(hash_mb);
                let signals = Signals::new();
                let shared = Shared {
                    signals: &signals,
                    tt: &tt,
                    net,
                    // `bench` never reads files outside the binary (D-39).
                    syzygy: None,
                };
                let mut td = ThreadData::new();
                let limits = Limits {
                    depth: Some(depth),
                    ..Limits::default()
                };
                let start = Instant::now();
                let mut nodes = 0;
                #[cfg(feature = "stats")]
                let mut stats = search::Stats::default();
                for (index, record) in POSITIONS.iter().enumerate() {
                    let position = fen::parse(record).map_err(|error| BenchError::Position {
                        index,
                        reason: error.to_string(),
                    })?;
                    tt.clear();
                    td.clear();
                    search::search(&position, &[], &limits, shared, &mut td, |_| {});
                    nodes += td.nodes();
                    #[cfg(feature = "stats")]
                    stats.merge(&td.stats);
                    each(index, td.nodes());
                }
                Ok(Summary {
                    nodes,
                    elapsed: start.elapsed(),
                    #[cfg(feature = "stats")]
                    stats,
                })
            })
            .map_err(|error| BenchError::Spawn(error.to_string()))?;
        // The worker never panics short of a bug; if it does, the panic carries on here.
        worker
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// The 50 `bench` positions as FEN records, in selection order.
///
/// Each line's comment gives its game-row index in the corpus sample the rule ran over. Every
/// record is canonical: [`crate::notation::fen::serialize`] writes it back byte-for-byte.
///
/// Changing this list moves the engine's functional signature and needs a version bump
/// (INVARIANT 35).
pub const POSITIONS: [&str; 50] = [
    "rnbqkb1r/ppp1pppp/5n2/3p2B1/3P4/2N5/PPP1PPPP/R2QKBNR b KQkq - 3 3", // game row 1
    "3r1bk1/3q1p2/p3Qnpp/1p1bp3/2n5/2PB2NP/PP3PPN/R1B1R1K1 b - - 0 23",  // game row 141
    "r1bq1rk1/p1p1bppp/2N1pn2/8/2pP4/6P1/PP2PP1P/RNBQ1RK1 b - - 0 9",    // game row 281
    "r2r2k1/p2qbp1p/1p2p1p1/n2PP3/5P2/3QB3/P4PBP/R2R2K1 b - - 0 18",     // game row 421
    "r1bqk2r/1ppn1ppp/3p1n2/p5B1/1bPN4/6P1/PP2PPBP/RN1Q1RK1 b kq - 0 9", // game row 561
    "2K5/R4p2/np2p1kp/4P1p1/3N4/1P3PP1/6P1/r7 w - - 3 41",               // game row 701
    "r3kb1r/1b1n1p2/p2p1n1p/qp1Np1p1/4P3/P1N3B1/1PP1QPPP/1K1R1B1R b kq - 0 15", // game row 841
    "5rk1/p3ppbp/q5pn/3QP3/8/2N1B3/PrP3PP/R4R1K b - - 0 19",             // game row 981
    "r1bQkb1r/ppp2ppp/2p5/4Pn2/8/5N2/PPP2PPP/RNB2RK1 b kq - 0 8",        // game row 1121
    "rnbq1rk1/pp4bp/2p3p1/3p1p2/3Pn3/1QN1PN2/PP2BPPP/R1B2RK1 w - - 0 11", // game row 1261
    "3r1r1k/1p1q3p/p7/Q4p2/4p3/8/PPB2PPP/4R1K1 w - - 2 35",              // game row 1401
    "r1b2rk1/pp1n1ppp/2p1p3/q2p4/1bPPnB2/P1N1P3/1PQ1NPPP/R3KB1R w KQ - 5 10", // game row 1541
    "r2qr1k1/p1p2ppp/b1pP1b2/2n5/8/1PP1BQP1/P4PBP/RN2K2R b KQ - 4 14",   // game row 1681
    "r1bqkb1r/pp2pppp/2n2n2/3p4/3P1B2/2N1P3/PP3PPP/R2QKBNR b KQkq - 0 6", // game row 1821
    "rn1qkbnr/pp2ppp1/2p3bp/7P/3P4/6N1/PPP2PP1/R1BQKBNR b KQkq - 0 7",   // game row 1961
    "r4rk1/1p2qpp1/p1pp3p/P3p3/1P2Qn1P/2P2N2/5P2/R5RK w - - 0 30",       // game row 2101
    "r1b1r1k1/p4p1p/1pn1pBp1/2P2n2/8/1B3N2/PPP3PP/R4RK1 b - - 0 16",     // game row 2241
    "r1r3k1/3n1ppp/3Ppn2/p1pp4/P7/1N3BPP/1P2PP2/R1R3K1 w - - 0 19",      // game row 2381
    "4r1k1/p3pp1p/1p1p2p1/5P2/4Pn2/P1P2q2/2PQ3P/1R2R1K1 w - - 0 28",     // game row 2521
    "5r1k/2p3qp/2PpP3/1P4PQ/3N4/p1P5/1P5P/7K w - - 0 53",                // game row 2661
    "r4rk1/4n1pp/b4q2/p2p4/1p1N4/5P2/PP1QN1PP/R3R1K1 b - - 2 21",        // game row 2801
    "3q1rk1/1p1nppbp/p2p2p1/3Pn3/1P1NP3/4BP2/P2QB1PP/2r2RK1 w - - 0 18", // game row 2941
    "r4rk1/1p2ppbp/2n3p1/p4q2/8/1NP5/PP2QPPP/R1B2RK1 w - a6 0 14",       // game row 3081
    "r1bq1rk1/pp3ppp/5N2/8/1n1p4/5NP1/P3PPBP/R2Q1RK1 b - - 0 14",        // game row 3221
    "2k5/2P4p/8/4Bp2/p1b5/1p3PKP/1P4P1/8 w - - 1 45",                    // game row 3361
    "8/Q4pbk/2b3pp/p2q4/7P/P4N2/3N1KP1/8 b - - 0 40",                    // game row 3501
    "1Qb1r1k1/5pbp/p4np1/3n4/3Pp3/q1N1P2P/1P1NBPPB/R1R3K1 b - - 0 22",   // game row 3641
    "1r6/p4kp1/1r3b1p/3b1B2/3N1P2/1P1R2P1/P1P2P2/2K1R3 b - - 0 27",      // game row 3781
    "r2qk1nr/pp2pp1p/2p1b1p1/8/2P1P3/2P5/P1Q2PPP/R1B1KB1R w KQkq - 1 10", // game row 3921
    "rnbqkbnr/pp2pppp/3p4/2p5/4P3/1P6/P1PP1PPP/RNBQKBNR w KQkq - 0 3",   // game row 4061
    "2r5/1pr5/p3pk2/3p1p2/b4Ppp/P2BP1P1/1PPR3P/1R1K4 w - - 0 34",        // game row 4201
    "q4k1r/2p2p2/4p3/1p1NPp1p/2pP4/2P5/3Q2PP/5RK1 b - - 0 23",           // game row 4341
    "8/8/6k1/8/P4KP1/1n6/8/8 w - - 1 52",                                // game row 4481
    "r2qr1k1/4ppb1/p2p1Np1/n1pP1b2/7Q/6P1/pB2PPB1/RN2K2R b KQ - 0 17",   // game row 4621
    "rn2k2r/pp2bpp1/2p4p/3p1b2/3Pq3/1PPNnNP1/PB1QP2P/R3KB1R b KQkq - 2 15", // game row 4761
    "rnbq1rk1/ppp2ppp/3bpn2/3p4/3P4/4PNB1/PPPN1PPP/R2QKB1R b KQ - 5 6",  // game row 4901
    "1r3rk1/p4p1p/5bp1/2pbn3/6P1/2P1BPN1/PP3K1P/1R3B1R w - - 4 21",      // game row 5041
    "r1bqk2r/pp2bp2/1nn1p1p1/6p1/P3N3/1B1P1P2/1P4PP/R1BQ1K1R b kq a3 0 14", // game row 5181
    "7k/2p3pp/3p4/3q4/3P1r2/1B3P2/5P1P/R4Q1K b - - 0 29",                // game row 5321
    "8/2p2k2/1p1b1p2/pPr4p/P2NR3/3KP2P/8/8 b - - 3 36",                  // game row 5461
    "8/8/4kp2/1p5R/2b5/2B5/1K5P/4qr2 w - - 0 47",                        // game row 5601
    "8/8/7k/4RB2/5PKP/8/8/r7 w - - 3 66",                                // game row 5741
    "r3r1k1/p4pbp/1pn3p1/q1P1pb2/4Nn2/2P2P2/PPQ2BPP/1K1R1BNR w - - 0 16", // game row 5881
    "2r1qrk1/pppb2b1/3p3p/2P1npp1/5N2/4PN1P/PP2BPP1/R2Q1RK1 w - - 0 18", // game row 6021
    "8/8/3Rk3/4P2p/5K2/6P1/8/8 b - - 1 45",                              // game row 6161
    "r3kb1r/pp2pppp/2N1q3/3n4/8/2p5/PPP2PPP/R1BQ1RK1 w kq - 0 11",       // game row 6301
    "rnbqr1k1/pp3pbp/3p1np1/2pP4/4P3/2N3N1/PP2BPPP/R1BQ1RK1 b - - 2 10", // game row 6441
    "7r/2Nb1Rk1/1p1Pp2b/p1p1p3/P1P1P1q1/1P2Q3/5RB1/6K1 b - - 0 39",      // game row 6581
    "r2qk2r/ppp1nppp/1b6/3p4/1P1B4/P1NB1P2/2PQ1P1P/R3K2R b KQkq - 0 13", // game row 6721
    "r2q1rk1/pbpnppbp/1p1p2p1/8/2PP1B2/4P2P/PP1NBPP1/R2Q1RK1 w - - 2 12", // game row 6861
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval;
    use crate::movegen::test_support::legal_moves;
    use std::collections::HashSet;
    use std::sync::LazyLock;

    static NET: LazyLock<Network> = LazyLock::new(|| eval::net::load().unwrap());

    /// Debug builds are slow, so the tests run shallow. Determinism and independence don't
    /// depend on the depth.
    const TEST_DEPTH: u32 = 2;

    fn per_position(depth: u32) -> (Summary, Vec<(usize, u64)>) {
        let mut seen = Vec::new();
        let summary = run(&NET, depth, HASH_MB, |index, nodes| {
            seen.push((index, nodes));
        })
        .unwrap();
        (summary, seen)
    }

    #[test]
    fn bench_is_deterministic_and_reports_every_position_in_order() {
        let (first, seen) = per_position(TEST_DEPTH);
        let (second, again) = per_position(TEST_DEPTH);
        assert_eq!(first.nodes, second.nodes);
        assert_eq!(seen, again);
        let indices: Vec<usize> = seen.iter().map(|&(index, _)| index).collect();
        assert_eq!(indices, (0..POSITIONS.len()).collect::<Vec<_>>());
        assert!(seen.iter().all(|&(_, nodes)| nodes > 0));
        assert_eq!(
            seen.iter().map(|&(_, nodes)| nodes).sum::<u64>(),
            first.nodes
        );
    }

    #[test]
    fn each_count_matches_a_lone_search_from_a_fresh_table() {
        let (_, seen) = per_position(TEST_DEPTH);
        // The last positions come after the table has seen every earlier one.
        for index in [0, 1, 24, 48, 49] {
            let position = fen::parse(POSITIONS[index]).unwrap();
            let tt = TranspositionTable::new(HASH_MB);
            let signals = Signals::new();
            let shared = Shared {
                signals: &signals,
                tt: &tt,
                net: &NET,
                syzygy: None,
            };
            let mut td = ThreadData::new();
            let limits = Limits {
                depth: Some(TEST_DEPTH),
                ..Limits::default()
            };
            search::search(&position, &[], &limits, shared, &mut td, |_| {});
            assert_eq!(seen[index], (index, td.nodes()), "position {index}");
        }
    }

    /// D-39's `stats` build (INVARIANT 40), over the bench positions at depth 7, the shallowest
    /// that reaches a null-move verification. About a minute unoptimized, and only CI's
    /// `--all-features` run builds it:
    /// - each node is attributed to exactly one context, so the attributions add up to the node
    ///   count, and a context's subtrees hold at least the nodes attributed to it;
    /// - every context is entered and every event counted. One that stays at zero is a call
    ///   site never wired, or one a change cut off.
    #[cfg(feature = "stats")]
    #[test]
    fn stats_attribute_every_node_once_and_reach_every_counter() {
        let (summary, _) = per_position(7);
        let stats = summary.stats;
        assert_eq!(stats.attributed(), summary.nodes);
        for &context in search::Context::ALL {
            let [interior, quiescence] = stats.nodes_in(context);
            let (entries, inclusive) = stats.subtree(context);
            assert!(entries > 0, "{context:?} never entered");
            assert!(inclusive >= interior + quiescence, "{context:?}");
        }
        for &event in search::Event::ALL {
            assert!(stats.events(event) > 0, "{event:?} never counted");
        }
    }

    // No test re-runs the selection rule against the corpus: a corpus rebuild must never
    // fail the build or move the list (D-39).

    #[test]
    fn every_position_parses_and_round_trips() {
        for record in POSITIONS {
            let position = fen::parse(record)
                .unwrap_or_else(|error| panic!("bench FEN {record:?} does not parse: {error}"));
            assert_eq!(
                fen::serialize(&position),
                record,
                "bench FEN is not canonical"
            );
        }
    }

    #[test]
    fn every_position_has_a_legal_move() {
        for record in POSITIONS {
            let position = fen::parse(record).expect("bench FENs parse");
            assert!(
                !legal_moves(&position).is_empty(),
                "bench FEN {record:?} is terminal"
            );
        }
    }

    #[test]
    fn the_positions_are_distinct() {
        let distinct: HashSet<&str> = POSITIONS.iter().copied().collect();
        assert_eq!(distinct.len(), POSITIONS.len());
    }
}
