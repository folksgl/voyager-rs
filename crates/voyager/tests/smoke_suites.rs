//! D-42's smoke suites: Win at Chess (WAC) and the null-move test positions.
//!
//! **No suite result may override an SPRT verdict (D-42).** These tests catch a search that has
//! broken outright, in seconds rather than the hours an SPRT takes. They don't measure playing
//! strength. A WAC count that drops below its floor means something broke, so find out what.
//! A count that rises is not evidence for a patch. Never tune toward these positions.
//!
//! - **WAC** (`data/wac.epd`, 300 positions) passes when at least [`WAC_FLOOR`] are solved
//!   within [`WAC_NODES`] each. The floor is a regression gate, set just under the count
//!   measured when it was last raised.
//! - **Null-move positions** (`data/null-move.epd`, 5 zugzwang positions) must all be solved,
//!   each within [`NULL_MOVE_NODES`] or its own budget in [`NULL_MOVE_DEEP`], except those
//!   [`NULL_MOVE_EXEMPT`] names. They exist as the zugzwang check on D-22's null-move
//!   guard: a null move in a zugzwang position "passes" into a position the side to move
//!   could never reach, and the search prunes away the only winning line.
//!
//! A position is solved when the engine's move is one of the record's `bm` moves and none of its
//! `am` moves. Each search is single-threaded and fixed-node from a cleared table and cleared
//! thread state, the same reset `bench` does. So the results are deterministic and don't
//! depend on the machine.
//!
//! The searches are slow in a debug build, so both tests are `#[ignore]`d. CI runs them on
//! every push, in release (about 30 s together):
//!
//! ```sh
//! cargo test --release -p voyager --test smoke_suites -- --ignored --nocapture
//! ```
//!
//! Release, not the `perft` profile: debug assertions (among them D-24's incremental-equals-refresh
//! accumulator check) make the search several times slower. WAC took 147 s there against 25 s
//! in release. Plain `cargo test` and the perft tier already cover the debug assertions.

mod common;

use std::thread;

use common::san;
use voyager::board::Position;
use voyager::eval::{self, Network};
use voyager::notation::fen;
use voyager::search::{self, Limits, Shared, Signals, ThreadData, TranspositionTable};

/// Nodes each WAC position is searched for.
const WAC_NODES: u64 = 200_000;

/// The fewest WAC positions that must be solved at [`WAC_NODES`].
///
/// Measured 2026-11-27, unpruned engine (stage 5, before any of D-22's selectivity): 233/300 at
/// 200k nodes, about 25 s in release. For reference, 219 at 100k and 242 at 400k. Raised
/// 2026-11-28 with null-move pruning (S6.2), which solves 247, with reverse futility (S6.3),
/// 250, and with late move reductions (S6.4), 258. The floor sits 8 below the latest
/// measurement, so ordinary search changes don't trip it and a broken search does.
/// Re-measure and raise it as the engine improves. Never lower it to let a patch through:
/// find out what broke.
///
/// Lowered once, 2026-11-28, under D-42's rule that no suite overrides an SPRT. Late move
/// pruning (S6.5) and futility (S6.6) each solved 259. Internal iterative reductions (S6.7)
/// solve 240, and passed their gain SPRT at +24.1 ± 14.9 Elo. The cause is known, not a broken
/// search: a fail-low stores no move, so IIR reduces every all-node, which costs tactics per
/// node at every budget (100k–800k: 225/240/261/275 against 238/259/273/281) and wins games.
/// The floor sits 8 below 240 again.
const WAC_FLOOR: usize = 232;

/// Nodes each null-move position is searched for, unless [`NULL_MOVE_DEEP`] names it.
///
/// Measured 2026-11-27 (unpruned): zugzwang.001, .002, .004 and .005 settle on their `bm` by
/// depth 9, within 200k nodes. This budget leaves a tenfold margin.
const NULL_MOVE_NODES: u64 = 2_000_000;

/// Null-move positions that need a larger budget than [`NULL_MOVE_NODES`].
///
/// The standing rule (D-42, amended 2026-12-02): when a change that has passed its STC and LTC
/// SPRTs needs more nodes to solve a position, its budget here becomes 1.25× the node count from
/// which the changed engine plays the solution and keeps it at larger budgets, rounded up to a
/// million, in the change's own commit. The comment below records the change and its tests. A
/// position no budget solves joins [`NULL_MOVE_EXEMPT`] only with the user's approval.
///
/// zugzwang.004 is the one the material guard can't protect: White has a queen and a bishop,
/// and the winning Qxh4 needs a zugzwang that a null move skips. Plain null-move pruning never
/// finds it (still Bf6 at 20M nodes, depth 21). With S6.2's verification search it switches
/// to Qxh4 at about 2.14M nodes. 5M leaves a margin over that. Reverse futility (S6.3) hid it
/// again, at any budget, until it too was turned off inside the verification search. With
/// that guard it switches at about 0.98M, and with late move reductions (S6.4) at 1.09M.
/// S7.2's SPSA margins (`RfpMargin` 72, down from 80) push it to 20.8M nodes, depth 30: reverse
/// futility cuts more of the shallow queen-up nodes outside the verification search. They passed
/// their gain SPRT anyway (`OpenBench` test 16), so the budget became 25M (D-22, amended
/// 2026-11-29). S3's continuation history and S4's pawn correction history, each within 25M
/// alone, together push it to 28.6M nodes, depth 32, and it holds Qxh4 through 146M. Both passed
/// their gain SPRTs (tests 40 and 48, 41 and 47), so the budget became 35M (D-22, amended
/// 2026-11-30). Larger reductions at expected cut nodes push it to 73.8M nodes, depth 35, and it
/// holds Qxh4 through 300M. They passed their gain SPRTs (tests 98 and 99), so the budget is 93M
/// (D-22, amended 2026-12-03).
///
/// zugzwang.005 outgrew [`NULL_MOVE_NODES`] with futility pruning (S6.6). The pruned searches
/// need depth for its Nxd5, not a guard: before futility it switches from Rd8 at depth 19
/// (1.60M nodes), with futility at depth 22 (4.76M). Turning futility off inside the null-move
/// verification (depth 20, 2.97M), exempting quiet checks (depth 20, 2.15M), or both (depth 22,
/// 5.33M) moved it no further than the tree's shape does. 10M leaves a margin over 4.76M.
const NULL_MOVE_DEEP: &[(&str, u64)] =
    &[("zugzwang.004", 93_000_000), ("zugzwang.005", 10_000_000)];

/// Null-move positions that aren't searched: their result no longer says anything about the
/// null-move guard.
///
/// zugzwang.003 is a deep pawn ending. Both sides have only pawns, so D-22's material guard
/// keeps null move out of its search entirely. The unpruned engine switched to g5 at depth 19
/// (24M nodes), and through S6.6 it was solved within 40M. Since the selectivity, the switch
/// depends on the table's replacements, not on the guard: on 2026-11-28 `main` (S6.6) found g5
/// at depth 30 with 16 MiB and at depth 32 with 64 MiB, and never with 256 MiB (185M nodes,
/// depth 40). With internal iterative reductions (S6.7) it stays on Ke7 through depth 44. The
/// guard itself is checked exactly, on this position among others, by the unit test
/// `the_zugzwang_guard_never_passes_with_only_pawns` in `search`.
const NULL_MOVE_EXEMPT: &[&str] = &["zugzwang.003"];

/// The transposition table size, in mebibytes, matching `bench`'s.
const HASH_MB: usize = 16;

/// The search thread's stack size: `search::SEARCH_STACK`, which isn't public (INVARIANT 21).
const SEARCH_STACK: usize = 8 * 1024 * 1024;

/// One suite record.
struct Record {
    /// The `id` operand.
    id: String,
    /// The position.
    position: Position,
    /// The `bm` moves, normalized.
    best: Vec<String>,
    /// The `am` moves, normalized.
    avoid: Vec<String>,
}

/// Parses a suite file. Each non-comment line is EPD (four fields, then operations) or a
/// complete FEN followed by operations.
///
/// # Panics
///
/// On any record that doesn't parse, lacks an `id` or a `bm`/`am`, or names a move that isn't
/// exactly one legal move. A broken record is a broken suite, not a miss.
fn parse_suite(text: &str) -> Vec<Record> {
    text.lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .map(parse_record)
        .collect()
}

fn parse_record(line: &str) -> Record {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let has_counters = fields.len() > 6
        && fields[4].bytes().all(|b| b.is_ascii_digit())
        && fields[5].bytes().all(|b| b.is_ascii_digit());
    let (position, operations) = if has_counters {
        let fen_len = fields[..6].join(" ").len();
        let position = fen::parse(&fields[..6].join(" "))
            .unwrap_or_else(|e| panic!("FEN part of {line:?} doesn't parse: {e}"));
        // The FEN's fields are single-space separated in every record, so its text is a prefix.
        assert!(line.starts_with(&fields[..6].join(" ")), "{line:?}");
        (position, &line[fen_len..])
    } else {
        let position =
            fen::parse_epd(line).unwrap_or_else(|e| panic!("EPD {line:?} doesn't parse: {e}"));
        let epd_len = fields[..4].join(" ").len();
        assert!(line.starts_with(&fields[..4].join(" ")), "{line:?}");
        (position, &line[epd_len..])
    };

    let mut id = None;
    let mut best = Vec::new();
    let mut avoid = Vec::new();
    for operation in operations
        .split(';')
        .map(str::trim)
        .filter(|op| !op.is_empty())
    {
        let (opcode, operands) = operation.split_once(' ').unwrap_or((operation, ""));
        match opcode {
            "id" => id = Some(operands.trim().trim_matches('"').to_owned()),
            "bm" => best.extend(operands.split_whitespace().map(san::normalize)),
            "am" => avoid.extend(operands.split_whitespace().map(san::normalize)),
            _ => {}
        }
    }
    let id = id.unwrap_or_else(|| panic!("{line:?} has no id"));
    assert!(
        !best.is_empty() || !avoid.is_empty(),
        "{id} has no bm or am"
    );

    let legal = san::legal_moves(&position);
    let sans: Vec<String> = legal
        .iter()
        .map(|&m| san::write(&position, &legal, m))
        .collect();
    for wanted in best.iter().chain(&avoid) {
        let matches = sans.iter().filter(|s| *s == wanted).count();
        assert_eq!(
            matches, 1,
            "{id}: {wanted} matches {matches} legal moves of {sans:?}"
        );
    }

    Record {
        id,
        position,
        best,
        avoid,
    }
}

/// What a suite run found.
struct Outcome {
    /// How many records were solved.
    solved: usize,
    /// `id: played move` for every record that wasn't.
    missed: Vec<String>,
}

/// Searches each record for `budget(id)` nodes from a cleared table and thread state.
fn run_suite(records: &[Record], budget: impl Fn(&str) -> u64 + Sync) -> Outcome {
    let net: Network = eval::net::load().expect("the embedded net loads");
    thread::scope(|scope| {
        thread::Builder::new()
            .name("smoke".to_owned())
            .stack_size(SEARCH_STACK)
            .spawn_scoped(scope, || {
                let tt = TranspositionTable::new(HASH_MB);
                let signals = Signals::new();
                let shared = Shared {
                    signals: &signals,
                    tt: &tt,
                    net: &net,
                    syzygy: None,
                };
                let mut td = ThreadData::new();
                let mut outcome = Outcome {
                    solved: 0,
                    missed: Vec::new(),
                };
                for record in records {
                    let limits = Limits {
                        nodes: Some(budget(&record.id)),
                        ..Limits::default()
                    };
                    tt.clear();
                    td.clear();
                    let best =
                        search::search(&record.position, &[], &limits, shared, &mut td, |_| {})
                            .best;
                    let legal = san::legal_moves(&record.position);
                    let played = san::write(&record.position, &legal, best);
                    let solved = (record.best.is_empty() || record.best.contains(&played))
                        && !record.avoid.contains(&played);
                    if solved {
                        outcome.solved += 1;
                    } else {
                        outcome.missed.push(format!("{}: {played}", record.id));
                    }
                }
                outcome
            })
            .expect("the search thread starts")
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

#[test]
fn suites_parse_and_every_named_move_is_legal() {
    let wac = parse_suite(include_str!("data/wac.epd"));
    assert_eq!(wac.len(), 300);
    let null_move = parse_suite(include_str!("data/null-move.epd"));
    assert_eq!(null_move.len(), 5);
}

#[test]
#[ignore = "slow in debug; CI runs it in release"]
fn wac_stays_above_its_floor() {
    let records = parse_suite(include_str!("data/wac.epd"));
    let outcome = run_suite(&records, |_| WAC_NODES);
    // Shown with --nocapture: the number to re-measure the floor from.
    println!(
        "WAC: {}/{} solved at {WAC_NODES} nodes",
        outcome.solved,
        records.len()
    );
    assert!(
        outcome.solved >= WAC_FLOOR,
        "WAC solved {} < floor {WAC_FLOOR} at {WAC_NODES} nodes; missed: {}",
        outcome.solved,
        outcome.missed.join(", ")
    );
}

#[test]
#[ignore = "slow in debug; CI runs it in release"]
fn every_null_move_position_is_solved() {
    let mut records = parse_suite(include_str!("data/null-move.epd"));
    for id in NULL_MOVE_EXEMPT {
        assert!(
            records.iter().any(|r| r.id == *id),
            "{id} isn't in the suite"
        );
    }
    records.retain(|r| !NULL_MOVE_EXEMPT.contains(&r.id.as_str()));
    for (id, _) in NULL_MOVE_DEEP {
        assert!(
            records.iter().any(|r| r.id == *id),
            "{id} isn't in the suite"
        );
    }
    let outcome = run_suite(&records, |id| {
        NULL_MOVE_DEEP
            .iter()
            .find(|(deep, _)| *deep == id)
            .map_or(NULL_MOVE_NODES, |&(_, nodes)| nodes)
    });
    assert!(
        outcome.missed.is_empty(),
        "null-move positions missed: {}",
        outcome.missed.join(", ")
    );
}
