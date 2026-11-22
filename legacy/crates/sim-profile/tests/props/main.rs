//! Property tests of sim-profile (specs/architecture/testing.md "Concepts"): one binary, built only in the props
//! profile and not counted for coverage.

use proptest::prelude::*;
use sim_profile::{Frame, Label, LabelValue, Mapping, Profile, Stack};

fn frame() -> impl Strategy<Value = Frame> {
    ("[a-z:.()#]{0,12}", prop::option::of(any::<u64>()))
        .prop_map(|(name, address)| Frame { name, address })
}

/// Labels of every kind: strings (also empty), numbers and numbers with a unit.
fn label() -> impl Strategy<Value = Label> {
    let value = prop_oneof![
        "[a-z]{0,6}".prop_map(LabelValue::Str),
        any::<i64>().prop_map(LabelValue::Num),
        (any::<i64>(), "[a-z]{1,6}").prop_map(|(value, unit)| LabelValue::Measure { value, unit })
    ];
    ("[a-z]{0,6}", value).prop_map(|(key, value)| Label { key, value })
}

fn samples() -> impl Strategy<Value = Vec<(Stack, [i64; 6])>> {
    let stack = (
        prop::collection::vec(frame(), 0..6),
        prop::collection::vec(label(), 0..3),
    )
        .prop_map(|(frames, labels)| Stack { frames, labels });
    // Values below the saturation bound, where the order of additions does not matter.
    let value = -(1i64 << 50)..1 << 50;
    prop::collection::vec((stack, [(); 6].map(|()| value.clone())), 0..20)
}

fn profile(samples: &[(Stack, [i64; 6])]) -> Profile {
    let mut p = Profile::new();
    for (stack, values) in samples {
        assert_eq!(p.add(stack.clone(), values), Ok(()));
    }
    p
}

proptest! {
    #![proptest_config(ProptestConfig { rng_seed: proptest::test_runner::RngSeed::Fixed(1), ..ProptestConfig::default() })]

    /// Write then read gives the same profile (profiling.md "Guarantees").
    #[test]
    fn a_written_profile_reads_back_unchanged(
        samples in samples(), comments in prop::collection::vec("[ -~]{0,20}", 0..4),
        file in "[a-z./]{0,16}", build_id in "[0-9a-f]{0,16}", start in any::<u64>(), limit in any::<u64>(),
        time_nanos in any::<i64>(), duration_nanos in any::<i64>(),
    ) {
        let mut p = profile(&samples);
        p.mapping = Mapping { file, build_id, start, limit };
        p.comments = comments;
        p.time_nanos = time_nanos;
        p.duration_nanos = duration_nanos;
        let mut bytes = Vec::new();
        p.write(&mut bytes).unwrap();
        prop_assert_eq!(Profile::read(&bytes).unwrap(), p);
    }

    /// Merging is order-independent and equals adding all samples to one profile.
    #[test]
    fn merge_equals_adding_all_samples(a in samples(), b in samples()) {
        let mut ab = profile(&a);
        ab.merge(&profile(&b)).unwrap();
        let mut ba = profile(&b);
        ba.merge(&profile(&a)).unwrap();
        let all: Vec<_> = a.iter().chain(&b).cloned().collect();
        prop_assert_eq!(&ab, &profile(&all));
        prop_assert_eq!(&ba, &profile(&all));
    }
}

/// Keys of a small domain, so that the same key follows itself often (the aggregate's slot table).
fn stack_key() -> impl Strategy<Value = sim_profile::StackKey> {
    use sim_profile::{Component, Root, StackKey};
    let root = prop_oneof![
        (0u32..3).prop_map(Root::Pc),
        Just(Root::Pc(u32::MAX)),
        Just(Root::Time),
        Just(Root::Idle)
    ];
    let component = prop_oneof![
        Just(Component::Jit),
        Just(Component::Mmio),
        Just(Component::Reconcile)
    ];
    (
        root,
        0u16..2,
        component,
        0u16..2,
        prop_oneof![Just(0u16), Just(u16::MAX)],
    )
        .prop_map(|(root, exception, component, slot, extra)| StackKey {
            root,
            exception,
            component,
            slot,
            handler: slot,
            extra,
        })
}

fn adds() -> impl Strategy<Value = Vec<(sim_profile::StackKey, u64)>> {
    prop::collection::vec((stack_key(), 0u64..1 << 40), 0..60)
}

/// Adds over more distinct keys than the slot table has places, so that keys share places and evict each other.
fn crowded_adds() -> impl Strategy<Value = Vec<(sim_profile::StackKey, u64)>> {
    use sim_profile::{Component, Root, StackKey};
    let key = (
        prop_oneof![
            (0u32..300).prop_map(Root::Pc),
            Just(Root::Time),
            Just(Root::Idle)
        ],
        0usize..8,
        0u16..3,
    )
        .prop_map(|(root, component, extra)| StackKey {
            root,
            exception: 0,
            component: [
                Component::Jit,
                Component::Interp,
                Component::Mmio,
                Component::Helper,
                Component::Translate,
                Component::Nvic,
                Component::Timers,
                Component::Reconcile,
            ][component],
            slot: 0,
            handler: 0,
            extra,
        });
    prop::collection::vec((key, 0u64..1 << 40), 500..1500)
}

fn aggregate(adds: &[(sim_profile::StackKey, u64)]) -> sim_profile::Aggregate {
    let mut a = sim_profile::Aggregate::default();
    for &(key, ticks) in adds {
        a.add(
            key,
            sim_profile::Values {
                host_ticks: ticks,
                calls: 1,
                ..sim_profile::Values::default()
            },
        );
    }
    a
}

proptest! {
    #![proptest_config(ProptestConfig { rng_seed: proptest::test_runner::RngSeed::Fixed(1), ..ProptestConfig::default() })]

    /// The aggregate equals a sorted map of the adds, also over merges (profiling.md "Concepts").
    #[test]
    fn the_aggregate_equals_a_map_of_its_adds(a in adds(), b in adds()) {
        let mut model = std::collections::BTreeMap::new();
        for &(key, ticks) in a.iter().chain(&b) {
            let v: &mut sim_profile::Values = model.entry(key).or_default();
            v.host_ticks += ticks;
            v.calls += 1;
        }
        let expected: Vec<_> = model.into_iter().collect();
        let mut merged = aggregate(&a);
        merged.merge(&aggregate(&b));
        prop_assert_eq!(&merged.entries(), &expected);
        let mut together = aggregate(&a);
        for &(key, ticks) in &b {
            together.add(key, sim_profile::Values { host_ticks: ticks, calls: 1, ..sim_profile::Values::default() });
        }
        prop_assert_eq!(together.entries(), expected);
    }

    /// With more keys than places in the slot table the aggregate still equals a sorted map, and `get` finds
    /// every key (profiling.md "Concepts").
    #[test]
    fn the_aggregate_equals_a_map_over_crowded_keys(a in crowded_adds()) {
        let mut model = std::collections::BTreeMap::new();
        for &(key, ticks) in &a {
            let v: &mut sim_profile::Values = model.entry(key).or_default();
            v.host_ticks += ticks;
            v.calls += 1;
        }
        let agg = aggregate(&a);
        for (key, values) in &model {
            prop_assert_eq!(agg.get(key), Some(*values));
        }
        let expected: Vec<_> = model.into_iter().collect();
        prop_assert_eq!(agg.entries(), expected);
    }

    /// Frames over any sequence of opens (also beyond the depth cap) and closes record what a plain stack of
    /// frames with a hidden count records (profiling.md "Frames and the host clock").
    #[test]
    fn frames_equal_a_plain_stack_of_frames(
        steps in prop::collection::vec((any::<bool>(), 0u16..3, 0u64..50), 0..120),
    ) {
        use sim_profile::{Component, Frames, Root, StackKey};
        let key = |n: u16| StackKey {
            root: Root::Pc(0x0800_0000),
            exception: 0,
            component: Component::Jit,
            slot: n,
            handler: 0,
            extra: 0,
        };
        let mut frames = Frames::new();
        // (key, start, children) of the recorded frames; the frames opened beyond the cap.
        let mut stack: Vec<(u16, u64, u64)> = Vec::new();
        let mut hidden = 0usize;
        let mut model = std::collections::BTreeMap::new();
        let mut now = 0u64;
        for (open, n, dt) in steps {
            now += dt;
            if open {
                frames.open(key(n), now);
                if stack.len() == sim_profile::DEPTH {
                    hidden += 1;
                } else {
                    stack.push((n, now, 0));
                }
            } else if hidden > 0 {
                frames.close(now);
                hidden -= 1;
            } else if let Some((n, start, children)) = stack.pop() {
                frames.close(now);
                let elapsed = now - start;
                let v: &mut sim_profile::Values = model.entry(key(n)).or_default();
                v.host_ticks += elapsed - children;
                v.calls += 1;
                if let Some(outer) = stack.last_mut() {
                    outer.2 += elapsed;
                }
            }
        }
        prop_assert_eq!(frames.depth(), stack.len() + hidden);
        let expected: Vec<_> = model.into_iter().collect();
        prop_assert_eq!(frames.aggregate().entries(), expected);
    }
}
