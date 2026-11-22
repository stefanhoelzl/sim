//! Property tests of sim-iface (specs/architecture/testing.md "Concepts"): one binary, built only in the props
//! profile and not counted for coverage.
//!
//! Pin resolution (docs/reference/interfaces/pin.md "Resolution"): the result is a function of the set of drives,
//! not of their order or multiplicity, with strong drives deciding before weak ones and `Released` counting as no
//! drive.

use proptest::prelude::*;
use sim_iface::{DigitalLevel, Drive, Level};

fn level() -> impl Strategy<Value = Level> {
    prop_oneof![Just(Level::Low), Just(Level::High)]
}

fn drive() -> impl Strategy<Value = Drive> {
    prop_oneof![
        level().prop_map(Drive::Strong),
        level().prop_map(Drive::Weak),
        Just(Drive::Released)
    ]
}

fn drives() -> impl Strategy<Value = Vec<Drive>> {
    prop::collection::vec(drive(), 0..8)
}

fn resolve(drives: &[Drive], last: Level) -> DigitalLevel {
    DigitalLevel::resolve(drives.iter().copied(), last)
}

/// The table, restated independently: which levels are present among the strong and among the weak drives.
fn expected(drives: &[Drive], last: Level) -> DigitalLevel {
    let strong = (
        drives.contains(&Drive::Strong(Level::Low)),
        drives.contains(&Drive::Strong(Level::High)),
    );
    let weak = (
        drives.contains(&Drive::Weak(Level::Low)),
        drives.contains(&Drive::Weak(Level::High)),
    );
    match (strong, weak) {
        ((true, true), _) => DigitalLevel::Contention { last },
        ((true, false), _) | ((false, false), (true, false)) => DigitalLevel::Clean(Level::Low),
        ((false, true), _) | ((false, false), (false, true)) => DigitalLevel::Clean(Level::High),
        ((false, false), (true, true)) => DigitalLevel::Undefined { last },
        ((false, false), (false, false)) => DigitalLevel::Floating { last },
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(1),
        ..ProptestConfig::default()
    })]

    /// The resolution is the table of pin.md for every set of drives; a non-clean result reads as the last level.
    #[test]
    fn resolution_is_the_table(ds in drives(), last in level()) {
        let digital = resolve(&ds, last);
        prop_assert_eq!(digital, expected(&ds, last));
        if let DigitalLevel::Clean(l) = digital {
            prop_assert_eq!(digital.read(), l);
        } else {
            prop_assert_eq!(digital.read(), last);
        }
    }

    /// Order independence: the parties' drives resolve the same in any order.
    #[test]
    fn resolution_is_order_independent(
        (ds, shuffled) in drives().prop_flat_map(|ds| (Just(ds.clone()), Just(ds).prop_shuffle())),
        last in level(),
    ) {
        prop_assert_eq!(resolve(&ds, last), resolve(&shuffled, last));
    }

    /// A party that does not drive, or one that repeats what is already driven, changes nothing.
    #[test]
    fn released_and_repeated_drives_change_nothing(ds in drives(), last in level(), at in any::<usize>()) {
        let base = resolve(&ds, last);
        let mut with_released = ds.clone();
        with_released.insert(at % (ds.len() + 1), Drive::Released);
        prop_assert_eq!(resolve(&with_released, last), base);
        let mut doubled = ds.clone();
        doubled.extend(ds.iter().copied());
        prop_assert_eq!(resolve(&doubled, last), base);
    }

    /// A strong drive overrides every weak one.
    #[test]
    fn strong_drives_override_weak_ones(
        strong in prop::collection::vec(level().prop_map(Drive::Strong), 1..4),
        weak in prop::collection::vec(level().prop_map(Drive::Weak), 0..4),
        last in level(),
    ) {
        let mut all = strong.clone();
        all.extend(weak);
        prop_assert_eq!(resolve(&all, last), resolve(&strong, last));
    }

    /// The last level feeds only the non-clean results: a clean result is the same for every `last`.
    #[test]
    fn clean_results_do_not_depend_on_the_last_level(ds in drives()) {
        if let DigitalLevel::Clean(l) = resolve(&ds, Level::Low) {
            prop_assert_eq!(resolve(&ds, Level::High), DigitalLevel::Clean(l));
        }
    }
}
