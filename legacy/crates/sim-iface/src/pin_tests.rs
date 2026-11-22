use sim_periph::Resolve;
use sim_types::Instant;

use super::*;
use crate::Level;
use Level::{High, Low};

const STRONG_H: Drive = Drive::Strong(High);
const STRONG_L: Drive = Drive::Strong(Low);
const WEAK_H: Drive = Drive::Weak(High);
const WEAK_L: Drive = Drive::Weak(Low);

/// Every test resolves through these helpers (one instantiation of the generic `resolve`).
fn resolve_after(drives: &[Drive], last: Level) -> DigitalLevel {
    DigitalLevel::resolve(drives.iter().copied(), last)
}

fn resolve(drives: &[Drive]) -> DigitalLevel {
    resolve_after(drives, Low)
}

// Row 1: strong values all equal (weak ignored) -> Clean(level).
#[test]
fn equal_strong_drives_are_clean_and_ignore_weak_ones() {
    assert_eq!(resolve(&[STRONG_H]), DigitalLevel::Clean(High));
    assert_eq!(resolve(&[STRONG_L]), DigitalLevel::Clean(Low));
    assert_eq!(
        resolve(&[STRONG_H, STRONG_H, Drive::Released]),
        DigitalLevel::Clean(High)
    );
    assert_eq!(resolve(&[STRONG_L, STRONG_L]), DigitalLevel::Clean(Low));
    // Weak drives of either level never matter next to a strong one.
    assert_eq!(resolve(&[STRONG_H, WEAK_L]), DigitalLevel::Clean(High));
    assert_eq!(resolve(&[STRONG_L, WEAK_H]), DigitalLevel::Clean(Low));
    assert_eq!(
        resolve(&[WEAK_H, STRONG_L, WEAK_L]),
        DigitalLevel::Clean(Low)
    );
    assert_eq!(
        resolve(&[WEAK_L, STRONG_H, WEAK_H]),
        DigitalLevel::Clean(High)
    );
}

// Row 2: strong High and strong Low -> Contention (last value).
#[test]
fn conflicting_strong_drives_are_a_contention_with_the_last_level() {
    for last in [Low, High] {
        let contention = DigitalLevel::Contention { last };
        assert_eq!(resolve_after(&[STRONG_H, STRONG_L], last), contention);
        assert_eq!(
            resolve_after(&[STRONG_L, STRONG_H, WEAK_H, Drive::Released], last),
            contention
        );
        assert_eq!(
            resolve_after(&[STRONG_H, STRONG_H, STRONG_L, WEAK_L], last),
            contention
        );
        assert_eq!(contention.read(), last);
    }
}

// Row 3: no strong drive, weak values all equal -> Clean(level).
#[test]
fn equal_weak_drives_are_clean() {
    assert_eq!(resolve(&[WEAK_H]), DigitalLevel::Clean(High));
    assert_eq!(resolve(&[WEAK_L]), DigitalLevel::Clean(Low));
    assert_eq!(
        resolve(&[WEAK_H, WEAK_H, Drive::Released]),
        DigitalLevel::Clean(High)
    );
    assert_eq!(
        resolve(&[Drive::Released, WEAK_L, WEAK_L]),
        DigitalLevel::Clean(Low)
    );
}

// Row 4: no strong drive, weak High and weak Low -> Undefined (last value).
#[test]
fn conflicting_weak_drives_are_undefined_with_the_last_level() {
    for last in [Low, High] {
        let undefined = DigitalLevel::Undefined { last };
        assert_eq!(resolve_after(&[WEAK_H, WEAK_L], last), undefined);
        assert_eq!(
            resolve_after(&[WEAK_L, Drive::Released, WEAK_H, WEAK_L], last),
            undefined
        );
        assert_eq!(undefined.read(), last);
    }
}

// Last row: no drive -> Floating (last value); Released drives are no drive.
#[test]
fn no_drive_floats_with_the_last_level() {
    for last in [Low, High] {
        let floating = DigitalLevel::Floating { last };
        assert_eq!(resolve_after(&[], last), floating);
        assert_eq!(
            resolve_after(&[Drive::Released, Drive::Released], last),
            floating
        );
        assert_eq!(floating.read(), last);
    }
}

// A clean result does not depend on the last level.
#[test]
fn clean_results_ignore_the_last_level() {
    for last in [Low, High] {
        assert_eq!(resolve_after(&[STRONG_H], last), DigitalLevel::Clean(High));
        assert_eq!(resolve_after(&[WEAK_L], last), DigitalLevel::Clean(Low));
    }
}

#[test]
fn read_and_is_high_follow_the_clean_or_last_level() {
    assert_eq!(DigitalLevel::Clean(High).read(), High);
    assert_eq!(DigitalLevel::Clean(Low).read(), Low);
    assert!(DigitalLevel::Clean(High).is_high());
    assert!(!DigitalLevel::Clean(Low).is_high());
    assert!(DigitalLevel::Floating { last: High }.is_high());
    assert!(!DigitalLevel::Undefined { last: Low }.is_high());
    assert!(DigitalLevel::Contention { last: High }.is_high());
}

// Pin.md: "(initially Low)": a net nobody drove reads Low.
#[test]
fn the_default_is_floating_at_low() {
    assert_eq!(
        DigitalLevel::default(),
        DigitalLevel::Floating { last: Low }
    );
    assert_eq!(
        Resolved::default(),
        Resolved::new(DigitalLevel::Floating { last: Low })
    );
    assert_eq!(DigitalLevel::default().read(), Low);
}

#[test]
fn a_bool_drives_strongly() {
    assert_eq!(Drive::from(true), STRONG_H);
    assert_eq!(Drive::from(false), STRONG_L);
}

#[test]
fn a_level_drives_strongly() {
    assert_eq!(Drive::from(High), STRONG_H);
    assert_eq!(Drive::from(Low), STRONG_L);
}

// Static drives: the level does not depend on the time.
#[test]
fn level_at_is_the_digital_level_at_any_time() {
    for digital in [
        DigitalLevel::Clean(High),
        DigitalLevel::Contention { last: High },
        DigitalLevel::Undefined { last: Low },
        DigitalLevel::Floating { last: High },
    ] {
        let resolved = Resolved::new(digital);
        assert_eq!(resolved.digital, digital);
        assert_eq!(resolved.level_at(Instant::ZERO), digital);
        assert_eq!(resolved.level_at(Instant::from_ps(123_456_789)), digital);
    }
}

#[test]
fn serde_round_trip() {
    for drive in [STRONG_H, WEAK_L, Drive::Released] {
        let json = serde_json::to_string(&drive).unwrap();
        assert_eq!(serde_json::from_str::<Drive>(&json).unwrap(), drive);
    }
    for digital in [
        DigitalLevel::Clean(Low),
        DigitalLevel::Contention { last: High },
        DigitalLevel::Undefined { last: Low },
        DigitalLevel::Floating { last: High },
    ] {
        let resolved = Resolved::new(digital);
        let json = serde_json::to_string(&resolved).unwrap();
        assert_eq!(serde_json::from_str::<Resolved>(&json).unwrap(), resolved);
    }
}

#[test]
fn values_debug_print_their_variants() {
    assert_eq!(format!("{STRONG_H:?}"), "Strong(High)");
    assert_eq!(format!("{WEAK_L:?}"), "Weak(Low)");
    assert_eq!(format!("{:?}", Drive::Released), "Released");
    let contention = DigitalLevel::Contention { last: Low };
    assert_eq!(format!("{contention:?}"), "Contention { last: Low }");
    let resolved = Resolved::new(DigitalLevel::Clean(High));
    assert_eq!(format!("{resolved:?}"), "Resolved { digital: Clean(High) }");
}

#[test]
fn a_party_that_has_not_driven_is_released() {
    assert_eq!(Drive::default(), Drive::Released);
}

// The resolution point of the machine's pin nets (ports.md "Concepts").
#[test]
fn the_pin_resolution_resolves_after_the_last_clean_level() {
    let after_high = Resolved::new(DigitalLevel::Clean(High));
    let short = <Drive as Resolve>::resolve(&[STRONG_H, STRONG_L], &after_high);
    assert_eq!(
        short,
        Resolved::new(DigitalLevel::Contention { last: High })
    );
    let floating = <Drive as Resolve>::resolve(&[Drive::Released], &short);
    assert_eq!(
        floating,
        Resolved::new(DigitalLevel::Floating { last: High })
    );
    let pulled = <Drive as Resolve>::resolve(&[WEAK_L], &Resolved::default());
    assert_eq!(pulled, Resolved::new(DigitalLevel::Clean(Low)));
}

#[test]
fn a_reader_s_level_is_the_clean_level_else_the_last_clean_one() {
    let clean = Resolved::new(DigitalLevel::Clean(Level::High));
    let floating = Resolved::new(DigitalLevel::Floating { last: Level::High });
    let contention = Resolved::new(DigitalLevel::Contention { last: Level::Low });
    assert_eq!(
        [clean, floating, contention].map(Level::from),
        [Level::High, Level::High, Level::Low]
    );
}
