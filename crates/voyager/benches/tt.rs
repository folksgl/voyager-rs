//! Transposition-table throughput (D-19), S4.4's baseline with no gate.
//!
//! The keys are those of real positions: every position two legal plies from each of the 50
//! `bench` FENs, 55,031 distinct keys. Spread over a 16 MiB table (the `Hash` default),
//! most probes leave the cache, which is the cost the search will pay.
//!
//! - `tt/store` writes every key once, into a table that fills as it goes.
//! - `tt/probe_hit` looks up every key after all of them were stored. A few collide and miss,
//!   as they would in a search.
//! - `tt/probe_miss` looks up every key in an empty table: a full scan of four empty slots.
//!
//! Each is measured in operations per second.

// `criterion_group!` expands to an undocumented function, and the workspace warns
// on missing docs.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use voyager::bench::POSITIONS;
use voyager::board::{Key, Position};
use voyager::movegen::{CheckInfo, Move, MoveList, generate, is_legal, make_move, unmake_move};
use voyager::notation::fen;
use voyager::search::TranspositionTable;

/// Every legal move of `position`.
fn legal_moves(position: &Position) -> Vec<Move> {
    let mut list = MoveList::new();
    generate(position, &mut list);
    let check_info = CheckInfo::new(position);
    list.as_slice()
        .iter()
        .copied()
        .filter(|&m| is_legal(position, &check_info, m))
        .collect()
}

/// The keys of every position two plies from each bench FEN, deduplicated, in a fixed order.
fn keys() -> Vec<Key> {
    let mut keys = Vec::new();
    for fen in POSITIONS {
        let mut position = fen::parse(fen).expect("bench FENs parse");
        for first in legal_moves(&position) {
            let undo = make_move(&mut position, first);
            for second in legal_moves(&position) {
                let undo = make_move(&mut position, second);
                keys.push(position.key());
                unmake_move(&mut position, second, undo);
            }
            unmake_move(&mut position, first, undo);
        }
    }
    let mut seen = std::collections::HashSet::new();
    keys.retain(|k| seen.insert(*k));
    keys
}

fn tt(c: &mut Criterion) {
    let keys = keys();
    let mut group = c.benchmark_group("tt");
    group.throughput(Throughput::Elements(keys.len() as u64));

    let table = TranspositionTable::default();
    group.bench_function("store", |b| {
        b.iter(|| {
            for (score, &key) in (-100..100).cycle().zip(&keys) {
                table.store(key, 4, Move::NONE, score, Some(score), 6, -50, 50, 3);
            }
        });
    });

    group.bench_function("probe_hit", |b| {
        b.iter(|| {
            let mut found = 0_u32;
            for &key in &keys {
                found += u32::from(black_box(table.probe(key, 4)).is_some());
            }
            found
        });
    });

    let empty = TranspositionTable::default();
    group.bench_function("probe_miss", |b| {
        b.iter(|| {
            let mut found = 0_u32;
            for &key in &keys {
                found += u32::from(black_box(empty.probe(key, 4)).is_some());
            }
            found
        });
    });
    group.finish();
}

criterion_group!(benches, tt);
criterion_main!(benches);
