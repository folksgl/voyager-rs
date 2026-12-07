//! D-46's drift check: does each strength level still lose what it was fitted to lose?
//!
//! `tests/data/strength-fixture.tsv` (`tools/strength/fixture.py`, never edited) holds held-out
//! Lichess positions that no level plays from the book, with Stockfish's loss of expected score
//! for every legal move, and each table row's expected loss over all of them as fitted. This
//! test searches each position once at the largest budget, replays every row's budget from that
//! search (D-46's replay rule) and takes the exact expectation of its draw. A row whose loss
//! moves by more than [`TOLERANCE`] fails: a new net or search change has moved the calibration,
//! and the table needs refitting (`tools/strength/README.md`, `docs/releasing.md`).
//!
//! Slow in a debug build, so `#[ignore]`d:
//! `cargo test --release -p voyager --test strength_calibration -- --ignored --nocapture`.

use std::collections::HashMap;
use std::thread;

use voyager::board::Position;
use voyager::eval::{self, Network};
use voyager::notation::fen;
use voyager::search::strength::{self, Level, Settings, Strength, TABLE};
use voyager::search::{self, Limits, Shared, Signals, ThreadData, TranspositionTable};

/// How far a row's expected loss may move, relative to the fitted value.
const TOLERANCE: f64 = 0.10;

/// The search thread's stack size: `search::SEARCH_STACK`, which isn't public (INVARIANT 21).
const SEARCH_STACK: usize = 8 * 1024 * 1024;

const FIXTURE: &str = include_str!("data/strength-fixture.tsv");

/// One fixture position: the root and each legal move's loss.
struct Case {
    id: String,
    root: Position,
    loss: HashMap<String, f64>,
}

/// One completed iteration: its cumulative node count and each root move's score.
struct Iteration {
    nodes: u64,
    scores: Vec<strength::RootScore>,
}

fn fixture() -> (Vec<(u32, f64)>, Vec<Case>) {
    let mut levels = Vec::new();
    let mut cases = Vec::new();
    for line in FIXTURE.lines().filter(|l| !l.starts_with('#')).skip(1) {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["level", elo, expected, _] => {
                levels.push((elo.parse().unwrap(), expected.parse().unwrap()));
            }
            ["position", id, text, losses] => cases.push(Case {
                id: (*id).to_owned(),
                root: fen::parse(text).unwrap(),
                loss: losses
                    .split(' ')
                    .map(|pair| {
                        let (mv, loss) = pair.split_once(':').unwrap();
                        (mv.to_owned(), loss.parse().unwrap())
                    })
                    .collect(),
            }),
            _ => panic!("a bad fixture line: {line}"),
        }
    }
    (levels, cases)
}

/// Every completed iteration of one strength search at `nodes`.
fn iterations(case: &Case, nodes: u64, shared: Shared<'_>, td: &mut ThreadData) -> Vec<Iteration> {
    let limits = Limits {
        strength: Some(Strength {
            level: Level::Fixed(Settings {
                nodes,
                temperature: 0,
                book: None,
            }),
            seed: 0,
        }),
        ..Limits::default()
    };
    let mut out = Vec::new();
    search::search(&case.root, &[], &limits, shared, td, |report| {
        if !report.root_scores.is_empty() {
            out.push(Iteration {
                nodes: report.nodes,
                scores: report.root_scores.to_vec(),
            });
        }
    });
    out
}

/// A row's expected loss at one position: the replay rule picks the iteration, and the draw's
/// probabilities weight each move's loss.
fn expected_loss(case: &Case, log: &[Iteration], nodes: u64, temperature: u32) -> f64 {
    // Depth 0 always counts; a deeper iteration counts when it completed below the budget.
    let chosen = log
        .iter()
        .enumerate()
        .rfind(|(depth, it)| *depth == 0 || it.nodes < nodes)
        .map(|(_, it)| it)
        .expect("depth 0 always completes");
    let mut probabilities = vec![0.0; chosen.scores.len()];
    strength::probabilities(&chosen.scores, temperature, &mut probabilities);
    chosen
        .scores
        .iter()
        .zip(&probabilities)
        .map(|(s, p)| {
            let mv = s.mv.to_string();
            p * case
                .loss
                .get(&mv)
                .unwrap_or_else(|| panic!("{}: no loss for {mv}", case.id))
        })
        .sum()
}

#[test]
#[ignore = "slow in a debug build: run with --release -- --ignored"]
fn every_level_still_loses_what_it_was_fitted_to() {
    let (levels, cases) = fixture();
    assert_eq!(
        levels.iter().map(|&(elo, _)| elo).collect::<Vec<_>>(),
        TABLE.iter().map(|r| r.elo).collect::<Vec<_>>(),
        "the fixture was built for another table: rebuild it with tools/strength/fixture.py"
    );
    let budget = TABLE.iter().map(|r| r.nodes).max().unwrap();
    let net: Network = eval::net::load().expect("the embedded net loads");
    let workers = thread::available_parallelism().map_or(1, usize::from);
    let chunk = cases.len().div_ceil(workers);
    let logs: Vec<Vec<Iteration>> = thread::scope(|scope| {
        let handles: Vec<_> = cases
            .chunks(chunk)
            .map(|part| {
                let net = &net;
                thread::Builder::new()
                    .stack_size(SEARCH_STACK)
                    .spawn_scoped(scope, move || {
                        let tt = TranspositionTable::new(strength::HASH_MB);
                        let signals = Signals::new();
                        let shared = Shared {
                            signals: &signals,
                            tt: &tt,
                            net,
                            syzygy: None,
                        };
                        let mut td = ThreadData::new();
                        part.iter()
                            .map(|case| iterations(case, budget, shared, &mut td))
                            .collect::<Vec<_>>()
                    })
                    .unwrap()
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });

    let mut failures = Vec::new();
    println!("level  fitted    now       change");
    for (row, &(_, fitted)) in TABLE.iter().zip(&levels) {
        let total: f64 = cases
            .iter()
            .zip(&logs)
            .map(|(case, log)| expected_loss(case, log, row.nodes, row.temperature))
            .sum();
        let now = total / f64::from(u32::try_from(cases.len()).unwrap());
        let change = now / fitted - 1.0;
        println!(
            "{:>5}  {fitted:.6}  {now:.6}  {change:+.2}%",
            row.elo,
            change = change * 100.0
        );
        if change.abs() > TOLERANCE {
            failures.push(row.elo);
        }
    }
    assert!(
        failures.is_empty(),
        "levels {failures:?} moved by more than {:.0}%: refit the table",
        TOLERANCE * 100.0
    );
}
