//! Static exchange evaluation throughput (D-20, D-21), S4.2's baseline with no gate.
//!
//! The workload is every legal capture in every position up to one ply from the 50 `bench`
//! FENs. That is the call quiescence (S4.6) and ordering (S4.7) will make on each capture they
//! consider. Measured in SEE calls per second.

// `criterion_group!` expands to an undocumented function, and the workspace warns
// on missing docs.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use voyager::bench::POSITIONS;
use voyager::board::Position;
use voyager::movegen::{
    CheckInfo, Move, MoveList, generate, is_legal, make_move, see, unmake_move,
};
use voyager::notation::fen;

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

/// Each bench position and every position one legal ply from it, with that position's legal
/// captures.
fn workload() -> Vec<(Position, Vec<Move>)> {
    let mut work = Vec::new();
    let mut add = |position: &Position| {
        let captures: Vec<Move> = legal_moves(position)
            .into_iter()
            .filter(|m| m.is_capture())
            .collect();
        if !captures.is_empty() {
            work.push((position.clone(), captures));
        }
    };
    for record in POSITIONS {
        let mut position = fen::parse(record).expect("bench FENs parse");
        add(&position);
        for m in legal_moves(&position) {
            let undo = make_move(&mut position, m);
            add(&position);
            unmake_move(&mut position, m, undo);
        }
    }
    work
}

fn see_bench(c: &mut Criterion) {
    let work = workload();
    let calls: usize = work.iter().map(|(_, captures)| captures.len()).sum();
    let mut group = c.benchmark_group("see");
    group.throughput(Throughput::Elements(calls as u64));
    group.bench_function("captures", |b| {
        b.iter(|| {
            let mut total = 0_i64;
            for (position, captures) in &work {
                for &m in captures {
                    total += i64::from(see(black_box(position), black_box(m)));
                }
            }
            total
        });
    });
    group.finish();
}

criterion_group!(benches, see_bench);
criterion_main!(benches);
