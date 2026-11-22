//! `Now`: the value of a timeline at the recorder's instant with its next change as the expiry, and the untracked
//! read of the instant.

use sim_types::track::{self, Words};

use super::*;
use crate::time::Step;
use crate::time::testing::{at, ps};

/// The frame's result, whether it is unknown, and its expiry.
fn framed<R>(f: impl FnOnce() -> R) -> (R, bool, Option<Instant>) {
    let row = track::RowPlace::new(std::num::NonZeroU32::MIN, 64);
    let (r, _, recorded) = track::frame(row, &mut Words::new(), f);
    (r, recorded.unknown, recorded.expiry.instant())
}

#[test]
fn a_value_is_the_timeline_s_at_the_recorder_s_instant_until_its_next_change() {
    let step = Step::now(1u8).then_at(ps(100), 2).then_at(ps(200), 3);
    let now = Now::default();
    assert_eq!(
        framed(|| now.value(&step)),
        (1, false, Some(ps(100))),
        "at Instant::ZERO"
    );
    assert_eq!(
        at(ps(150), || framed(|| now.value(&step))),
        (2, false, Some(ps(200)))
    );
    assert_eq!(
        at(ps(200), || framed(|| now.value(&step))),
        (3, false, None),
        "no change after it"
    );
    assert_eq!(at(ps(150), || now.value(&step)), 2, "outside every frame");
}

#[test]
fn the_instant_itself_is_an_untracked_read() {
    let now = Now::default();
    assert_eq!(
        at(ps(70), || framed(|| now.instant())),
        (ps(70), true, None)
    );
    assert_eq!(at(ps(70), || now.instant()), ps(70), "outside every frame");
}
