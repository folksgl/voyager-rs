//! Sliding-attack throughput: the baseline S1.6's magic bitboards must beat.
//!
//! D-7 ships magics on the claim that they are "one multiply, one shift, and one load" —
//! that claim is only worth anything against a number, and this is the number. The plan's
//! gate for S1.6 is **magic ≥ 3× ray-walk** on both rook and bishop throughput; below that
//! the ~840 KiB of tables is not paying for itself and the indexing is suspect.
//!
//! Measured as attacks computed per second over a fixed square × occupancy sweep, so the
//! figure is comparable across backends even though their cost per call is not remotely
//! similar. The sweep is deterministic: same squares, same occupancies, same order, every
//! run — D-44's comparability discipline, applied to a Stage 1 baseline rather than to a
//! search.

// `criterion_group!` expands to an undocumented function, and the workspace warns
// on missing docs.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use voyager::board::{Bitboard, Square};
use voyager::movegen::{Magic, RayWalk, SlidingAttacks};

/// How many distinct occupancies each square is queried against.
const OCCUPANCIES: usize = 64;

/// Every square against a fixed set of occupancies, in a fixed order.
///
/// The boards come from the same xorshift triple the engine's own tables use, seeded once,
/// so the sweep is reproducible without a `rand` dependency. A raw xorshift word has around
/// 32 bits set, which is roughly an opening position's density — dense enough that most rays
/// terminate early, which is the case that matters, since a ray walk over an empty board
/// flatters itself by running to the edge every time.
fn sweep() -> Vec<(Square, Bitboard)> {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut cases = Vec::with_capacity(64 * OCCUPANCIES);

    for _ in 0..OCCUPANCIES {
        state ^= state << 12;
        state ^= state >> 25;
        state ^= state << 27;
        let occupancy = Bitboard::from_bits(state);
        for square in Square::ALL {
            cases.push((square, occupancy));
        }
    }

    cases
}

fn sliding(c: &mut Criterion) {
    let cases = sweep();

    let mut group = c.benchmark_group("attacks");
    group.throughput(Throughput::Elements(cases.len() as u64));

    group.bench_function("rook_raywalk", |b| {
        b.iter(|| {
            let mut acc = Bitboard::EMPTY;
            for &(square, occupancy) in &cases {
                acc |= RayWalk::rook_attacks(black_box(square), black_box(occupancy));
            }
            black_box(acc)
        });
    });

    group.bench_function("bishop_raywalk", |b| {
        b.iter(|| {
            let mut acc = Bitboard::EMPTY;
            for &(square, occupancy) in &cases {
                acc |= RayWalk::bishop_attacks(black_box(square), black_box(occupancy));
            }
            black_box(acc)
        });
    });

    group.bench_function("rook_magic", |b| {
        b.iter(|| {
            let mut acc = Bitboard::EMPTY;
            for &(square, occupancy) in &cases {
                acc |= Magic::rook_attacks(black_box(square), black_box(occupancy));
            }
            black_box(acc)
        });
    });

    group.bench_function("bishop_magic", |b| {
        b.iter(|| {
            let mut acc = Bitboard::EMPTY;
            for &(square, occupancy) in &cases {
                acc |= Magic::bishop_attacks(black_box(square), black_box(occupancy));
            }
            black_box(acc)
        });
    });

    group.finish();
}

criterion_group!(benches, sliding);
criterion_main!(benches);
