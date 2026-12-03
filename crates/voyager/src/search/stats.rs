//! Search statistics: where `bench`'s nodes go (D-39's `stats` build, INVARIANT 40).
//!
//! The search reports two things here:
//! - **events**, each counted once per occurrence: a table cutoff, a null move tried, a quiet
//!   dropped, a beta cutoff at the n-th move;
//! - **contexts**, the reasons a subtree is searched: a null move, a verification, a singular
//!   search, a re-search, a losing capture, a late root move, an aspiration re-search.
//!
//! Each node, counted where the search counts it (INVARIANT 10), is attributed to the innermost
//! context it was searched under, interior or quiescence, so the attributions add up to the node
//! count. Each context also records its inclusive subtree size, by the depth of the node that
//! entered it, whether that node was a PV node, and whether the context did what it was for.
//! Inclusive sizes overlap where contexts nest: each is an upper bound on what removing that
//! context could save, which is what sizing a patch needs.
//!
//! The counters are **write-only**. Nothing in the search reads them, so a `stats` build
//! searches exactly the release build's tree, and its `bench` prints the same `Nodes searched`.
//! CI checks it. In a build without the feature, [`Stats`] is a zero-sized type whose methods do
//! nothing, and rustc removes every call: the release engine is unchanged.

/// Declares a fieldless enum with its variant count and, in a `stats` build, its variant names.
macro_rules! named {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident,)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum $name {
            $($(#[$vmeta])* $variant,)*
        }

        #[cfg(feature = "stats")]
        impl $name {
            /// Every variant, in declaration order.
            pub(crate) const ALL: &[Self] = &[$(Self::$variant,)*];
            /// How many variants there are.
            const COUNT: usize = Self::ALL.len();

            /// The variant's name, as the report prints it.
            const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => stringify!($variant),)*
                }
            }
        }
    };
}

named! {
    /// Something the search does, counted each time it happens.
    Event {
        /// An interior node got past the horizon check.
        InteriorEntered,
        /// An interior node's table probe found an entry.
        TtHit,
        /// The entry cut the node.
        TtCut,
        /// The entry's move passed `is_pseudo_legal`.
        TtMove,
        /// The static evaluation came from the table.
        EvalFromTt,
        /// The static evaluation was computed.
        EvalComputed,
        /// The node's static evaluation beat the same side's last one (D-22).
        Improving,
        /// It didn't, or there was none to compare with.
        NotImproving,
        /// Reverse futility cut the node.
        RfpCut,
        /// A null move was searched.
        NmpTried,
        /// It failed high.
        NmpFailHigh,
        /// The fail-high was deep enough to need a verification search.
        NmpVerified,
        /// The null move cut the node, verified or not.
        NmpCut,
        /// A singular search ran.
        SeTested,
        /// It extended the table move by a ply.
        SeExtended,
        /// It extended the table move by two plies.
        SeDoubleExtended,
        /// It cut the node (multicut).
        MulticutCut,
        /// Internal iterative reduction took a ply off the node.
        IirReduced,
        /// The table move was searched before anything was generated. When it cuts, nothing
        /// is: [`Event::CutByTtMove`] counts those.
        TtMoveFirst,
        /// Evasions were generated, in check.
        EvasionsGenerated,
        /// D-14's first stage: the tacticals, out of check.
        TacticalsGenerated,
        /// D-14's second stage: the picker reached the quiets.
        QuietsGenerated,
        /// A node dropped its remaining quiets as futile.
        FutilityDrop,
        /// A node dropped its remaining quiets to late move pruning.
        LmpDrop,
        /// One generated quiet dropped by either. Quiets never generated aren't counted.
        QuietDropped,
        /// A picked move failed `is_legal`.
        Illegal,
        /// A move was searched at an interior node.
        MoveSearched,
        /// A later move's scout was reduced.
        LmrReduced,
        /// A move cut the node.
        BetaCut,
        /// The first move searched cut.
        CutAt1,
        /// The second did.
        CutAt2,
        /// The third or fourth did.
        CutAt3To4,
        /// A later one did.
        CutAt5Plus,
        /// The cutting move was the table move.
        CutByTtMove,
        /// A PV node failed high.
        PvFailHigh,
        /// A PV node failed low.
        PvFailLow,
        /// A PV node ended inside its window.
        PvExact,
        /// An expected cut node failed high, as expected.
        CutNodeFailHigh,
        /// An expected cut node failed low.
        CutNodeFailLow,
        /// An expected all node failed high.
        AllNodeFailHigh,
        /// An expected all node failed low, as expected.
        AllNodeFailLow,
        /// A quiescence node got past the abort check.
        QEntered,
        /// Its table probe found an entry.
        QTtHit,
        /// The entry cut the node.
        QTtCut,
        /// The stand-pat was computed.
        QEvalComputed,
        /// The stand-pat cut the node.
        QStandPatCut,
        /// A capture was skipped by delta pruning.
        QDeltaSkipped,
        /// A capture was skipped for SEE < 0.
        QSeeSkipped,
        /// A move was searched in quiescence.
        QMoveSearched,
        /// It cut the node.
        QBetaCut,
    }
}

named! {
    /// Why a subtree is searched. [`Context::Main`] is everything outside the others.
    Context {
        /// The ordinary search. As a subtree, the root's first pass of each iteration.
        Main,
        /// An aspiration re-search: every root pass of an iteration after its first.
        Aspiration,
        /// A root move after the first.
        LateRoot,
        /// A reduced scout that beat alpha, searched again at full depth.
        LmrResearch,
        /// A scout that landed inside a PV node's window, searched again with the full window.
        PvsResearch,
        /// The reduced search after a null move.
        NullMove,
        /// A null move's verification search.
        Verification,
        /// A singular search.
        Singular,
        /// A move the picker took from the losing-tactical band (SEE < 0).
        LosingCapture,
    }
}

#[cfg(feature = "stats")]
pub use counting::Stats;
#[cfg(not(feature = "stats"))]
pub(crate) use silent::Stats;

/// The real counters, in a `stats` build.
#[cfg(feature = "stats")]
mod counting {
    use std::fmt;

    use super::{Context, Event};

    /// Depth buckets for the subtree sizes: 1 to 15, then 16 and deeper.
    const DEPTH_BUCKETS: usize = 16;

    /// How many times a context was entered, and the nodes searched under it.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    struct Subtree {
        entries: u64,
        nodes: u64,
    }

    /// Subtree sizes by depth bucket, then by PV, then by whether the context succeeded.
    type Subtrees = [[[Subtree; 2]; 2]; DEPTH_BUCKETS];

    /// One search's statistics, or, in [`crate::bench::Summary`], every position's summed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Stats {
        events: [u64; Event::COUNT],
        /// Nodes by innermost context: interior, then quiescence.
        nodes: [[u64; 2]; Context::COUNT],
        subtrees: [Subtrees; Context::COUNT],
        /// The innermost context entered and not yet left.
        current: Context,
    }

    /// A context entered by [`Stats::enter`], to hand back to [`Stats::leave`].
    #[derive(Debug, Clone, Copy)]
    pub(crate) struct Scope {
        context: Context,
        outer: Context,
        bucket: usize,
        pv: bool,
        start: u64,
    }

    impl Stats {
        /// No counts yet.
        pub(crate) fn new() -> Self {
            Self {
                events: [0; Event::COUNT],
                nodes: [[0; 2]; Context::COUNT],
                subtrees: [[[[Subtree::default(); 2]; 2]; DEPTH_BUCKETS]; Context::COUNT],
                current: Context::Main,
            }
        }

        /// Forgets every count, at a new search.
        pub(crate) fn clear(&mut self) {
            *self = Self::new();
        }

        /// Counts one `event`.
        pub(crate) fn count(&mut self, event: Event) {
            self.events[event as usize] += 1;
        }

        /// Counts `n` of `event` at once.
        pub(crate) fn add(&mut self, event: Event, n: usize) {
            self.events[event as usize] += u64::try_from(n).unwrap_or(u64::MAX);
        }

        /// Attributes one node to the innermost context, as an interior or quiescence node.
        pub(crate) fn node(&mut self, quiescence: bool) {
            self.nodes[self.current as usize][usize::from(quiescence)] += 1;
        }

        /// Enters `context` at a node `depth` deep, a PV node or not, with `nodes` searched so
        /// far.
        #[must_use]
        pub(crate) fn enter(
            &mut self,
            context: Context,
            depth: i32,
            pv: bool,
            nodes: u64,
        ) -> Scope {
            let outer = std::mem::replace(&mut self.current, context);
            Scope {
                context,
                outer,
                bucket: usize::try_from(depth.clamp(1, 16) - 1).unwrap_or(0),
                pv,
                start: nodes,
            }
        }

        /// Leaves `scope`'s context with `nodes` searched so far, recording its subtree and
        /// whether it `succeeded`, and goes back to the context outside it.
        pub(crate) fn leave(&mut self, scope: Scope, nodes: u64, succeeded: bool) {
            let subtree = &mut self.subtrees[scope.context as usize][scope.bucket]
                [usize::from(scope.pv)][usize::from(succeeded)];
            subtree.entries += 1;
            subtree.nodes += nodes - scope.start;
            self.current = scope.outer;
        }

        /// Adds `other`'s counts to these.
        pub(crate) fn merge(&mut self, other: &Self) {
            for (sum, add) in self.events.iter_mut().zip(other.events) {
                *sum += add;
            }
            for (sum, add) in self
                .nodes
                .iter_mut()
                .flatten()
                .zip(other.nodes.iter().flatten())
            {
                *sum += add;
            }
            let theirs = other.subtrees.iter().flatten().flatten().flatten();
            for (sum, add) in self
                .subtrees
                .iter_mut()
                .flatten()
                .flatten()
                .flatten()
                .zip(theirs)
            {
                sum.entries += add.entries;
                sum.nodes += add.nodes;
            }
        }

        /// The nodes attributed to `context`: interior, then quiescence.
        pub(crate) const fn nodes_in(&self, context: Context) -> [u64; 2] {
            self.nodes[context as usize]
        }

        /// The nodes attributed to every context together: the search's node count.
        #[cfg(test)]
        pub(crate) fn attributed(&self) -> u64 {
            self.nodes.iter().flatten().sum()
        }

        /// `context`'s subtrees summed over depth, PV and outcome: entries, then nodes.
        #[cfg(test)]
        pub(crate) fn subtree(&self, context: Context) -> (u64, u64) {
            let all = self.subtrees[context as usize].iter().flatten().flatten();
            all.fold((0, 0), |(e, n), s| (e + s.entries, n + s.nodes))
        }

        /// How many times `event` happened.
        pub(crate) const fn events(&self, event: Event) -> u64 {
            self.events[event as usize]
        }
    }

    impl Default for Stats {
        fn default() -> Self {
            Self::new()
        }
    }

    /// Tab-separated sections, each under a `# stats:` header line, for
    /// `tools/selectivity/compare.py --stats` to read. Zero rows of the subtree table are left
    /// out.
    impl fmt::Display for Stats {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            writeln!(f, "# stats: events\nevent\tcount")?;
            for &event in Event::ALL {
                writeln!(f, "{}\t{}", event.name(), self.events(event))?;
            }
            writeln!(
                f,
                "# stats: nodes by innermost context\ncontext\tinterior\tquiescence"
            )?;
            for &context in Context::ALL {
                let [interior, quiescence] = self.nodes_in(context);
                writeln!(f, "{}\t{interior}\t{quiescence}", context.name())?;
            }
            writeln!(
                f,
                "# stats: subtrees\ncontext\tdepth\tpv\tsucceeded\tentries\tnodes"
            )?;
            for &context in Context::ALL {
                for (bucket, by_pv) in self.subtrees[context as usize].iter().enumerate() {
                    let depth = if bucket + 1 == DEPTH_BUCKETS {
                        format!("{}+", bucket + 1)
                    } else {
                        (bucket + 1).to_string()
                    };
                    for (pv, by_outcome) in by_pv.iter().enumerate() {
                        for (succeeded, s) in by_outcome.iter().enumerate() {
                            if s.entries > 0 {
                                writeln!(
                                    f,
                                    "{}\t{depth}\t{pv}\t{succeeded}\t{}\t{}",
                                    context.name(),
                                    s.entries,
                                    s.nodes
                                )?;
                            }
                        }
                    }
                }
            }
            Ok(())
        }
    }
}

/// The release build's stand-in: zero-sized, and every method does nothing.
#[cfg(not(feature = "stats"))]
mod silent {
    use super::{Context, Event};

    /// No statistics: a build without the `stats` feature.
    #[derive(Debug, Clone, Copy, Default)]
    pub(crate) struct Stats;

    /// Nothing to hand back.
    #[derive(Debug, Clone, Copy)]
    pub(crate) struct Scope;

    #[allow(
        clippy::unused_self,
        reason = "the same calls as the `stats` build's counters, which use `self`"
    )]
    impl Stats {
        /// No counts.
        pub(crate) const fn new() -> Self {
            Self
        }

        /// Nothing to forget.
        pub(crate) const fn clear(&mut self) {}

        /// Counts nothing.
        pub(crate) const fn count(&mut self, _: Event) {}

        /// Counts nothing.
        pub(crate) const fn add(&mut self, _: Event, _: usize) {}

        /// Attributes nothing.
        pub(crate) const fn node(&mut self, _: bool) {}

        /// Enters nothing.
        #[must_use]
        pub(crate) const fn enter(&mut self, _: Context, _: i32, _: bool, _: u64) -> Scope {
            Scope
        }

        /// Records nothing.
        pub(crate) const fn leave(&mut self, _: Scope, _: u64, _: bool) {}
    }
}
