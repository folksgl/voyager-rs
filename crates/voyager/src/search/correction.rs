//! Pawn correction history (D-22, S4): how far the searches below a pawn structure have found
//! the static evaluation to be off, per side to move, learned during the game and added to the
//! raw evaluation before search prunes on it.
//!
//! An entry is a weighted average of `score − raw evaluation` over the nodes that trained it,
//! in 1/[`GRAIN`] centipawns and within [`LIMIT`]. The raw evaluation, not the corrected one,
//! is the target's reference, so an entry estimates the net's error for that structure and
//! doesn't chase its own corrections. The table lives in the thread's
//! [`ThreadData`](super::ThreadData) (D-24) and lasts until `ucinewgame`, like history.

use crate::board::Position;
use crate::eval::score::clamp_eval;

/// Entries per side to move. A power of two: the pawn key's low bits pick the entry.
const SIZE: usize = 16_384;

/// The mask that keeps a pawn key's low bits.
const MASK: u64 = 16_383;

/// Fixed-point scale: an entry is in 1/256 centipawns.
const GRAIN: i32 = 256;

/// The largest correction, 64 centipawns, in entry units.
const LIMIT: i32 = 64 * GRAIN;

/// The most weight, out of 256, one update can carry. A node `depth` deep weighs `depth + 1`.
const MAX_WEIGHT: i32 = 16;

/// Pawn correction history (S4).
pub(crate) struct PawnCorrection {
    /// `side × SIZE + (pawn key & MASK)`.
    table: Box<[i32]>,
}

impl PawnCorrection {
    /// An empty table: no correction anywhere.
    pub(crate) fn new() -> Self {
        Self {
            table: vec![0; 2 * SIZE].into_boxed_slice(),
        }
    }

    /// Forgets everything. `ucinewgame` does this.
    pub(crate) fn clear(&mut self) {
        self.table.fill(0);
    }

    fn index(position: &Position) -> usize {
        let low = usize::try_from(position.pawn_key().bits() & MASK).unwrap_or(0);
        position.side_to_move().index() * SIZE + low
    }

    /// `raw`, the net's evaluation of `position`, corrected for its pawn structure, and kept
    /// inside the normal-evaluation band (D-26).
    pub(crate) fn correct(&self, position: &Position, raw: i32) -> i32 {
        clamp_eval(raw + self.table[Self::index(position)] / GRAIN)
    }

    /// A search `depth` deep below `position` returned `score`, whose raw evaluation was `raw`:
    /// moves the entry toward `score − raw`, by `depth + 1` (at most 16) parts in 256.
    pub(crate) fn update(&mut self, position: &Position, raw: i32, score: i32, depth: i32) {
        let weight = (depth + 1).clamp(1, MAX_WEIGHT);
        let target = (score - raw).saturating_mul(GRAIN).clamp(-LIMIT, LIMIT);
        let entry = &mut self.table[Self::index(position)];
        *entry = ((*entry * (256 - weight) + target * weight) / 256).clamp(-LIMIT, LIMIT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::fen;

    #[test]
    fn corrections_learn_toward_the_search_and_stay_bounded() {
        let mut table = PawnCorrection::new();
        let position = Position::startpos();
        assert_eq!(table.correct(&position, 30), 30);
        // Repeated deep searches that find the position 40 cp better than the net converge,
        // to within the centipawn the fixed-point average floors away.
        for _ in 0..200 {
            table.update(&position, 30, 70, 20);
        }
        assert!((69..=70).contains(&table.correct(&position, 30)));
        // A huge error is capped at 64 cp.
        for _ in 0..400 {
            table.update(&position, 0, 5_000, 20);
        }
        assert!((63..=64).contains(&table.correct(&position, 0)));
        // The other side to move, same pawns, learned nothing.
        let black = fen::parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b KQkq - 0 1").unwrap();
        assert_eq!(table.correct(&black, 0), 0);
        table.clear();
        assert_eq!(table.correct(&position, 0), 0);
    }

    #[test]
    fn a_shallow_update_moves_the_entry_less() {
        let position = Position::startpos();
        let mut shallow = PawnCorrection::new();
        let mut deep = PawnCorrection::new();
        shallow.update(&position, 0, 100, 0);
        deep.update(&position, 0, 100, 15);
        assert!(shallow.correct(&position, 0) < deep.correct(&position, 0));
    }
}
