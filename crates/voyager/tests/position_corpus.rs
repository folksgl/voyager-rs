//! D-40's two differentials over the position corpus that `training/position_corpus` generates
//! (D-43): legality against python-chess, and evasions against full generation. Two more checks
//! ride along: `is_pseudo_legal` against `generate` (INVARIANT 15), and the evaluation's colour
//! symmetry (D-28, INVARIANT 26).
//!
//! D-12 makes perft self-consistent: every count goes through the same `is_legal` filter the search
//! uses, so a bug in the filter agrees with itself. This test shares none of Voyager's code with its
//! oracle. Each row holds a position and the exact set of legal moves python-chess, an independent
//! implementation, gives for it, and Voyager must produce exactly that set: no move missing, none
//! extra.
//!
//! The evasion differential (D-20, INVARIANT 12) runs on the in-check rows. There, `evasions`
//! filtered by `is_legal` must also be exactly the row's set. Since the legality check has
//! already tied that set to full generation, this is the required set equality between the two
//! generators, with python-chess standing behind both.
//!
//! `is_pseudo_legal` must accept exactly the moves `generate` produces (D-19). Every row checks
//! its own generated moves and the previous row's: a move from another position, the way a
//! transposition-table collision would hand one over. Every 100th row also checks all 65,536
//! encodings.
//!
//! Every row must evaluate exactly as its mirror does: `evaluate(pos) == evaluate(pos.mirror())`,
//! the same value and the same sign, since `mirror()` also hands the move to the other side and
//! scores are side-to-move relative (D-28, the net's contract in `requirements-nnue.md` §7.3).
//! For today's evaluation, which is the net alone, this holds by construction: its features are
//! relative to each perspective and its inference is integer-only. So for now it checks Voyager's
//! wiring (which accumulator goes in as "us", which king square each perspective refreshes
//! from) and every adopted net and crate version. Its real job comes later, when terms outside
//! the net arrive, such as S7.3's KPK bitbase: a term written for White and wrong for Black.
//! Castling rights and the en passant square are not net features, so the rows rich in them add
//! only positional variety here.
//!
//! - Every `cargo test` checks the committed sample, `tests/data/position-corpus.tsv` (10,000 rows).
//! - The nightly tier checks the full corpus. Build it with `training/position_corpus` (see its
//!   README), then run `VOYAGER_POSITION_CORPUS=<path> cargo test --release -p voyager --test
//!   position_corpus -- --ignored`. The path is absolute, or relative to `crates/voyager`:
//!   cargo runs integration tests from the package directory.
//!
//! The corpus is generated, never edited by hand: when it needs to change, rebuild it.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use voyager::board::Position;
use voyager::eval::{Accumulators, Network, evaluate, net};
use voyager::movegen::{CheckInfo, Move, MoveList, evasions, generate, is_legal, is_pseudo_legal};
use voyager::notation::fen;

/// The committed sample.
const SAMPLE: &str = include_str!("data/position-corpus.tsv");

/// What a run covered.
#[derive(Debug, Default)]
struct Coverage {
    positions: usize,
    from_games: usize,
    in_check: usize,
    evasions_checked: usize,
    without_moves: usize,
    /// Rows whose own and previous-row moves went through `is_pseudo_legal`.
    pseudo_legal_checked: usize,
    /// Rows scanned over every move encoding.
    pseudo_legal_scanned: usize,
    /// Rows evaluated against their mirror.
    mirrored: usize,
    /// How many different values the evaluation gave. A constant evaluation is trivially
    /// symmetric, so this guards the symmetry check against passing vacuously.
    distinct_evals: usize,
}

/// The evaluation of `position` and of its mirror, if they differ (D-28).
fn mirror_asymmetry(net: &Network, position: &Position) -> Result<i32, (i32, i32)> {
    let eval = |p: &Position| {
        let mut accumulators = Accumulators::default();
        accumulators.refresh(net, p);
        evaluate(net, p, &accumulators)
    };
    let (own, of_mirror) = (eval(position), eval(&position.mirror()));
    if own == of_mirror {
        Ok(own)
    } else {
        Err((own, of_mirror))
    }
}

/// How often a row gets the full 65,536-encoding `is_pseudo_legal` scan.
const SCAN_EVERY: usize = 100;

/// `is_pseudo_legal` against `generate` in `position`: its own moves, the moves `foreign`
/// (generated elsewhere), and every encoding if `scan`. Returns the first disagreement.
fn pseudo_legal_disagreement(
    position: &Position,
    own: &[Move],
    foreign: &[Move],
    scan: bool,
) -> Option<String> {
    let mut generated = vec![false; 1 << 16];
    for &m in own {
        generated[usize::from(m.bits())] = true;
    }
    let candidates: Box<dyn Iterator<Item = Move>> = if scan {
        Box::new((0..=u16::MAX).map(Move::from_bits))
    } else {
        Box::new(own.iter().chain(foreign).copied())
    };
    for m in candidates {
        let expected = generated[usize::from(m.bits())];
        if is_pseudo_legal(position, m) != expected {
            return Some(format!(
                "{m} ({:?}): generated {expected}, is_pseudo_legal {}",
                m.flag(),
                !expected
            ));
        }
    }
    None
}

/// Voyager's legal moves in `position`, spelled the way the corpus spells them.
fn legal_moves(position: &Position) -> BTreeSet<String> {
    let check_info = CheckInfo::new(position);
    let mut list = MoveList::new();
    generate(position, &mut list);
    list.as_slice()
        .iter()
        .filter(|&&m| is_legal(position, &check_info, m))
        .map(ToString::to_string)
        .collect()
}

/// Voyager's legal evasions in `position`, which must be in check.
fn legal_evasions(position: &Position, check_info: &CheckInfo) -> BTreeSet<String> {
    let mut list = MoveList::new();
    evasions(position, check_info, &mut list);
    list.as_slice()
        .iter()
        .filter(|&&m| is_legal(position, check_info, m))
        .map(ToString::to_string)
        .collect()
}

/// A report line for one disagreement: the moves missing from `actual`, and those extra to it.
fn disagreement(
    what: &str,
    line: usize,
    record: &str,
    expected: &BTreeSet<String>,
    actual: &BTreeSet<String>,
) -> String {
    let missing: Vec<&String> = expected.difference(actual).collect();
    let extra: Vec<&String> = actual.difference(expected).collect();
    format!("line {line}: {what}: {record}\n    missing {missing:?}\n    extra   {extra:?}")
}

/// Checks every row of `corpus`, panicking with the first disagreements if there are any.
fn check(corpus: &str) -> Coverage {
    let mut coverage = Coverage::default();
    let mut failures = Vec::new();
    let mut previous: Vec<Move> = Vec::new();
    let net = net::load().expect("the embedded net loads");
    let mut evals = BTreeSet::new();
    for (index, line) in corpus.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let [source, record, moves] = fields[..] else {
            panic!("line {}: expected three tab-separated fields", index + 1);
        };
        let position = fen::parse(record)
            .unwrap_or_else(|e| panic!("line {}: Voyager rejects `{record}`: {e}", index + 1));

        let expected: BTreeSet<String> = moves.split_whitespace().map(str::to_owned).collect();
        let actual = legal_moves(&position);
        if actual != expected {
            failures.push(disagreement(
                "legal moves",
                index + 1,
                record,
                &expected,
                &actual,
            ));
        }

        let check_info = CheckInfo::new(&position);
        if check_info.in_check() {
            let evading = legal_evasions(&position, &check_info);
            if evading != expected {
                failures.push(disagreement(
                    "evasions",
                    index + 1,
                    record,
                    &expected,
                    &evading,
                ));
            }
            coverage.in_check += 1;
            coverage.evasions_checked += 1;
        }

        let mut list = MoveList::new();
        generate(&position, &mut list);
        let scan = coverage.positions % SCAN_EVERY == 0;
        if let Some(problem) =
            pseudo_legal_disagreement(&position, list.as_slice(), &previous, scan)
        {
            failures.push(format!(
                "line {}: is_pseudo_legal: {record}\n    {problem}",
                index + 1
            ));
        }
        coverage.pseudo_legal_checked += 1;
        coverage.pseudo_legal_scanned += usize::from(scan);
        previous = list.as_slice().to_vec();

        match mirror_asymmetry(&net, &position) {
            Ok(eval) => {
                evals.insert(eval);
            }
            Err((own, of_mirror)) => failures.push(format!(
                "line {}: eval {own} != eval(mirror) {of_mirror}: {record}",
                index + 1
            )),
        }
        coverage.mirrored += 1;

        coverage.positions += 1;
        coverage.from_games += usize::from(source == "game");
        coverage.without_moves += usize::from(expected.is_empty());
    }
    coverage.distinct_evals = evals.len();

    if !failures.is_empty() {
        let mut report = format!(
            "{} failures over {} positions:\n",
            failures.len(),
            coverage.positions
        );
        for failure in failures.iter().take(20) {
            let _ = writeln!(report, "{failure}");
        }
        panic!("{report}");
    }
    coverage
}

#[test]
fn the_committed_sample_agrees_with_python_chess() {
    let coverage = check(SAMPLE);
    // Guards against an empty or truncated sample, and against one that lost its shape: the
    // builder draws about 70% of rows from real games and at least 10% in check. Every
    // in-check row runs the evasion differential.
    assert_eq!(coverage.positions, 10_000, "{coverage:?}");
    assert!(coverage.from_games >= 6_500, "{coverage:?}");
    assert!(coverage.in_check >= 1_000, "{coverage:?}");
    assert_eq!(coverage.evasions_checked, coverage.in_check, "{coverage:?}");
    assert!(coverage.without_moves > 0, "{coverage:?}");
    assert_eq!(
        coverage.pseudo_legal_checked, coverage.positions,
        "{coverage:?}"
    );
    assert_eq!(coverage.pseudo_legal_scanned, 100, "{coverage:?}");
    assert_eq!(coverage.mirrored, coverage.positions, "{coverage:?}");
    // About 1,950 different values come out of the committed net; a constant evaluation would
    // pass the symmetry check vacuously.
    assert!(coverage.distinct_evals >= 1_000, "{coverage:?}");
}

#[test]
#[ignore = "nightly: the full corpus; set VOYAGER_POSITION_CORPUS to its path"]
fn the_full_corpus_agrees_with_python_chess() {
    let path = std::env::var("VOYAGER_POSITION_CORPUS").expect(
        "set VOYAGER_POSITION_CORPUS to the full corpus, \
         training/data/position_corpus/positions.tsv",
    );
    let corpus = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let coverage = check(&corpus);
    assert!(coverage.positions >= 100_000, "{coverage:?}");
    assert_eq!(coverage.mirrored, coverage.positions, "{coverage:?}");
}
