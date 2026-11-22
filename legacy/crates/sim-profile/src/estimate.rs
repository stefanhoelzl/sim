//! The estimate for generated code (profiling.md "The estimate for generated code"): the time the run
//! frames measured as one aggregate, split across the blocks that ran in it.

use std::collections::BTreeMap;

use crate::key::{Aggregate, Component, Root, StackKey, Values};

impl Aggregate {
    /// The aggregate with the measured self time of all `Jit` keys (the run frames, which are rooted at where a run
    /// started) split across the blocks by their `weights` (start PC to entries times hot-path instructions less skipped cycles): the key
    /// `{ Pc(start), Jit, 0 }` of each block gets its share as `host_ticks` and `est_ticks`, so its `host_ticks` are
    /// measured plus estimated, and the sum of all `Jit` ticks is unchanged. The `Jit` keys of the run frames keep
    /// their calls and allocations. Without weights (nothing was counted) the measured time stays where it was
    /// measured.
    #[must_use]
    pub fn split_jit(&self, weights: &BTreeMap<u32, u64>) -> Aggregate {
        let total_weight: u128 = weights.values().map(|&w| u128::from(w)).sum();
        let measured: u64 = self
            .entries()
            .iter()
            .filter(|(k, _)| k.component == Component::Jit)
            .fold(0, |sum, (_, v)| sum.saturating_add(v.host_ticks));
        if total_weight == 0 || measured == 0 {
            return self.clone();
        }
        let mut split = Aggregate::default();
        for (key, mut values) in self.entries() {
            if key.component == Component::Jit {
                values.host_ticks = 0;
            }
            split.add(key, values);
        }
        // Cumulative rounding: the shares add up to the measured ticks exactly.
        let (mut seen, mut given) = (0_u128, 0_u64);
        for (&pc, &weight) in weights.iter().filter(|(_, w)| **w > 0) {
            seen += u128::from(weight);
            let until = u64::try_from(u128::from(measured) * seen / total_weight)
                .unwrap_or(measured)
                .min(measured);
            let share = until - given;
            given = until;
            let key = StackKey {
                root: Root::Pc(pc),
                exception: 0,
                component: Component::Jit,
                slot: 0,
                handler: 0,
                extra: 0,
            };
            split.add(
                key,
                Values {
                    host_ticks: share,
                    est_ticks: share,
                    ..Values::default()
                },
            );
        }
        split
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jit(pc: u32, exception: u16) -> StackKey {
        StackKey {
            root: Root::Pc(pc),
            exception,
            component: Component::Jit,
            slot: 0,
            handler: 0,
            extra: 0,
        }
    }

    fn ticks(a: &Aggregate, key: &StackKey) -> (u64, u64, u64) {
        let v = a.get(key).unwrap_or_default();
        (v.host_ticks, v.est_ticks, v.calls)
    }

    fn mmio() -> StackKey {
        StackKey {
            component: Component::Mmio,
            ..jit(0x100, 0)
        }
    }

    /// The measured ticks of every `Jit` key, whatever its root or exception, are shared by weight; the shares add
    /// up to the measured ticks; other keys and the calls are untouched.
    #[test]
    fn the_measured_jit_time_is_split_by_weight_and_keeps_its_sum() {
        let mut a = Aggregate::default();
        let at = |host_ticks, calls| Values {
            host_ticks,
            calls,
            ..Values::default()
        };
        a.add(jit(0x100, 0), at(70, 2));
        a.add(jit(0x100, 16), at(31, 0));
        a.add(jit(0x200, 0), at(0, 5));
        a.add(mmio(), at(9, 4));
        let weights = BTreeMap::from([(0x100, 10), (0x200, 20), (0x300, 0), (0x400, 10)]);
        let split = a.split_jit(&weights);
        // 101 ticks over weights 10 : 20 : 10 (cumulative: 25, 75, 101).
        assert_eq!(ticks(&split, &jit(0x100, 0)), (25, 25, 2));
        assert_eq!(ticks(&split, &jit(0x200, 0)), (50, 50, 5));
        assert_eq!(ticks(&split, &jit(0x400, 0)), (26, 26, 0));
        assert_eq!(ticks(&split, &jit(0x100, 16)), (0, 0, 0));
        assert_eq!(split.get(&jit(0x300, 0)), None, "no weight, no share");
        assert_eq!(ticks(&split, &mmio()), (9, 0, 4));
        let jit_ticks: u64 = (split.entries().iter())
            .filter(|(k, _)| k.component == Component::Jit)
            .map(|(_, v)| v.host_ticks)
            .sum();
        assert_eq!(jit_ticks, 101);
    }

    /// Without weights, or without measured time, the aggregate stays as it is: measured time is not lost.
    #[test]
    fn nothing_to_split_leaves_the_aggregate() {
        let mut a = Aggregate::default();
        a.add(
            jit(0x100, 0),
            Values {
                host_ticks: 7,
                ..Values::default()
            },
        );
        let kept = a.split_jit(&BTreeMap::new());
        assert_eq!(ticks(&kept, &jit(0x100, 0)), (7, 0, 0));
        let no_ticks = Aggregate::default().split_jit(&BTreeMap::from([(0x100, 1)]));
        assert_eq!(no_ticks.entries().len(), 0);
    }
}
