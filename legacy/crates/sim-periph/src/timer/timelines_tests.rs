//! The watch of a trigger whose `when` guard filters each change: on a `Seek` timeline of a finite value only the
//! changes that pass are scheduled (a bounded search); on any other every change is, and one that doesn't pass is
//! no change of the watch.

use sim_types::Instant;

use super::Watch;
use crate::time::{Change, Seek, Step, Timeline, TimelineExt};

fn ps(t: u64) -> Instant {
    Instant::from_ps(t)
}

/// False, true at 10 ps, false at 20, true at 30, false at 40.
fn steps() -> impl Seek<Value = bool> {
    Step::now(false)
        .then_at(ps(10), true)
        .then_at(ps(20), false)
        .then_at(ps(30), true)
        .then_at(ps(40), false)
}

fn falls(change: Change<bool>) -> bool {
    !change.to()
}

#[test]
fn a_falling_filter_on_a_seek_timeline_schedules_only_the_falls() {
    let timeline = steps();
    let at = |t| Watch::seek(&timeline, ps(t), falls);
    assert_eq!(at(0).next(), Some(ps(20)), "the rise at 10 is skipped");
    assert_eq!((at(10).changes, at(10).next()), (false, Some(ps(20))));
    assert_eq!((at(20).changes, at(20).next()), (true, Some(ps(40))));
    assert_eq!((at(40).changes, at(40).next()), (true, None));
}

#[test]
fn a_rising_filter_seeks_the_rise_after_the_timeline_falls_back() {
    let timeline = steps();
    let rises = |change: Change<bool>| change.to();
    assert_eq!(Watch::seek(&timeline, ps(15), rises).next(), Some(ps(30)));
    assert_eq!(Watch::seek(&timeline, ps(5), rises).next(), Some(ps(10)));
}

#[test]
fn a_filter_no_change_passes_schedules_nothing() {
    let timeline = steps();
    for t in 0..50 {
        let watch = Watch::seek(&timeline, ps(t), |_| false);
        assert_eq!((watch.changes, watch.next()), (false, None), "at {t} ps");
    }
}

#[test]
fn a_filter_on_a_timeline_that_cannot_seek_schedules_every_change() {
    let timeline = steps().map(|v| v);
    let at = |t| Watch::filtered(&timeline, ps(t), falls);
    assert_eq!(at(0).next(), Some(ps(10)), "the rise is scheduled");
    assert_eq!(
        (at(10).changes, at(10).next()),
        (false, Some(ps(20))),
        "and passes no filter"
    );
    assert_eq!((at(20).changes, at(20).next()), (true, Some(ps(30))));
    assert!(!at(0).changes, "nothing before the start");
    assert!(!timeline.value_at(ps(25)));
}

#[test]
#[expect(
    clippy::needless_borrow,
    reason = "the call as `#[model]` emits it: the borrow lets method resolution choose the search where the \
              timeline can seek"
)]
fn a_filtered_watch_searches_where_its_timeline_can_seek() {
    use super::{ChangeFilter as _, Filtered, SeekFilter as _};
    let (seek, map) = (steps(), steps().map(|v| v));
    let searched = (&Filtered(&seek)).watch(ps(0), falls);
    assert_eq!(searched, Watch::seek(&seek, ps(0), falls));
    let filtered = (&Filtered(&map)).watch(ps(0), falls);
    assert_eq!(filtered, Watch::filtered(&map, ps(0), falls));
    assert_ne!(
        searched, filtered,
        "the rise at 10 is scheduled only without a seek"
    );
}

#[test]
fn a_trigger_scheduled_again_to_the_same_entry_does_not_move() {
    use crate::SlotId;
    use crate::timer::TimerQueue;
    let mut timers = TimerQueue::of_model(false, (Vec::new(), vec![crate::timer::place(0)]));
    let slot = (SlotId::new(1), 0);
    let watch = Watch::seek(&steps(), ps(0), falls);
    assert!(
        timers.schedule_timeline(slot, ps(0), Some(watch)),
        "placed at 20"
    );
    assert!(
        !timers.schedule_timeline(slot, ps(0), Some(watch)),
        "the same entry again: no move"
    );
    assert_eq!(timers.timeline_entry(0), Some((ps(20), false)));
    let later = Watch::seek(&steps(), ps(20), falls);
    assert!(timers.schedule_timeline(slot, ps(20), Some(later)), "moved");
    assert_eq!(
        timers.timeline_entry(0),
        Some((ps(20), true)),
        "the fall at 20, which the trigger has not run for: decided to fire at 20"
    );
    assert!(
        timers.schedule_timeline(slot, ps(20), None),
        "a false guard: the entry goes"
    );
    assert!(
        !timers.schedule_timeline(slot, ps(20), None),
        "no entry to move"
    );
}
