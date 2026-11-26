//! Perft: count the leaf nodes of the legal move tree (D-40).
//!
//! This is the bulk-free reference recursion over [`generate`], [`is_legal`] and
//! make/unmake. It is correct for any generator. While generation is a stub (S1.8) it returns
//! 1 at depth 0 and 0 at every other depth.
//!
//! Still to come with S1.10:
//! - the bulk-counting fast path
//! - the authoritative mode on the `RayWalk` backend
//! - the `examples/perft.rs` CLI

use super::{Move, MoveList, generate, is_legal, make_move, unmake_move};
use crate::board::Position;

/// The number of leaf nodes `depth` plies below `position`.
///
/// `position` is restored before returning.
pub fn perft(position: &mut Position, depth: u8) -> u64 {
    if depth == 0 {
        return 1;
    }
    let mut list = MoveList::new();
    generate(position, &mut list);
    let mut nodes = 0;
    for &m in list.as_slice() {
        if !is_legal(position, m) {
            continue;
        }
        let undo = make_move(position, m);
        nodes += perft(position, depth - 1);
        unmake_move(position, m, undo);
    }
    nodes
}

/// Perft with divide: calls `report` with each legal root move and the leaf count beneath it,
/// then returns the total.
///
/// At depth 0 there are no root moves to divide, so this reports nothing and returns 1.
pub fn divide(position: &mut Position, depth: u8, mut report: impl FnMut(Move, u64)) -> u64 {
    if depth == 0 {
        return 1;
    }
    let mut list = MoveList::new();
    generate(position, &mut list);
    let mut total = 0;
    for &m in list.as_slice() {
        if !is_legal(position, m) {
            continue;
        }
        let undo = make_move(position, m);
        let nodes = perft(position, depth - 1);
        unmake_move(position, m, undo);
        report(m, nodes);
        total += nodes;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_zero_is_one_node() {
        let mut position = Position::startpos();
        assert_eq!(perft(&mut position, 0), 1);
        assert_eq!(divide(&mut position, 0, |_, _| panic!("no root moves")), 1);
    }

    #[test]
    fn the_stub_generator_yields_an_empty_tree() {
        // STUB(S1.8): replace with the standard suite (startpos 20 / 400 / 8902 / ...).
        let mut position = Position::startpos();
        assert_eq!(perft(&mut position, 3), 0);
        let mut reported = 0;
        assert_eq!(divide(&mut position, 2, |_, _| reported += 1), 0);
        assert_eq!(reported, 0);
        assert_eq!(position, Position::startpos());
    }
}
