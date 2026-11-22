//! The run counters (profiling.md "Concepts"): what a counting or full recorder counts of a machine's run, by
//! [`Counter`], and their values, [`RunCounts`].

use std::ops::Index;

use crate::key::{Aggregate, Component, Root, StackKey, Values};

/// One run counter.
///
/// [`Counter::ALL`] lists them in the order of the `SIM-STATS` line (the 12 run counters first), then the engine
/// cache's, the register images', and the loop-region former's; [`Counter::name`] is the name of each everywhere.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Counter {
    /// Blocks entered, by the dispatcher or chained.
    Blocks,
    /// Blocks entered by the previous block without the dispatcher.
    Chained,
    /// Blocks translated (to generated code or to an interpreter program).
    Translations,
    /// Full code-cache flushes.
    Flushes,
    /// Loads that left the fast path and reached the machine; a load the slow-path handler serves from the register
    /// image counts in neither this nor [`Counter::Mmio`].
    SlowLoads,
    /// Stores that left the fast path and reached the machine; a store the slow-path handler serves from the
    /// register image counts in neither this nor [`Counter::Mmio`].
    SlowStores,
    /// Helper calls.
    HelperCalls,
    /// Blocks the interpreter ran.
    Interpreted,
    /// Values delivered to inputs and drives to pin nets.
    Deliveries,
    /// MMIO accesses admitted to a model's window; an access the register image serves reaches no model and counts
    /// in no counter.
    Mmio,
    /// Agenda entries fired: a model's earliest timer entry (an input's sampling, a trigger, an output's next
    /// change, a noted input's wake), a probe's wakeup, or the host pins' pending inputs.
    Timers,
    /// Commits of an instant that delivered at least one output's change.
    Commits,
    /// Engine cache: flips, one per change of a cell that learned entries read.
    CacheFlips,
    /// Engine cache: walks to learn the page view of JIT pages.
    CachePageLearns,
    /// Engine cache: pages a flip made slow.
    CacheSlowed,
    /// Register images: changes of a kind byte, one per byte that changed (set or cleared).
    KindFlips,
    /// Loop regions: attempts of the former.
    RegionAttempts,
    /// Loop regions: regions formed.
    RegionRegions,
    /// Loop regions: owned members of the regions formed.
    RegionMembers,
    /// Loop regions: callee copies.
    RegionCopies,
    /// Loop regions: guest instructions of the regions formed.
    RegionInstructions,
    /// Loop regions: internal edges.
    RegionInternalEdges,
    /// Loop regions: guarded returns among them.
    RegionGuardedEdges,
    /// Loop regions: candidates cut.
    RegionCut,
    /// Loop regions: rotated loops.
    RegionRotated,
    /// Loop regions: loops with several outside-entered members.
    RegionEntriesSeveral,
    /// Loop regions: attempts that reached a compiled block.
    RegionEntryCompiled,
    /// Loop regions: calls to a compiled callee.
    RegionCallsCompiled,
    /// Loop regions: unconfirmed call candidates.
    RegionCallsUnconfirmed,
    /// Loop regions: calls inside a callee copy.
    RegionCallsDepth,
    /// Loop regions: recursive calls.
    RegionCallsRecursive,
    /// Loop regions: latch candidates kept.
    RegionLatchKept,
    /// Loop regions: latch candidates dropped as inner headers.
    RegionLatchInner,
    /// Loop regions: latch candidates dropped by the cap.
    RegionLatchCap,
    /// Loop regions: latch candidates dropped as no entry.
    RegionLatchCut,
    /// Loop regions: further latch candidates.
    RegionLatchesSeveral,
    /// Loop regions: headers installed before their region threshold.
    RegionMissedHeaders,
}

impl Counter {
    /// The number of counters.
    pub const COUNT: usize = 37;

    /// Every counter, at the index of its discriminant.
    pub const ALL: [Counter; Counter::COUNT] = [
        Counter::Blocks,
        Counter::Chained,
        Counter::Translations,
        Counter::Flushes,
        Counter::SlowLoads,
        Counter::SlowStores,
        Counter::HelperCalls,
        Counter::Interpreted,
        Counter::Deliveries,
        Counter::Mmio,
        Counter::Timers,
        Counter::Commits,
        Counter::CacheFlips,
        Counter::CachePageLearns,
        Counter::CacheSlowed,
        Counter::KindFlips,
        Counter::RegionAttempts,
        Counter::RegionRegions,
        Counter::RegionMembers,
        Counter::RegionCopies,
        Counter::RegionInstructions,
        Counter::RegionInternalEdges,
        Counter::RegionGuardedEdges,
        Counter::RegionCut,
        Counter::RegionRotated,
        Counter::RegionEntriesSeveral,
        Counter::RegionEntryCompiled,
        Counter::RegionCallsCompiled,
        Counter::RegionCallsUnconfirmed,
        Counter::RegionCallsDepth,
        Counter::RegionCallsRecursive,
        Counter::RegionLatchKept,
        Counter::RegionLatchInner,
        Counter::RegionLatchCap,
        Counter::RegionLatchCut,
        Counter::RegionLatchesSeveral,
        Counter::RegionMissedHeaders,
    ];

    /// The run counters of the `SIM-STATS` line, in its order (the first of [`Counter::ALL`]).
    pub const RUN: [Counter; 12] = {
        let mut run = [Counter::Blocks; 12];
        let mut i = 0;
        while i < 12 {
            run[i] = Counter::ALL[i];
            i += 1;
        }
        run
    };

    /// The loop-region former's counters, in the order of the fields of `sim_engine::LoopRegionStats`.
    pub const REGION: [Counter; 21] = {
        let mut region = [Counter::Blocks; 21];
        let mut i = 0;
        while i < 21 {
            region[i] = Counter::ALL[16 + i];
            i += 1;
        }
        region
    };

    /// The counter's index in [`Counter::ALL`] and [`RunCounts`].
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The counter's name: the `SIM-STATS` key and the leaf of its `framework ◄ engine ◄ <name>` pseudo-stack.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Counter::Blocks => "blocks",
            Counter::Chained => "chained",
            Counter::Translations => "translations",
            Counter::Flushes => "flushes",
            Counter::SlowLoads => "slow_loads",
            Counter::SlowStores => "slow_stores",
            Counter::HelperCalls => "helper_calls",
            Counter::Interpreted => "interpreted",
            Counter::Deliveries => "deliveries",
            Counter::Mmio => "mmio",
            Counter::Timers => "timers",
            Counter::Commits => "commits",
            Counter::CacheFlips => "cache_flips",
            Counter::CachePageLearns => "cache_page_learns",
            Counter::CacheSlowed => "cache_slowed",
            Counter::KindFlips => "kind_flips",
            Counter::RegionAttempts => "region_attempts",
            Counter::RegionRegions => "region_regions",
            Counter::RegionMembers => "region_members",
            Counter::RegionCopies => "region_copies",
            Counter::RegionInstructions => "region_instructions",
            Counter::RegionInternalEdges => "region_internal_edges",
            Counter::RegionGuardedEdges => "region_guarded_edges",
            Counter::RegionCut => "region_cut",
            Counter::RegionRotated => "region_rotated",
            Counter::RegionEntriesSeveral => "region_entries_several",
            Counter::RegionEntryCompiled => "region_entry_compiled",
            Counter::RegionCallsCompiled => "region_calls_compiled",
            Counter::RegionCallsUnconfirmed => "region_calls_unconfirmed",
            Counter::RegionCallsDepth => "region_calls_depth",
            Counter::RegionCallsRecursive => "region_calls_recursive",
            Counter::RegionLatchKept => "region_latch_kept",
            Counter::RegionLatchInner => "region_latch_inner",
            Counter::RegionLatchCap => "region_latch_cap",
            Counter::RegionLatchCut => "region_latch_cut",
            Counter::RegionLatchesSeveral => "region_latches_several",
            Counter::RegionMissedHeaders => "region_missed_headers",
        }
    }

    /// The key of the counter in an [`Aggregate`]: a [`Component::Counter`] key with the counter's index as its `extra`.
    #[must_use]
    pub fn key(self) -> StackKey {
        StackKey {
            root: Root::Time,
            exception: 0,
            component: Component::Counter,
            slot: 0,
            handler: 0,
            extra: u16::try_from(self.index()).unwrap_or(u16::MAX),
        }
    }
}

/// The values of every [`Counter`] (profiling.md "Concepts"), indexed by counter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RunCounts(pub [u64; Counter::COUNT]);

impl Default for RunCounts {
    fn default() -> Self {
        Self([0; Counter::COUNT])
    }
}

impl Index<Counter> for RunCounts {
    type Output = u64;

    fn index(&self, counter: Counter) -> &u64 {
        &self.0[counter.index()]
    }
}

impl RunCounts {
    /// What was counted after `before` (counter by counter, saturating).
    #[must_use]
    pub fn since(&self, before: &RunCounts) -> RunCounts {
        let mut counts = *self;
        for (n, b) in counts.0.iter_mut().zip(before.0) {
            *n = n.saturating_sub(b);
        }
        counts
    }
}

impl Aggregate {
    /// Adds the calls of every counter of `counts` as the key of the counter ([`Counter::key`]), also those that
    /// counted none: a profile has every counter's pseudo-stack.
    pub fn add_counts(&mut self, counts: &RunCounts) {
        for counter in Counter::ALL {
            let values = Values {
                calls: counts[counter],
                ..Values::default()
            };
            self.add(counter.key(), values);
        }
    }
}

/// The profile of counters `counts` alone (their keys through an [`Aggregate`]), for tests of the views.
#[cfg(test)]
pub(crate) fn counter_profile(counts: &[(Counter, u64)]) -> crate::Profile {
    let mut a = Aggregate::default();
    for &(counter, calls) in counts {
        let values = Values {
            calls,
            ..Values::default()
        };
        a.add(counter.key(), values);
    }
    a.to_profile(crate::Calibration::measured(1, 1), &crate::key::Plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A counter key renders as `framework ◄ engine ◄ <name>` with its calls; calls past `i64::MAX` saturate.
    #[test]
    fn a_counter_key_is_its_engine_counter_stack() {
        let p = counter_profile(&[(Counter::Blocks, 5), (Counter::Blocks, u64::MAX)]);
        let (stack, values) = p.samples().next().unwrap();
        let names: Vec<_> = stack.frames.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["framework", "engine", "blocks"]);
        assert_eq!(values, [0, i64::MAX, 0, 0, 0, 0]);
        let unknown = StackKey {
            extra: 99,
            ..Counter::Blocks.key()
        };
        assert_eq!(unknown.stack(&crate::key::Plain).frames[2].name, "#99");
    }

    /// PROF1-21 (the one list): each counter sits at its discriminant, names are unique, and the run counters are the
    /// `SIM-STATS` keys in their order.
    #[test]
    fn the_counters_are_one_list_in_sim_stats_order() {
        for (i, counter) in Counter::ALL.iter().enumerate() {
            assert_eq!(counter.index(), i);
            assert_eq!(usize::from(counter.key().extra), i);
        }
        let mut names: Vec<_> = Counter::ALL.iter().map(|c| c.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Counter::COUNT);
        let run: Vec<_> = Counter::RUN.iter().map(|c| c.name()).collect();
        assert_eq!(
            run,
            [
                "blocks",
                "chained",
                "translations",
                "flushes",
                "slow_loads",
                "slow_stores",
                "helper_calls",
                "interpreted",
                "deliveries",
                "mmio",
                "timers",
                "commits"
            ]
        );
        assert_eq!(Counter::REGION[0], Counter::RegionAttempts);
        assert_eq!(Counter::REGION[20], Counter::RegionMissedHeaders);
        assert_eq!(Counter::ALL[15], Counter::KindFlips);
    }

    /// Counts index by counter and subtract counter by counter; the aggregate gets every counter's key, also with 0.
    #[test]
    fn counts_index_subtract_and_become_keys() {
        let mut after = RunCounts::default();
        after.0[Counter::Mmio.index()] = 7;
        after.0[Counter::Blocks.index()] = 2;
        let mut before = RunCounts::default();
        before.0[Counter::Mmio.index()] = 3;
        before.0[Counter::Blocks.index()] = 5;
        let delta = after.since(&before);
        assert_eq!((delta[Counter::Mmio], delta[Counter::Blocks]), (4, 0));
        let mut a = Aggregate::default();
        a.add_counts(&after);
        assert_eq!(a.entries().len(), Counter::COUNT);
        assert_eq!(a.get(&Counter::Mmio.key()).map(|v| v.calls), Some(7));
        assert_eq!(a.get(&Counter::Flushes.key()).map(|v| v.calls), Some(0));
    }
}
