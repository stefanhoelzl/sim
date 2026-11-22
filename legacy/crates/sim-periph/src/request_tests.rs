//! Unit tests of the formula slots' shapes.

use super::*;
use crate::time::Clock;

/// A counter of root / 10 that wraps after `top`.
fn counter(top: u32) -> Anchored<Counter> {
    Anchored::first(Counter::on(Anchored::first(Clock::root().divide(10))).wrap(top))
}

/// A formula is the whole register where its count never needs its place: a method of all the readable bits, or a
/// field from bit 0 whose bits hold every count, beside no other bits. It's placed beside other bits, above bit 0,
/// and in a field narrower than the count.
#[test]
fn a_formula_is_whole_only_where_its_count_never_needs_its_place() {
    let whole = |f: Formula| matches!(f, Formula::Whole(_));
    assert!(whole(Formula::of(counter(0xFFFF), None, 0)), "all the bits");
    assert!(
        whole(Formula::of(counter(0xFFFF), Some((0xFFFF, 0)), 0)),
        "the count fits"
    );
    let placed = [
        (Some((0xFFFF, 0)), 1 << 16, "beside other bits"),
        (Some((0xF_FFF0, 4)), 0, "above bit 0"),
        (Some((0x7FFF, 0)), 0, "narrower than the count"),
    ];
    for (field, word, what) in placed {
        assert!(!whole(Formula::of(counter(0xFFFF), field, word)), "{what}");
    }
}

/// A placed formula's value is the count merged into the word in its field; a whole one's is the count.
#[test]
fn a_placed_formula_merges_its_count_into_its_word() {
    let placed = Formula::of(counter(0xFFFF), Some((0xFF0, 4)), 0xA000_000F);
    assert_eq!(placed.value(0x1F2), 0xA000_0F2F);
    assert_eq!(
        Formula::of(counter(0xFFFF), None, 0xA000_0000).value(0x1F2),
        0x1F2
    );
}
