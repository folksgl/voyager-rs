//! Correction history (D-22, S4): how far the searches below a kind of position have found the
//! static evaluation to be off, learned during the game and added to the raw evaluation before
//! search prunes on it.
//!
//! There are three tables, each per side to move: one by pawn structure, and one by where each
//! colour's other pieces stand. An entry is a weighted average of `score − raw evaluation` over
//! the nodes that trained it, in 1/[`GRAIN`] centipawns and within [`LIMIT`]. The raw evaluation,
//! not the corrected one, is the target's reference, so an entry estimates the net's error and
//! doesn't chase its own corrections. All three estimate the same error, so the correction is
//! their weighted sum, not their sum. The tables live in the thread's
//! [`ThreadData`](super::ThreadData) (D-24) and last until `ucinewgame`, like history.

use super::Params;
use crate::board::{Color, Position};
use crate::eval::score::clamp_eval;

/// Entries per side to move. A power of two: a key's low bits pick the entry.
const SIZE: usize = 16_384;

/// The mask that keeps a key's low bits.
const MASK: u64 = 16_383;

/// Fixed-point scale: an entry is in 1/256 centipawns.
const GRAIN: i32 = 256;

/// The largest entry, 64 centipawns, in entry units.
const LIMIT: i32 = 64 * GRAIN;

/// The most weight, out of 256, one update can carry. A node `depth` deep weighs `depth + 1`.
const MAX_WEIGHT: i32 = 16;

/// The table weight that adds an entry in full.
const FULL: i32 = 128;

/// One correction table.
struct Table {
    /// `side × SIZE + (key & MASK)`.
    entries: Box<[i16]>,
}

impl Table {
    fn new() -> Self {
        Self {
            entries: vec![0; 2 * SIZE].into_boxed_slice(),
        }
    }

    fn index(side: Color, key: u64) -> usize {
        side.index() * SIZE + usize::try_from(key & MASK).unwrap_or(0)
    }

    fn get(&self, side: Color, key: u64) -> i32 {
        i32::from(self.entries[Self::index(side, key)])
    }

    /// Moves the entry toward `target` by `weight` parts in 256.
    fn update(&mut self, side: Color, key: u64, target: i32, weight: i32) {
        let entry = &mut self.entries[Self::index(side, key)];
        let moved = (i32::from(*entry) * (256 - weight) + target * weight) / 256;
        *entry = i16::try_from(moved.clamp(-LIMIT, LIMIT)).unwrap_or(0);
    }
}

/// Correction history (S4).
pub(crate) struct CorrectionHistory {
    /// By the pawn key.
    pawn: Table,
    /// By each colour's non-pawn key.
    non_pawn: [Table; 2],
}

impl CorrectionHistory {
    /// Empty tables: no correction anywhere.
    pub(crate) fn new() -> Self {
        Self {
            pawn: Table::new(),
            non_pawn: [Table::new(), Table::new()],
        }
    }

    /// Forgets everything. `ucinewgame` does this.
    pub(crate) fn clear(&mut self) {
        self.pawn.entries.fill(0);
        for table in &mut self.non_pawn {
            table.entries.fill(0);
        }
    }

    /// `raw`, the net's evaluation of `position`, corrected by the tables, and kept inside the
    /// normal-evaluation band (D-26). `non_pawn` is whether the non-pawn tables count.
    pub(crate) fn correct(
        &self,
        position: &Position,
        raw: i32,
        params: Params,
        non_pawn: bool,
    ) -> i32 {
        let side = position.side_to_move();
        let mut sum = self.pawn.get(side, position.pawn_key().bits()) * params.corr_pawn();
        if non_pawn {
            let [white, black] = position.non_pawn_keys();
            let pieces =
                self.non_pawn[0].get(side, white.bits()) + self.non_pawn[1].get(side, black.bits());
            sum += pieces * params.corr_non_pawn();
        }
        clamp_eval(raw + sum / (GRAIN * FULL))
    }

    /// A search `depth` deep below `position` returned `score`, whose raw evaluation was `raw`:
    /// moves each table's entry toward `score − raw`, by `depth + 1` (at most 16) parts in 256.
    pub(crate) fn update(&mut self, position: &Position, raw: i32, score: i32, depth: i32) {
        let side = position.side_to_move();
        let weight = (depth + 1).clamp(1, MAX_WEIGHT);
        let target = (score - raw).saturating_mul(GRAIN).clamp(-LIMIT, LIMIT);
        self.pawn
            .update(side, position.pawn_key().bits(), target, weight);
        for (table, key) in self.non_pawn.iter_mut().zip(position.non_pawn_keys()) {
            table.update(side, key.bits(), target, weight);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::fen;

    /// The pawn table's entry for `position`, in centipawns.
    fn pawn_entry(table: &CorrectionHistory, position: &Position) -> i32 {
        let key = position.pawn_key().bits();
        table.pawn.get(position.side_to_move(), key) / GRAIN
    }

    #[test]
    fn entries_learn_toward_the_search_and_stay_bounded() {
        let mut table = CorrectionHistory::new();
        let position = Position::startpos();
        assert_eq!(pawn_entry(&table, &position), 0);
        // Repeated deep searches that find the position 40 cp better than the net converge,
        // to within the centipawn the fixed-point average floors away.
        for _ in 0..200 {
            table.update(&position, 30, 70, 20);
        }
        assert!((39..=40).contains(&pawn_entry(&table, &position)));
        // A huge error is capped at 64 cp.
        for _ in 0..400 {
            table.update(&position, 0, 5_000, 20);
        }
        assert!((63..=64).contains(&pawn_entry(&table, &position)));
        // The other side to move, same pieces, learned nothing.
        let black = fen::parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b KQkq - 0 1").unwrap();
        assert_eq!(pawn_entry(&table, &black), 0);
        table.clear();
        assert_eq!(pawn_entry(&table, &position), 0);
    }

    #[test]
    fn a_shallow_update_moves_the_entry_less() {
        let position = Position::startpos();
        let mut shallow = CorrectionHistory::new();
        let mut deep = CorrectionHistory::new();
        shallow.update(&position, 0, 100, 0);
        deep.update(&position, 0, 100, 15);
        assert!(pawn_entry(&shallow, &position) < pawn_entry(&deep, &position));
    }

    #[test]
    fn each_table_corrects_the_positions_that_share_its_key() {
        let params = Params::default();
        let mut table = CorrectionHistory::new();
        for _ in 0..400 {
            table.update(&Position::startpos(), 0, 5_000, 20);
        }
        let entry = table
            .pawn
            .get(Color::White, Position::startpos().pawn_key().bits());
        let weighted = |weight: i32| entry * weight / (GRAIN * FULL);
        let (pawn, pieces) = (params.corr_pawn(), params.corr_non_pawn());
        // (position, the weights of the tables that share a key with the start position)
        let cases = [
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
                pawn + 2 * pieces,
            ),
            // White's knight moved: the pawns and Black's pieces are the same.
            (
                "rnbqkbnr/pppppppp/8/8/8/5N2/PPPPPPPP/RNBQKB1R w KQkq - 0 1",
                pawn + pieces,
            ),
            // A white pawn moved: both sides' pieces are the same.
            (
                "rnbqkbnr/pppppppp/8/8/8/4P3/PPPP1PPP/RNBQKBNR w KQkq - 0 1",
                2 * pieces,
            ),
        ];
        for (fen, weight) in cases {
            let position = fen::parse(fen).unwrap();
            assert_eq!(
                table.correct(&position, 0, params, true),
                weighted(weight),
                "{fen}"
            );
        }
        // With the non-pawn tables off, only the pawns count.
        let start = Position::startpos();
        assert_eq!(table.correct(&start, 0, params, false), weighted(pawn));
    }
}
