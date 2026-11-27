//! Perft throughput: S1.10's speed gate and the magic-against-ray-walk ratio.
//!
//! - `perft/startpos_d5_bulk_magic` is the absolute baseline, with a floor of 5 Mnps
//!   (`docs/benchmarks.md`, pending targets).
//! - `perft/startpos_d5_bulk_raywalk` is the same count with no magic table, so the two in one
//!   run give the whole-generator ratio S1.6 deferred its verdict to. Read it with the profile
//!   the plan records beside it: slider lookups are only part of a perft's work, so this ratio
//!   is bounded well below the attack-level one by everything else the generator does.
//! - `perft/kiwipete_d4_bulk_magic` is the castling-, en-passant- and promotion-heavy count.
//! - `perft/slider_lookups_{magic,raywalk}` replay every sliding-attack query the
//!   startpos depth-5 count makes — recorded once, outside the timed loop, by a backend that
//!   logs each query and answers it with the magics — through each backend. That is the
//!   attack-level ratio on **real perft occupancies**, the measurement S1.6's deferred verdict
//!   on the magics actually needs, and with the whole-perft times above it gives the share of
//!   a perft spent in slider lookups. The number of queries is printed at setup.
//!
//! Each iteration is a whole perft of millions of nodes, so the sample count is criterion's
//! minimum; throughput is in nodes per second, or lookups per second for the replays.

// `criterion_group!` expands to an undocumented function, and the workspace warns
// on missing docs.
#![allow(missing_docs)]

use std::cell::RefCell;
use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use voyager::board::{Bitboard, Position, Square};
use voyager::movegen::{Magic, PerftMode, RayWalk, SlidingAttacks, divide_with};
use voyager::notation::fen;

/// One sliding-attack query: the square, the occupancy, and whether it was a rook's.
type Query = (Square, Bitboard, bool);

thread_local! {
    /// The queries [`Recording`] has seen. Bench-only state; the engine has none (INVARIANT 19).
    static QUERIES: RefCell<Vec<Query>> = const { RefCell::new(Vec::new()) };
}

/// A backend that logs every query and answers it with the magics, so the perft it drives
/// is the real one.
struct Recording;

impl SlidingAttacks for Recording {
    fn rook_attacks(square: Square, occupancy: Bitboard) -> Bitboard {
        QUERIES.with(|q| q.borrow_mut().push((square, occupancy, true)));
        Magic::rook_attacks(square, occupancy)
    }

    fn bishop_attacks(square: Square, occupancy: Bitboard) -> Bitboard {
        QUERIES.with(|q| q.borrow_mut().push((square, occupancy, false)));
        Magic::bishop_attacks(square, occupancy)
    }
}

/// Answers every recorded query through backend `S`.
fn replay<S: SlidingAttacks>(queries: &[Query]) -> u64 {
    let mut acc = 0u64;
    for &(square, occupancy, rook) in queries {
        let attacks = if rook {
            S::rook_attacks(black_box(square), black_box(occupancy))
        } else {
            S::bishop_attacks(black_box(square), black_box(occupancy))
        };
        acc ^= attacks.bits();
    }
    acc
}

/// Kiwipete.
const KIWIPETE: &str = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";

/// One bulk perft over backend `S`, asserting the count it must reach.
fn count<S: SlidingAttacks>(position: &mut Position, depth: u8, expected: u64) -> u64 {
    let nodes = divide_with::<S>(position, depth, PerftMode::Bulk, |_, _| {})
        .expect("bulk perft cannot fail");
    assert_eq!(nodes, expected, "perft disagrees with the standard suite");
    nodes
}

fn perft(c: &mut Criterion) {
    let mut group = c.benchmark_group("perft");
    group.sample_size(10);

    let mut start = Position::startpos();
    group.throughput(Throughput::Elements(4_865_609));
    group.bench_function("startpos_d5_bulk_magic", |b| {
        b.iter(|| black_box(count::<Magic>(&mut start, 5, 4_865_609)));
    });
    group.bench_function("startpos_d5_bulk_raywalk", |b| {
        b.iter(|| black_box(count::<RayWalk>(&mut start, 5, 4_865_609)));
    });

    let mut kiwipete = fen::parse(KIWIPETE).expect("a valid record");
    group.throughput(Throughput::Elements(4_085_603));
    group.bench_function("kiwipete_d4_bulk_magic", |b| {
        b.iter(|| black_box(count::<Magic>(&mut kiwipete, 4, 4_085_603)));
    });

    // Record the startpos depth-5 count's slider queries, then replay them through each backend.
    count::<Recording>(&mut start, 5, 4_865_609);
    let queries = QUERIES.with(RefCell::take);
    let rooks = queries.iter().filter(|q| q.2).count();
    eprintln!(
        "startpos d5 bulk makes {} slider lookups ({rooks} rook, {} bishop)",
        queries.len(),
        queries.len() - rooks
    );
    assert_eq!(replay::<Magic>(&queries), replay::<RayWalk>(&queries));
    group.throughput(Throughput::Elements(queries.len() as u64));
    group.bench_function("slider_lookups_magic", |b| {
        b.iter(|| black_box(replay::<Magic>(&queries)));
    });
    group.bench_function("slider_lookups_raywalk", |b| {
        b.iter(|| black_box(replay::<RayWalk>(&queries)));
    });

    group.finish();
}

criterion_group!(benches, perft);
criterion_main!(benches);
