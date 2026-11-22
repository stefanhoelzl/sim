//! A range of memos in the memo table: its verify one word at a time, and a hold that keeps the memos a
//! recording turned green through the writes that follow it (the anchors' commit).

use sim_types::track;
use sim_types::{BitSet, Instant};

use super::memo::Change;
use super::tests::{Fixture, Model, bump_a, read_a};

const fn ps(v: u64) -> Instant {
    Instant::from_ps(v)
}

/// A memo of `a` that expires at `at`.
fn expiring(at: Instant) -> impl FnOnce(&Model) -> u32 {
    move |m| {
        track::expire(at);
        read_a(m)
    }
}

/// Writes `a`, the cell every memo of these tests reads.
fn write_a(f: &mut Fixture) {
    f.operation(bump_a);
}

#[test]
fn a_range_is_red_if_one_member_is() {
    let mut f = Fixture::new(3);
    let _ = f.eval(0, read_a);
    let _ = f.eval(1, read_a);
    assert!(!f.table().any_red_in(0..2, ps(0)));
    assert!(f.table().any_red_in(1..3, ps(0)), "memo 2 never computed");
    assert!(!f.table().any_red_in(2..2, ps(0)), "an empty range");
    write_a(&mut f);
    assert!(
        f.table().any_red_in(0..1, ps(0)),
        "a write waiting to be applied is tested"
    );
    f.table().settle();
    assert!(f.table().any_red_in(0..2, ps(0)));
}

#[test]
fn a_range_tests_its_members_with_an_expiry() {
    let mut f = Fixture::new(2);
    let _ = f.eval_at(0, ps(0), read_a);
    let _ = f.eval_at(1, ps(0), expiring(ps(50)));
    assert!(!f.table().any_red_in(0..2, ps(49)));
    assert!(f.table().any_red_in(0..2, ps(50)), "at its expiry");
    assert!(
        !f.table().any_red_in(0..1, ps(50)),
        "a member without an expiry needs no test"
    );
}

#[test]
fn a_range_compares_the_expiry_of_each_member_that_has_one() {
    let mut f = Fixture::new(3);
    let _ = f.eval_at(0, ps(0), expiring(ps(80)));
    let _ = f.eval_at(1, ps(0), read_a);
    let _ = f.eval_at(2, ps(0), expiring(ps(50)));
    assert!(
        !f.table().any_red_in(0..3, ps(49)),
        "both before their expiry"
    );
    assert!(
        f.table().any_red_in(0..3, ps(50)),
        "the later member at its expiry, the earlier one not"
    );
    assert!(!f.table().any_red_in(0..2, ps(50)));
    assert!(f.table().any_red_in(0..2, ps(80)));
}

#[test]
fn a_range_over_words_compares_the_expiry_of_its_members_in_each_word() {
    let mut f = Fixture::new(130);
    for id in (0..130).filter(|&id| id != 70) {
        let _ = f.eval(id, read_a);
    }
    let _ = f.eval_at(70, ps(0), expiring(ps(50)));
    assert!(!f.table().any_red_in(0..130, ps(49)), "before its expiry");
    assert!(f.table().any_red_in(0..130, ps(50)), "at its expiry");
    assert!(
        !f.table().any_red_in(60..69, ps(50)),
        "a span without it compares no expiry"
    );
}

#[test]
fn a_range_spans_words() {
    let mut f = Fixture::new(130);
    for id in 0..130 {
        let _ = f.eval(id, read_a);
    }
    assert!(!f.table().any_red_in(0..130, ps(0)));
    assert!(!f.table().any_red_in(70..70, ps(0)), "empty, inside a word");
    write_a(&mut f);
    f.table().settle();
    let _ = f.eval(64, read_a);
    assert!(f.table().any_red_in(60..65, ps(0)));
    assert!(
        !f.table().any_red_in(64..65, ps(0)),
        "the one recorded again"
    );
    assert!(f.table().any_red_in(65..130, ps(0)));
}

/// The set of memos `ids` of a table of `len` memos.
fn set(len: usize, ids: &[usize]) -> BitSet {
    BitSet::from_fn(len, |id| ids.contains(&id))
}

#[test]
fn a_set_is_red_if_one_member_is() {
    let mut f = Fixture::new(130);
    let _ = f.eval(0, read_a);
    let _ = f.eval(100, read_a);
    assert!(!f.table().any_red_of(&set(130, &[0, 100]), 0, ps(0)));
    assert!(
        f.table().any_red_of(&set(130, &[0, 70]), 0, ps(0)),
        "memo 70 never computed"
    );
    assert!(
        !f.table().any_red_of(&set(130, &[]), 0, ps(0)),
        "an empty set"
    );
    assert!(
        !f.table().any_red_of(&set(130, &[5]), 1, ps(0)),
        "no word before the first one asked is tested (memo 5 never computed)"
    );
    write_a(&mut f);
    assert!(
        f.table().any_red_of(&set(130, &[100]), 0, ps(0)),
        "a write waiting to be applied is tested"
    );
    f.table().settle();
    assert!(f.table().any_red_of(&set(130, &[100]), 0, ps(0)));
}

#[test]
fn a_set_compares_the_expiry_of_each_member_that_has_one() {
    let mut f = Fixture::new(130);
    let _ = f.eval_at(1, ps(0), read_a);
    let _ = f.eval_at(70, ps(0), expiring(ps(80)));
    let _ = f.eval_at(100, ps(0), expiring(ps(50)));
    let all = set(130, &[1, 70, 100]);
    assert!(
        !f.table().any_red_of(&all, 0, ps(49)),
        "all before their expiry"
    );
    assert!(
        f.table().any_red_of(&all, 0, ps(50)),
        "the member of the second word at its expiry"
    );
    assert!(!f.table().any_red_of(&set(130, &[1, 70]), 0, ps(50)));
    assert!(f.table().any_red_of(&set(130, &[1, 70]), 0, ps(80)));
}

#[test]
fn a_hold_keeps_green_the_memos_recorded_after_it() {
    let mut f = Fixture::new(3);
    let _ = f.eval(0, read_a);
    let _ = f.eval(2, read_a);
    f.table().hold(0..2, ps(0));
    assert_eq!(f.eval(1, read_a).0, Change::Changed);
    write_a(&mut f);
    f.table().keep_recorded(0..2);
    assert!(!f.red(1), "recorded after the hold");
    assert!(f.red(0), "green before the hold: the write applies");
    assert!(f.red(2), "outside the range");
}

#[test]
fn a_kept_memo_keeps_its_expiry() {
    let mut f = Fixture::new(70);
    f.table().hold(64..70, ps(0));
    let _ = f.eval_at(65, ps(0), expiring(ps(50)));
    let _ = f.eval_at(66, ps(0), read_a);
    write_a(&mut f);
    f.table().keep_recorded(64..70);
    assert!(!f.red_at(65, ps(49)));
    assert!(f.red_at(65, ps(50)), "at its expiry");
    assert!(!f.red_at(66, Instant::MAX), "without an expiry");
    assert!(f.red(67), "not recorded");
}

/// A memo whose expiry passed before the hold is red at it: recorded again in the hold, it stays green through the
/// writes. One still before its expiry is green at the hold, and the writes apply to it.
#[test]
fn a_hold_counts_a_memo_with_an_expiry_only_before_it() {
    let mut f = Fixture::new(2);
    let _ = f.eval_at(0, ps(0), expiring(ps(50)));
    let _ = f.eval_at(1, ps(0), expiring(ps(100)));
    f.table().hold(0..2, ps(60));
    let _ = f.eval_at(0, ps(60), read_a);
    write_a(&mut f);
    f.table().keep_recorded(0..2);
    assert!(
        !f.red_at(0, ps(60)),
        "expired before the hold, recorded in it"
    );
    assert!(f.red_at(1, ps(60)), "green at the hold: the write applies");
}

#[test]
fn the_served_bits_are_the_green_memos_of_a_range_from_its_first() {
    let mut f = Fixture::new(130);
    for id in [60, 62, 64, 127, 129] {
        let _ = f.eval(id, read_a);
    }
    let _ = f.eval_at(61, ps(0), expiring(ps(50)));
    assert_eq!(
        f.table().served_bits(60..70),
        0b1_0101,
        "over two words, a memo with an expiry not served"
    );
    assert_eq!(f.table().served_bits(64..130), 1 | 1 << 63, "the first 64");
    assert_eq!(f.table().served_bits(64..64), 0);
    write_a(&mut f);
    assert_eq!(
        f.table().served_bits(60..70),
        0,
        "none while writes wait to be applied"
    );
}

#[test]
fn a_green_memo_shows_the_words_it_read() {
    let mut f = Fixture::new(2);
    let _ = f.eval(0, read_a);
    let mask = f.table().green_mask(super::MemoId::new(0)).to_vec();
    assert_eq!(mask.len(), 1, "the word of `a`");
    assert!(
        f.table().green_mask(super::MemoId::new(1)).is_empty(),
        "red"
    );
    write_a(&mut f);
    f.table().settle();
    assert!(
        f.table().green_mask(super::MemoId::new(0)).is_empty(),
        "red again"
    );
}
