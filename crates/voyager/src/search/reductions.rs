//! Late move reductions' table (D-22): how many plies a late quiet move loses, by the node's
//! depth and the move's place among the legal moves searched there.
//!
//! An entry is `LmrBase / 100 + ln(depth) × ln(moves) / (LmrDivisor / 100)` plies, kept in
//! [`PLY`]ths of a ply (S7a2) and built once per search from the live [`Params`], so a `tune`
//! build's `setoption` reaches it. The search adjusts the fine entry, then truncates to whole
//! plies and clamps. `f64::ln` is the only float in the search. Its results
//! are pinned by a test, so a platform whose `ln` moved an entry fails CI before it moves
//! `bench`.

use super::Params;

/// Rows and columns: depths and move numbers from 63 up share the last one.
const SIZE: usize = 64;

/// One ply, in the table's units: entries are kept in 1/1024 ply, so that adjustments smaller
/// than a ply add up before the reduction is truncated (S7a2).
pub(crate) const PLY: i32 = 1_024;

/// The reduction for every depth and move number below [`SIZE`]. Row 0 and column 0 are
/// unused and hold zero.
pub(crate) struct Reductions {
    /// `table[depth][moves]`, in [`PLY`]ths of a ply.
    table: [[u16; SIZE]; SIZE],
}

impl Reductions {
    /// The table `params` describes.
    pub(crate) fn new(params: Params) -> Self {
        let base = f64::from(params.lmr_base()) / 100.0;
        let divisor = f64::from(params.lmr_divisor()) / 100.0;
        let mut table = [[0; SIZE]; SIZE];
        for (depth, row) in (0_u32..).zip(table.iter_mut()).skip(1) {
            for (moves, entry) in (0_u32..).zip(row.iter_mut()).skip(1) {
                let reduction = base + f64::from(depth).ln() * f64::from(moves).ln() / divisor;
                *entry = truncate(reduction * f64::from(PLY));
            }
        }
        Self { table }
    }

    /// The reduction for the `moves`-th legal move (counting from 1) at a node `depth` deep, in
    /// whole plies, truncated.
    #[cfg(test)]
    pub(crate) fn get(&self, depth: i32, moves: usize) -> i32 {
        self.fine(depth, moves) / PLY
    }

    /// The same reduction in [`PLY`]ths of a ply.
    pub(crate) fn fine(&self, depth: i32, moves: usize) -> i32 {
        let depth = usize::try_from(depth).unwrap_or(0).min(SIZE - 1);
        i32::from(self.table[depth][moves.min(SIZE - 1)])
    }
}

/// `reduction` truncated toward zero, within `u16`'s range.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to u16's range first, and truncation toward zero is the rounding wanted"
)]
fn truncate(reduction: f64) -> u16 {
    reduction.clamp(0.0, f64::from(u16::MAX)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Reductions {
        Reductions::new(Params::default())
    }

    #[test]
    fn the_first_move_and_depth_one_are_never_reduced() {
        let table = table();
        for n in 1..SIZE {
            let depth = i32::try_from(n).unwrap();
            assert_eq!(table.get(depth, 1), 0, "depth {depth}");
            assert_eq!(table.get(1, n), 0, "move {n}");
        }
    }

    #[test]
    fn reductions_never_shrink_with_depth_or_move_number() {
        let table = table();
        for depth in 1..i32::try_from(SIZE).unwrap() {
            for moves in 1..SIZE {
                let r = table.get(depth, moves);
                assert!(table.get(depth + 1, moves) >= r, "({depth}, {moves})");
                assert!(table.get(depth, moves + 1) >= r, "({depth}, {moves})");
            }
        }
    }

    #[test]
    fn the_default_table_is_pinned() {
        // Computed once, from the defaults: LmrBase 67, LmrDivisor 166 (S7.2's SPSA). A change here means
        // the defaults changed or `ln` did, and either one moves `bench`.
        let table = table();
        let cases = [
            (3, 4, 1),
            (6, 10, 3),
            (10, 20, 4),
            (20, 30, 6),
            (63, 63, 11),
        ];
        for (depth, moves, expected) in cases {
            assert_eq!(table.get(depth, moves), expected, "({depth}, {moves})");
        }
        // Past the last row and column, the last entry.
        assert_eq!(table.get(200, 200), 11);
        let sum: i32 = table
            .table
            .iter()
            .flatten()
            .map(|&r| i32::from(r) / PLY)
            .sum();
        assert_eq!(sum, PINNED_SUM);
        let fine: i32 = table.table.iter().flatten().map(|&r| i32::from(r)).sum();
        assert_eq!(fine, PINNED_FINE_SUM);
    }

    /// The default table's sum in whole plies, computed with the same formula and `ln`. The
    /// same as before the table kept fractions (S7a2): truncating `1024 × r` and then dividing
    /// by 1024 truncates `r`.
    const PINNED_SUM: i32 = 24_998;

    /// The default table's sum in 1/1024 ply.
    const PINNED_FINE_SUM: i32 = 27_645_483;

    #[cfg(feature = "tune")]
    #[test]
    fn the_table_follows_the_parameters() {
        let index = |name: &str| {
            crate::search::REGISTRY
                .iter()
                .position(|p| p.name == name)
                .unwrap()
        };
        let mut params = Params::default();
        params.set(index("LmrDivisor"), 100);
        params.set(index("LmrBase"), 150);
        let tuned = Reductions::new(params);
        assert_eq!(tuned.get(1, 1), 1);
        assert!(tuned.get(10, 20) > table().get(10, 20));
    }
}
