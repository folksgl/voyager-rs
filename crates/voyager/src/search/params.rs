//! D-36's search-parameter registry: every margin and threshold a selectivity feature
//! introduces, declared once with its default and range, so SPSA can tune it (D-29, S7.2).
//! `OpenBench` runs the SPSA on a tune build; `tools/openbench-aws/ob tune` reads this table
//! from that build's `uci` output, so the table is the only list of what gets tuned, and a
//! run's final values come back here as the new defaults.
//!
//! One table, [`params!`], generates everything:
//! - [`Params`], the live values the search reads through one getter per parameter. Without
//!   the `tune` feature it is a zero-sized type whose getters return the defaults as
//!   constants, so a release build searches with exactly the numbers in the table and `bench`
//!   doesn't depend on how they're stored.
//! - [`REGISTRY`], the declarations `control` turns into UCI spin options. It is **empty
//!   without `tune`**, so a release build's `uci` output can't list a parameter (INVARIANT 31).
//!
//! Search parameters only: the evaluation is the embedded net, outside SPSA (D-29). Values are
//! `i32`, the search's arithmetic width (INVARIANT 24).

/// One registered parameter: its UCI name, default and inclusive range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Param {
    /// The UCI option name.
    pub(crate) name: &'static str,
    /// The value a release build always uses.
    pub(crate) default: i32,
    /// The smallest value `setoption` accepts.
    pub(crate) min: i32,
    /// The largest value `setoption` accepts.
    pub(crate) max: i32,
}

/// Declares the parameters: `getter: "UciName" = default, min..=max;`, each with its doc.
macro_rules! params {
    ($( $(#[$doc:meta])* $getter:ident : $name:literal = $default:literal, $min:literal ..= $max:literal; )*) => {
        /// The index of each parameter in [`TABLE`] and in a `tune` build's values.
        #[allow(
            non_camel_case_types,
            dead_code,
            reason = "one variant per getter, named after it; only a `tune` build indexes by them"
        )]
        #[derive(Clone, Copy)]
        #[repr(usize)]
        enum Index {
            $($getter,)*
        }

        /// How many parameters there are.
        #[cfg(any(feature = "tune", test))]
        const COUNT: usize = [$($name),*].len();

        /// Every parameter, in declaration order. A release build reads only the defaults,
        /// which the getters inline.
        #[cfg(any(feature = "tune", test))]
        const TABLE: [Param; COUNT] = [
            $(Param { name: $name, default: $default, min: $min, max: $max },)*
        ];

        /// The live parameter values. The search reads them through the getters.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) struct Params {
            /// One value per parameter, by [`Index`].
            #[cfg(feature = "tune")]
            values: [i32; COUNT],
        }

        impl Params {
            /// Every parameter at its default.
            pub(crate) const DEFAULT: Self = Self {
                #[cfg(feature = "tune")]
                values: [$($default,)*],
            };

            $(
                $(#[$doc])*
                #[cfg_attr(
                    not(feature = "tune"),
                    allow(clippy::unused_self, reason = "a release build reads the constant")
                )]
                pub(crate) const fn $getter(self) -> i32 {
                    #[cfg(feature = "tune")]
                    {
                        self.values[Index::$getter as usize]
                    }
                    #[cfg(not(feature = "tune"))]
                    {
                        $default
                    }
                }
            )*

            /// Every value, in declaration order.
            #[cfg(test)]
            const fn all(self) -> [i32; COUNT] {
                [$(self.$getter(),)*]
            }
        }
    };
}

params! {
    /// Quiescence's per-move delta-pruning margin, in centipawns (CONSTANTS, D-20). A capture
    /// is skipped when the stand-pat plus the victim's SEE value plus this still can't reach
    /// alpha.
    delta_margin: "DeltaMargin" = 263, 0..=1000;
    /// The shallowest depth null-move pruning is tried at (D-22).
    nmp_min_depth: "NmpMinDepth" = 3, 1..=8;
    /// The null move's depth reduction at depth 0: `R = base + depth / divisor` (D-22).
    nmp_base: "NmpBase" = 3, 1..=6;
    /// How many plies of depth add one ply to the null move's reduction (D-22).
    nmp_divisor: "NmpDivisor" = 3, 1..=12;
    /// The shallowest depth at which a null-move fail-high is verified by a reduced search
    /// without null moves before it cuts (D-22).
    nmp_verify_depth: "NmpVerifyDepth" = 6, 1..=32;
    /// The deepest depth reverse futility pruning is tried at (D-22).
    rfp_max_depth: "RfpMaxDepth" = 8, 1..=16;
    /// Reverse futility's margin per ply of depth, in centipawns: a node is cut when its
    /// static evaluation minus `margin × depth` still reaches beta (D-22).
    rfp_margin: "RfpMargin" = 66, 10..=400;
    /// Late move reductions' constant term, in hundredths of a ply (D-22): the table entry is
    /// `base / 100 + ln(depth) × ln(moves) / (divisor / 100)`, truncated.
    lmr_base: "LmrBase" = 67, 0..=300;
    /// Late move reductions' divisor, in hundredths (D-22): larger reduces less.
    lmr_divisor: "LmrDivisor" = 166, 100..=600;
    /// The shallowest depth at which late quiet moves are reduced (D-22).
    lmr_min_depth: "LmrMinDepth" = 3, 1..=8;
    /// How many legal moves a node searches in full before it reduces any (D-22).
    lmr_min_moves: "LmrMinMoves" = 3, 1..=16;
    /// How many plies more a late quiet move is reduced at a node expected to fail high (D-22).
    lmr_cut_node: "LmrCutNode" = 2, 0..=4;
    /// The deepest depth late move pruning is tried at (D-22).
    lmp_max_depth: "LmpMaxDepth" = 6, 1..=16;
    /// Late move pruning's constant term (D-22): a node searches `base + scale × depth² / 100`
    /// legal moves before it skips its remaining quiet moves.
    lmp_base: "LmpBase" = 5, 1..=20;
    /// Late move pruning's growth with depth, in hundredths of a move per depth squared (D-22).
    lmp_scale: "LmpScale" = 120, 25..=400;
    /// Futility pruning skips a quiet move whose estimated depth after late move reductions is
    /// below this (D-22). At 0 it never skips one by itself.
    fut_move_depth: "FutMoveDepth" = 7, 0..=16;
    /// How much of a quiet's history adds a ply to that estimate (D-22).
    fut_hist_div: "FutHistDiv" = 8192, 1024..=32768;
    /// The deepest depth futility pruning is tried at (D-22).
    fut_max_depth: "FutMaxDepth" = 6, 1..=16;
    /// Futility pruning's constant margin, in centipawns (D-22): a node's quiet moves are
    /// skipped when its static evaluation plus `base + margin × depth` still can't reach alpha.
    fut_base: "FutBase" = 99, 0..=500;
    /// Futility pruning's margin per ply of depth, in centipawns (D-22).
    fut_margin: "FutMargin" = 76, 10..=400;
    /// The shallowest depth at which a node with no table move is searched a ply shallower
    /// (D-22, internal iterative reductions).
    iir_min_depth: "IirMinDepth" = 4, 2..=16;
    /// The shallowest depth at which the table move is tested for a singular extension (D-22).
    se_min_depth: "SeMinDepth" = 6, 4..=16;
    /// How much shallower than the node the table entry may be and still be tested for a
    /// singular extension (D-22).
    se_depth_margin: "SeDepthMargin" = 3, 1..=8;
    /// The singular search's margin below the table score, in centipawns per ply of depth
    /// (D-22): the move is singular when no other reaches `score - margin × depth`.
    se_margin: "SeMargin" = 2, 0..=10;
    /// How far below the singular beta, in centipawns, the singular search must fail for the
    /// table move to be extended two plies instead of one (D-22, S6b). Non-PV nodes only.
    se_double_margin: "SeDoubleMargin" = 19, 0..=200;
    /// How many double extensions one path may take (D-22, S6b). A count, frozen in SPSA like
    /// the depth thresholds.
    se_double_limit: "SeDoubleLimit" = 6, 0..=16;
    /// The soft time limit, in percent of the base allocation `remaining / 20 + increment / 2`
    /// (D-31): no iteration starts past it.
    tm_soft_pct: "TmSoftPct" = 60, 20..=100;
    /// The hard time limit, in percent of the base allocation (D-31): the search aborts past it.
    tm_hard_pct: "TmHardPct" = 200, 100..=500;
    /// The most of the remaining time the hard limit may take, in percent (D-31).
    tm_max_pct: "TmMaxPct" = 80, 30..=95;
    /// The soft limit's scale, in percent, after an iteration that changed the best move
    /// (D-31, best-move stability).
    tm_stab_max: "TmStabMax" = 140, 50..=300;
    /// How many points the soft limit's scale drops for each further iteration the best move
    /// holds (D-31).
    tm_stab_step: "TmStabStep" = 15, 0..=50;
    /// The smallest scale, in percent, however long the best move has held (D-31).
    tm_stab_min: "TmStabMin" = 70, 20..=100;
    /// The node-fraction scale's constant, in percent (D-31): the soft limit is scaled by
    /// `(base − share) × mul`, the share being the best move's part of the root's nodes.
    tm_node_base: "TmNodeBase" = 150, 100..=250;
    /// The node-fraction scale's multiplier, in percent (D-31).
    tm_node_mul: "TmNodeMul" = 135, 50..=300;
}

/// The parameters `uci` lists and `setoption` accepts: all of them in a `tune` build, none in
/// a release build (INVARIANT 31).
#[cfg(feature = "tune")]
pub(crate) const REGISTRY: &[Param] = &TABLE;
/// The parameters `uci` lists and `setoption` accepts: all of them in a `tune` build, none in
/// a release build (INVARIANT 31).
#[cfg(not(feature = "tune"))]
pub(crate) const REGISTRY: &[Param] = &[];

impl Params {
    /// Sets the parameter at `index` in [`REGISTRY`]. The caller has checked the range.
    #[cfg(feature = "tune")]
    pub(crate) fn set(&mut self, index: usize, value: i32) {
        debug_assert!((REGISTRY[index].min..=REGISTRY[index].max).contains(&value));
        self.values[index] = value;
    }
}

impl Default for Params {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_well_formed() {
        for (i, param) in TABLE.iter().enumerate() {
            assert!(
                (param.min..=param.max).contains(&param.default),
                "{}",
                param.name
            );
            assert!(
                TABLE[..i]
                    .iter()
                    .all(|p| !p.name.eq_ignore_ascii_case(param.name)),
                "{} is declared twice",
                param.name
            );
        }
    }

    #[test]
    fn the_defaults_are_the_table_s() {
        let defaults: Vec<i32> = TABLE.iter().map(|p| p.default).collect();
        assert_eq!(Params::default().all().to_vec(), defaults);
    }

    #[test]
    fn only_a_tune_build_registers_anything() {
        assert_eq!(REGISTRY.is_empty(), !cfg!(feature = "tune"));
    }

    #[cfg(feature = "tune")]
    #[test]
    fn a_set_value_is_read_back() {
        let mut params = Params::default();
        params.set(Index::delta_margin as usize, 321);
        assert_eq!(params.delta_margin(), 321);
        assert_ne!(params, Params::default());
    }
}
