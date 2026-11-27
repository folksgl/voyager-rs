//! Parsing and serialization throughput.
//!
//! The workload that matters is bulk loading: perft and `.epd` suites of 10^5-10^6
//! positions. A branchy placement scanner was measured against the table-driven one
//! and was ~1.9% faster; the table was kept anyway, for correctness by construction.

// `criterion_group!` expands to an undocumented function, and the workspace warns
// on missing docs.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use voyager::notation::fen::{ParseOptions, parse_with, serialize};

/// A spread of real positions: opening, middlegame, endgame, and both clock widths.
const CORPUS: [&str; 8] = [
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1",
    "rnbqkbnr/pp1ppppp/8/2p5/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2",
    "r1bqkbnr/pppp1ppp/2n5/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R b KQkq - 3 3",
    "2rr3k/pp3pp1/1nnqbN1p/3pN3/2pP4/2P3Q1/PPB4P/R4RK1 w - - 0 24",
    "8/8/8/4k3/8/8/4K3/8 w - - 0 1",
    "8/7p/5k2/5p2/p1p2P2/Pr1pPK2/1P1R3P/8 b - - 12 46",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
];

fn parsing(c: &mut Criterion) {
    let total: usize = CORPUS.iter().map(|record| record.len()).sum();
    let options = ParseOptions::default();

    // Every record must actually parse. Since S1.5 the default options apply FEN rule S4,
    // which is an attack test — and a record that fails a legality rule returns early, so a corpus
    // that had gone stale would quietly turn this into a benchmark of rejection.
    assert!(
        CORPUS
            .iter()
            .all(|record| parse_with(record, options).is_ok()),
        "the benchmark corpus must be legal under the options being measured"
    );

    let mut group = c.benchmark_group("parse");
    group.throughput(Throughput::Bytes(total as u64));
    group.bench_function("fen", |b| {
        b.iter(|| {
            for record in CORPUS {
                black_box(parse_with(black_box(record), options).is_ok());
            }
        });
    });
    group.finish();
}

fn serializing(c: &mut Criterion) {
    let positions: Vec<_> = CORPUS
        .iter()
        .filter_map(|record| parse_with(record, ParseOptions::default()).ok())
        .collect();
    let total: usize = CORPUS.iter().map(|record| record.len()).sum();

    let mut group = c.benchmark_group("serialize");
    group.throughput(Throughput::Bytes(total as u64));
    group.bench_function("to_string", |b| {
        b.iter(|| {
            for position in &positions {
                black_box(serialize(black_box(position)));
            }
        });
    });
    group.finish();
}

criterion_group!(benches, parsing, serializing);
criterion_main!(benches);
