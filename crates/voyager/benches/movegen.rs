//! Move generation throughput: the bulk generator, the legality filter over its output, and the
//! evasion generator against generate-and-filter at in-check nodes.
//!
//! S1.8's two baselines (`docs/benchmarks.md`) have no gate. The obligation they carry is
//! forward: S4.9's staged picker must leave generation byte-identical (INVARIANT 11), and these
//! are the numbers it will be measured against.
//!
//! - `movegen/generate` writes every pseudo-legal move of four positions — the opening, the
//!   castling- and en-passant-rich Kiwipete, a middlegame and the pin-heavy endgame — and is
//!   measured in moves generated per second.
//! - `movegen/legal_filter` builds each position's `CheckInfo` and runs `is_legal` over its
//!   pre-generated list: the per-node cost D-12 pays at a node whose every move is tried.
//! - `movegen/evasions` and `movegen/generate_in_check` are S1.9's pair. Each does the whole
//!   in-check node: build the `CheckInfo`, generate, and run `is_legal` over every move. One
//!   generates with `evasions`, the other with `generate`. Both are measured in nodes per
//!   second. D-20's gate is the ratio: evasions **≥ 2×** generate-and-filter.
//! - `movegen/is_pseudo_legal` is S4.1's baseline, with no gate. It asks each position about
//!   its own generated moves and about the previous position's, so about half are rejected:
//!   the mix a transposition-table probe sees after a key collision. It is measured in moves
//!   checked per second.

// `criterion_group!` expands to an undocumented function, and the workspace warns
// on missing docs.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use voyager::board::Position;
use voyager::movegen::{CheckInfo, MoveList, evasions, generate, is_legal, is_pseudo_legal};
use voyager::notation::fen;

/// The positions, by name: the opening, Kiwipete, a middlegame, and the en-passant-and-pins
/// endgame from the standard perft suite.
const POSITIONS: [&str; 4] = [
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
    "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
];

/// The in-check positions. The rule: the first eight in-check `game` rows of the committed
/// position-corpus sample (`tests/data/position-corpus.tsv`, D-43), in file order. They are
/// queen, knight, rook, knight, bishop, queen, queen and queen checks.
const IN_CHECK: [&str; 8] = [
    "4r3/3N3p/4p1p1/kp1p1pP1/3P4/Qpr5/P4PP1/6K1 b - - 1 41",
    "8/5p2/2n2N1p/pp1k4/5PP1/PP2K3/2P5/8 b - - 4 42",
    "2k4r/1pp1bpQ1/p3b2R/8/1q6/2N3P1/PPP2PP1/3rKB2 w - - 0 17",
    "6r1/2p1kp2/1p1p4/p4P2/2P1P1nR/1P6/P3RK2/8 w - - 29 61",
    "6k1/R6p/p1p5/7P/r1B2K2/8/8/8 b - - 2 42",
    "1Q6/p2bk3/p1p2p2/4p1p1/8/6RP/P4P2/2q3K1 w - - 2 42",
    "4Q1k1/Np3p1p/p5p1/5b2/1b1P4/r2B1K2/1q3PPP/3R4 b - - 7 30",
    "1k1r3r/ppp3pp/5p2/3pn2Q/3Nn2P/1P2P1P1/PBPq4/R2KR3 w - - 0 26",
];

/// One whole in-check node: the `CheckInfo`, generation with `generator`, and the filter. It
/// returns how many moves were legal.
fn in_check_node(
    position: &Position,
    list: &mut MoveList,
    generator: impl Fn(&Position, &CheckInfo, &mut MoveList),
) -> usize {
    let info = CheckInfo::new(position);
    generator(position, &info, list);
    list.as_slice()
        .iter()
        .filter(|&&m| is_legal(position, &info, black_box(m)))
        .count()
}

fn movegen(c: &mut Criterion) {
    let positions: Vec<Position> = POSITIONS
        .iter()
        .map(|record| fen::parse(record).expect("a valid record"))
        .collect();
    let lists: Vec<MoveList> = positions
        .iter()
        .map(|position| {
            let mut list = MoveList::new();
            generate(position, &mut list);
            list
        })
        .collect();
    let total: usize = lists.iter().map(MoveList::len).sum();

    let mut group = c.benchmark_group("movegen");
    group.throughput(Throughput::Elements(total as u64));

    let mut list = MoveList::new();
    group.bench_function("generate", |b| {
        b.iter(|| {
            for position in &positions {
                generate(black_box(position), &mut list);
                black_box(list.len());
            }
        });
    });

    group.bench_function("legal_filter", |b| {
        b.iter(|| {
            let mut legal = 0;
            for (position, list) in positions.iter().zip(&lists) {
                let info = CheckInfo::new(black_box(position));
                for &m in list.as_slice() {
                    legal += usize::from(is_legal(position, &info, black_box(m)));
                }
            }
            black_box(legal)
        });
    });

    // Each position's own moves, then the previous position's (cyclically).
    let probes: Vec<(&Position, Vec<voyager::movegen::Move>)> = positions
        .iter()
        .enumerate()
        .map(|(index, position)| {
            let previous = &lists[(index + lists.len() - 1) % lists.len()];
            let moves = lists[index]
                .as_slice()
                .iter()
                .chain(previous.as_slice())
                .copied()
                .collect();
            (position, moves)
        })
        .collect();
    let probe_count: usize = probes.iter().map(|(_, moves)| moves.len()).sum();
    group.throughput(Throughput::Elements(probe_count as u64));
    group.bench_function("is_pseudo_legal", |b| {
        b.iter(|| {
            let mut accepted = 0;
            for (position, moves) in &probes {
                for &m in moves {
                    accepted += usize::from(is_pseudo_legal(black_box(position), black_box(m)));
                }
            }
            black_box(accepted)
        });
    });

    let in_check: Vec<Position> = IN_CHECK
        .iter()
        .map(|record| fen::parse(record).expect("a valid record"))
        .collect();
    group.throughput(Throughput::Elements(in_check.len() as u64));

    group.bench_function("evasions", |b| {
        b.iter(|| {
            let mut legal = 0;
            for position in &in_check {
                legal += in_check_node(black_box(position), &mut list, evasions);
            }
            black_box(legal)
        });
    });

    group.bench_function("generate_in_check", |b| {
        b.iter(|| {
            let mut legal = 0;
            for position in &in_check {
                legal += in_check_node(black_box(position), &mut list, |p, _, l| generate(p, l));
            }
            black_box(legal)
        });
    });

    group.finish();
}

criterion_group!(benches, movegen);
criterion_main!(benches);
