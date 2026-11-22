//! Expiry in the memo table: a memo whose evaluation asked a timeline is green until the timeline's next change,
//! the verify of a set tests only its members with an expiry, and a memo served green hands its expiry to the
//! frame or walk that is open, so a memo built on it expires with it.

use sim_types::track::{self, Words};
use sim_types::{BitSet, Instant};

use super::MemoId;
use super::memo::Change;
use super::tests::{Fixture, Model, read_a};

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

/// The expiry a frame recorded while `f` ran.
fn frame_expiry(f: impl FnOnce()) -> Option<Instant> {
    let row = track::RowPlace::new(std::num::NonZeroU32::MIN, 64);
    track::frame(row, &mut Words::new(), f).2.expiry.instant()
}

#[test]
fn a_memo_is_green_before_its_expiry_and_red_from_it() {
    let mut f = Fixture::new(2);
    assert_eq!(
        f.eval_at(0, ps(10), expiring(ps(100))),
        (Change::Changed, 1)
    );
    let _ = f.eval_at(1, ps(10), read_a);
    assert!(!f.red_at(0, ps(99)), "before its expiry");
    assert!(f.red_at(0, ps(100)), "at its expiry");
    assert!(f.red_at(0, ps(500)), "after it");
    assert!(
        !f.red_at(1, ps(500)),
        "a memo without an expiry stays green"
    );
    assert_eq!(
        f.eval_at(0, ps(100), read_a),
        (Change::Unchanged, 1),
        "recomputed at its expiry, an equal result"
    );
    assert!(!f.red_at(0, Instant::MAX), "the recompute set no expiry");
}

#[test]
fn a_set_tests_only_its_members_with_an_expiry() {
    let mut f = Fixture::new(3);
    let _ = f.eval_at(0, ps(0), read_a);
    let _ = f.eval_at(1, ps(0), expiring(ps(50)));
    let (all, plain) = (BitSet::full(2), BitSet::from_fn(2, |m| m == 0));
    assert_eq!(
        f.table().red_word(&all, 0),
        0b10,
        "a member with an expiry is a candidate"
    );
    assert_eq!(f.table().red_word(&plain, 0), 0);
    assert!(
        !f.table().any_red_in(0..2, ps(49)),
        "its candidate verified green"
    );
    assert!(f.table().any_red_in(0..2, ps(50)), "and red at its expiry");
    assert!(!f.table().any_red_in(0..1, ps(50)));
    assert!(
        f.table().any_red_in(0..3, ps(0)),
        "a red member answers without a test"
    );
    assert!(f.table().all_green(&plain));
    assert!(
        !f.table().all_green(&all),
        "a member green until its expiry is not all green"
    );
}

#[test]
fn every_memo_red_forgets_the_expiries() {
    let mut f = Fixture::new(1);
    let _ = f.eval_at(0, ps(0), expiring(ps(50)));
    f.table().all_red();
    let _ = f.eval_at(0, ps(0), read_a);
    assert!(!f.red_at(0, ps(50)));
}

#[test]
fn a_memo_that_turns_direct_keeps_no_expiry() {
    let mut f = Fixture::new(1);
    let _ = f.eval_at(0, ps(0), |m| {
        track::expire(ps(50));
        track::read(track::Place::NONE);
        read_a(m)
    });
    assert!(f.red_at(0, ps(0)), "direct: red at every instant");
    assert!(f.memos_at(ps(0)).is_direct(MemoId::new(0)));
}

#[test]
fn a_memo_served_green_hands_its_expiry_to_the_open_frame_or_walk() {
    let mut f = Fixture::new(2);
    let _ = f.eval_at(0, ps(0), expiring(ps(70)));
    let _ = f.eval_at(1, ps(0), read_a);
    let served = |f: &mut Fixture| {
        let mut memos = f.memos_at(ps(10));
        assert_eq!(
            (
                memos.use_green(MemoId::new(0)),
                memos.use_green(MemoId::new(1))
            ),
            (Some(1), Some(1))
        );
    };
    assert_eq!(frame_expiry(|| served(&mut f)), Some(ps(70)));
    let evaluated = frame_expiry(|| {
        assert_eq!(f.memos_at(ps(10)).evaluate(MemoId::new(0), || 9), 1);
    });
    assert_eq!(
        evaluated,
        Some(ps(70)),
        "an evaluation that answers from the memo"
    );
    let red = frame_expiry(|| assert_eq!(f.memos_at(ps(70)).use_green(MemoId::new(0)), None));
    assert_eq!(red, None, "a memo red at its expiry serves nothing");
    let walked = frame_expiry(|| {
        let mut reads = Vec::new();
        track::walk(track::Table::Machine, &mut reads, || served(&mut f));
    });
    assert_eq!(walked, Some(ps(70)), "through a walk");
}

#[test]
fn a_memo_over_a_served_memo_takes_its_expiry_and_turns_red_at_it() {
    let mut inner = Fixture::new(1);
    let _ = inner.eval_at(0, ps(0), expiring(ps(40)));
    let mut outer = Fixture::new(1);
    let over = |m: &Model| {
        read_a(m)
            + inner
                .memos_at(ps(10))
                .use_green(MemoId::new(0))
                .unwrap_or(0)
    };
    assert_eq!(outer.eval_at(0, ps(10), over), (Change::Changed, 2));
    assert!(!outer.red_at(0, ps(39)));
    assert!(outer.red_at(0, ps(40)), "red at the inner memo's expiry");
}
