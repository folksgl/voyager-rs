//! Make/unmake throughput: the cost of one ply of the recursion, without the generator.
//!
//! S1.10's perft NPS is the number that matters, and this one exists so that when NPS moves,
//! it can be said whether make/unmake moved with it. Baseline only — there is no target here,
//! and D-44 does not govern until `bench` exists at S4.10.
//!
//! Two workloads, because they answer different questions:
//!
//! - `game_replay` is the realistic one — a real game replayed forward and unwound, with the
//!   move mix and the board occupancy a search actually sees.
//! - `move_types` is the diagnostic one — every one of the sixteen move shapes make/unmake can
//!   be handed, each from a position where it is available, so a regression in (say) the
//!   en-passant path shows up as itself rather than as 3% of the game replay.
//!
//! Both are measured in **make/unmake pairs per second**, and both run in the bench profile
//! with `debug_assertions` off, so `Position::assert_consistent` is compiled out. The debug
//! figure is recorded separately in `docs/benchmarks.md`, because S1.10's authoritative perft
//! mode runs with it on and needs to know what it costs.

// `criterion_group!` expands to an undocumented function, and the workspace warns
// on missing docs.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use voyager::board::{Position, Square};
use voyager::movegen::{Move, MoveFlag, Undo, make_move, unmake_move};
use voyager::notation::fen;

/// Morphy — Duke of Brunswick and Count Isouard, Paris 1858, all 33 plies.
///
/// A real game rather than a synthetic line, and a short one: 1.e4 through 17.Rd8#. It carries
/// double pushes, eleven captures and a queen-side castling, and the position it ends in is
/// famous enough to be checked against by eye — which is why [`FINAL_POSITION`] is a
/// meaningful assertion rather than a value copied out of this program's own output.
///
/// **This is a deviation from the plan's "fixed 40-move game", taken deliberately.** Eighty
/// plies of a game nobody can check is worth less than thirty-three of one anybody can, and
/// the bench iterates in a loop either way.
#[rustfmt::skip]
const OPERA_GAME: &[(Square, Square, MoveFlag)] = {
    use MoveFlag::{Capture as C, DoublePawnPush as D, QueenCastle as QC, Quiet as Q};
    &[
        (Square::E2, Square::E4, D),  (Square::E7, Square::E5, D),
        (Square::G1, Square::F3, Q),  (Square::D7, Square::D6, Q),
        (Square::D2, Square::D4, D),  (Square::C8, Square::G4, Q),
        (Square::D4, Square::E5, C),  (Square::G4, Square::F3, C),
        (Square::D1, Square::F3, C),  (Square::D6, Square::E5, C),
        (Square::F1, Square::C4, Q),  (Square::G8, Square::F6, Q),
        (Square::F3, Square::B3, Q),  (Square::D8, Square::E7, Q),
        (Square::B1, Square::C3, Q),  (Square::C7, Square::C6, Q),
        (Square::C1, Square::G5, Q),  (Square::B7, Square::B5, D),
        (Square::C3, Square::B5, C),  (Square::C6, Square::B5, C),
        (Square::C4, Square::B5, C),  (Square::B8, Square::D7, Q),
        (Square::E1, Square::C1, QC), (Square::A8, Square::D8, Q),
        (Square::D1, Square::D7, C),  (Square::D8, Square::D7, C),
        (Square::H1, Square::D1, Q),  (Square::E7, Square::E6, Q),
        (Square::B5, Square::D7, C),  (Square::F6, Square::D7, C),
        (Square::B3, Square::B8, Q),  (Square::D7, Square::B8, C),
        (Square::D1, Square::D8, Q),
    ]
};

/// The mate position after 17.Rd8#.
const FINAL_POSITION: &str = "1n1Rkb1r/p4ppp/4q3/4p1B1/4P3/8/PPP2PPP/2K5 b k - 1 17";

/// Kiwipete, which offers a capture, a double push and both castlings at once.
const KIWIPETE: &str = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";
/// The same board with Black to move.
const KIWIPETE_BLACK: &str = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R b KQkq - 0 1";
/// White to move with a live en-passant capture on f6.
const EN_PASSANT: &str = "rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3";
/// A pawn one square from promoting.
const PROMOTION: &str = "4k3/P7/8/8/8/8/8/4K3 w - - 0 1";
/// The same, with a knight on b8 to promote into.
const PROMOTION_CAPTURE: &str = "1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1";

/// Every move shape, each from a position where it is available.
#[rustfmt::skip]
const MOVE_TYPES: &[(&str, Square, Square, MoveFlag)] = {
    use MoveFlag as F;
    &[
        (KIWIPETE,          Square::A2, Square::A3, F::Quiet),
        (KIWIPETE,          Square::E5, Square::G6, F::Capture),
        (KIWIPETE,          Square::A2, Square::A4, F::DoublePawnPush),
        (KIWIPETE,          Square::E1, Square::G1, F::KingCastle),
        (KIWIPETE,          Square::E1, Square::C1, F::QueenCastle),
        (KIWIPETE_BLACK,    Square::E8, Square::G8, F::KingCastle),
        (KIWIPETE_BLACK,    Square::E8, Square::C8, F::QueenCastle),
        (EN_PASSANT,        Square::E5, Square::F6, F::EnPassant),
        (PROMOTION,         Square::A7, Square::A8, F::KnightPromotion),
        (PROMOTION,         Square::A7, Square::A8, F::BishopPromotion),
        (PROMOTION,         Square::A7, Square::A8, F::RookPromotion),
        (PROMOTION,         Square::A7, Square::A8, F::QueenPromotion),
        (PROMOTION_CAPTURE, Square::A7, Square::B8, F::KnightPromotionCapture),
        (PROMOTION_CAPTURE, Square::A7, Square::B8, F::BishopPromotionCapture),
        (PROMOTION_CAPTURE, Square::A7, Square::B8, F::RookPromotionCapture),
        (PROMOTION_CAPTURE, Square::A7, Square::B8, F::QueenPromotionCapture),
    ]
};

fn game() -> Vec<Move> {
    OPERA_GAME
        .iter()
        .map(|&(from, to, flag)| Move::new(from, to, flag))
        .collect()
}

/// Replays the game and unwinds it, leaving `position` exactly as it was found.
fn replay(position: &mut Position, moves: &[Move], undos: &mut Vec<Undo>) {
    undos.clear();
    for &m in moves {
        undos.push(make_move(position, black_box(m)));
    }
    for (&m, undo) in moves.iter().zip(undos.drain(..)).rev() {
        unmake_move(position, black_box(m), undo);
    }
}

fn make_unmake(c: &mut Criterion) {
    let moves = game();
    let mut undos = Vec::with_capacity(moves.len());

    // Outside the timed loop: prove the table is the game it claims to be, and that the whole
    // sequence inverts. A mis-encoded ply then fails loudly instead of skewing the number.
    let mut position = Position::startpos();
    for &m in &moves {
        undos.push(make_move(&mut position, m));
    }
    assert_eq!(
        fen::serialize(&position),
        FINAL_POSITION,
        "the move table does not reach the game's final position"
    );
    for (&m, undo) in moves.iter().zip(undos.drain(..)).rev() {
        unmake_move(&mut position, m, undo);
    }
    assert_eq!(position, Position::startpos(), "the replay did not invert");

    let mut group = c.benchmark_group("make_unmake");

    group.throughput(Throughput::Elements(moves.len() as u64));
    group.bench_function("game_replay", |b| {
        b.iter(|| replay(&mut position, &moves, &mut undos));
    });

    let mut cases: Vec<(Position, Move)> = MOVE_TYPES
        .iter()
        .map(|&(record, from, to, flag)| {
            (
                fen::parse(record).expect("a valid record"),
                Move::new(from, to, flag),
            )
        })
        .collect();

    group.throughput(Throughput::Elements(cases.len() as u64));
    group.bench_function("move_types", |b| {
        b.iter(|| {
            for (position, m) in &mut cases {
                let undo = make_move(position, black_box(*m));
                unmake_move(position, black_box(*m), undo);
            }
        });
    });

    group.finish();
}

criterion_group!(benches, make_unmake);
criterion_main!(benches);
