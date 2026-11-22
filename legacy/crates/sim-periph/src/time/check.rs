//! Test helpers of the timeline contract, behind the dev-dependency feature `check`.
//!
//! No product build carries them. [`check_timeline`] and [`check_seek`] panic with the first defect, naming its
//! clause and instants; the anchoring functions give tests the anchored values the framework gives models,
//! [`driven`] the clock a producer of a frequency drives, [`stamp`] a stamp an action recorded, and [`first_set`]
//! a latch source's first set.

use sim_types::{Freq, Instant};

use super::clock::{Anchored, Clock, Continuous};
use super::counter::Counter;
use super::latch::LatchSource;
use super::stamp::{Moment, Stamp};
use super::timeline::{Seek, Timeline};

/// The number of reported changes the checks follow from `Instant::ZERO`.
const CHANGES: usize = 64;

/// The probe instants of a timeline: every reported change from `Instant::ZERO` on, up to [`CHANGES`] of them, and
/// between two reported changes `t` and `c` the instants `t + 1`, the quarter points, the midpoint, and `c - 1`;
/// after the last one, the same up to `Instant::MAX`.
fn probes<T: Timeline>(tl: &T) -> Vec<Instant> {
    let mut out = vec![Instant::ZERO];
    let mut t = Instant::ZERO;
    for _ in 0..CHANGES {
        let next = tl.next_change(t).filter(|&c| c > t);
        let (a, b) = (t.as_ps(), next.unwrap_or(Instant::MAX).as_ps());
        let span = b - a;
        out.extend(
            [
                a.saturating_add(1),
                a + span / 4,
                a + span / 2,
                a + span / 4 * 3,
                b - 1,
                b,
            ]
            .map(Instant::from_ps),
        );
        let Some(c) = next else { break };
        t = c;
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Checks the contract of `timeline-value-and-next-change-agree` at the probe instants.
///
/// The clauses: `next_change(t)` is after `t` ("after"), the value is constant from `t` up to `next_change(t)`
/// ("constant"), and with `None` it never changes after `t` ("never-changes"). A reported change at which the
/// value stays is allowed.
///
/// # Panics
/// At the first defect, with its clause and instants.
///
/// ```
/// use sim_periph::time::{Step, check::check_timeline};
/// use sim_types::Instant;
///
/// check_timeline(&Step::now(false).then_at(Instant::from_ps(100), true));
/// ```
pub fn check_timeline<T: Timeline>(tl: &T) {
    let probes = probes(tl);
    for &t in &probes {
        let (v, next) = (tl.value_at(t), tl.next_change(t));
        if let Some(c) = next {
            assert!(c > t, "after: next_change({t:?}) is {c:?}, not after it");
        }
        for &u in probes
            .iter()
            .filter(|&&u| u > t && next.is_none_or(|c| u < c))
        {
            if tl.value_at(u) != v {
                match next {
                    Some(c) => panic!(
                        "constant: the value at {u:?} differs from {t:?}, before next_change {c:?}"
                    ),
                    None => panic!(
                        "never-changes: next_change({t:?}) is None, and the value at {u:?} differs"
                    ),
                }
            }
        }
    }
}

/// Checks `seek_from` at the probe instants of [`check_timeline`], for each value seen there.
///
/// The clauses: `seek_from(t, v)` is at or after `t` and has the value `v` ("seek-value"), and no probe instant
/// between `t` and it has `v` ("seek-first").
///
/// # Panics
/// At the first defect, with its clause and instants.
///
/// ```
/// use sim_periph::time::{Step, check::check_seek};
/// use sim_types::Instant;
///
/// check_seek(&Step::now(false).then_at(Instant::from_ps(100), true));
/// ```
pub fn check_seek<T: Seek>(tl: &T) {
    let probes = probes(tl);
    let values: Vec<T::Value> = probes.iter().map(|&t| tl.value_at(t)).collect();
    let mut seen: Vec<&T::Value> = vec![];
    for v in &values {
        if !seen.contains(&v) {
            seen.push(v);
        }
    }
    for &t in &probes {
        for &v in &seen {
            let found = tl.seek_from(t, v.clone());
            if let Some(f) = found {
                assert!(
                    f >= t && tl.value_at(f) == *v,
                    "seek-value: seek_from({t:?}) gives {f:?}, before it or without the value"
                );
            }
            let first = probes
                .iter()
                .zip(&values)
                .find(|&(&u, w)| u >= t && *w == *v)
                .map(|(&u, _)| u);
            if let Some(u) = first.filter(|&u| found.is_none_or(|f| u < f)) {
                panic!("seek-first: seek_from({t:?}) gives {found:?}, but {u:?} has the value");
            }
        }
    }
}

/// The framework's first anchoring of a form, as a `#[continuous]` accessor gives it at the build.
///
/// ```
/// use sim_periph::time::{Clock, Timeline, check::anchor};
/// use sim_types::Instant;
///
/// let clock = anchor(Clock::root().divide(10));
/// assert_eq!(clock.next_change(Instant::ZERO), Some(Instant::from_ps(10)));
/// ```
#[must_use]
pub fn anchor<T: Continuous>(form: T) -> Anchored<T> {
    Anchored::first(form)
}

/// The framework's continuation at `at`: the recomputed `form` continued from the value before.
///
/// ```
/// use sim_periph::time::{Clock, Timeline, check::{anchor, continued}};
/// use sim_types::Instant;
///
/// // root / 10 to root / 20 at 25 ps: count 2 kept, 5 edges of the root into the new group of 20.
/// let clock = anchor(Clock::root().divide(10));
/// let slower = continued(&clock, Clock::root().divide(20), Instant::from_ps(25));
/// assert_eq!(slower.value_at(Instant::from_ps(25)), 2);
/// assert_eq!(slower.next_change(Instant::from_ps(25)), Some(Instant::from_ps(40)));
/// ```
#[must_use]
pub fn continued<T: Continuous>(previous: &Anchored<T>, form: T, at: Instant) -> Anchored<T> {
    Anchored::continued(form, &previous.carried(at), at)
}

/// `restart()` of an anchored clock at `at`.
///
/// ```
/// use sim_periph::time::{Clock, Timeline, check::{anchor, restart}};
/// use sim_types::Instant;
///
/// let clock = restart(&anchor(Clock::root().divide(10)), Instant::from_ps(25));
/// assert_eq!(clock.next_change(Instant::from_ps(25)), Some(Instant::from_ps(35)), "one full period later");
/// ```
#[must_use]
pub fn restart(clock: &Anchored<Clock>, at: Instant) -> Anchored<Clock> {
    clock.restart(at)
}

/// `load(v)` of an anchored counter at `at`.
///
/// ```
/// use sim_periph::time::{Clock, Counter, Timeline, check::{anchor, load}};
/// use sim_types::Instant;
///
/// let cnt = anchor(Counter::on(anchor(Clock::root().divide(10))).wrap(9));
/// let loaded = load(&cnt, Instant::from_ps(25), 7);
/// assert_eq!(loaded.value_at(Instant::from_ps(25)), 7);
/// assert_eq!(loaded.value_at(Instant::from_ps(30)), 8);
/// ```
#[must_use]
pub fn load(counter: &Anchored<Counter>, at: Instant, v: u32) -> Anchored<Counter> {
    counter.load(at, v)
}

/// The clock a producer of `freq` drives at `at` after `held`.
///
/// The rule of a clock source of `sim-machine`'s harness: `freq` edges per second of the root clock, continued from
/// `held`; `None` stops it with its count held; `Some` after a stopped clock restarts it at `at`, its next edge one
/// period later.
///
/// ```
/// use sim_periph::time::check::{anchor, driven};
/// use sim_periph::time::{Clock, ClockEnable, Timeline};
/// use sim_types::{Freq, Instant};
///
/// let stopped = anchor(Clock::root().gate(ClockEnable::Disabled));
/// let mhz = driven(&stopped, Freq::hz(1_000_000).ok(), Instant::from_ps(500));
/// assert_eq!(mhz.next_change(Instant::from_ps(500)), Some(Instant::from_ps(1_000_500)));
/// let off = driven(&mhz, None, Instant::from_ps(2_000_000));
/// assert_eq!(off.next_change(Instant::from_ps(2_000_000)), None);
/// ```
#[must_use]
pub fn driven(held: &Anchored<Clock>, freq: Option<Freq>, at: Instant) -> Anchored<Clock> {
    held.driven(freq, at)
}

/// A stamp an action recorded at `at` (as a handler at that instant records it), or one not recorded for `None`.
///
/// ```
/// use sim_periph::time::check::stamp;
/// use sim_types::Instant;
///
/// assert_eq!(*stamp(Some(Instant::from_ps(5))), Some(Instant::from_ps(5)));
/// assert_eq!(*stamp(None), None);
/// ```
#[must_use]
pub fn stamp(at: Option<Instant>) -> Stamp {
    let mut stamp = Stamp::default();
    if let Some(at) = at {
        sim_types::track::at(at, sim_types::track::order(), || stamp.record());
    }
    stamp
}

/// The instant of `source`'s first set at or after the open of `from`: the first instant at or after `from` at
/// which a latch over `source`, cleared before `from`, reads as set.
///
/// ```
/// use sim_periph::time::Step;
/// use sim_periph::time::check::{first_set, stamp};
/// use sim_types::Instant;
///
/// let ug = Step::events(&stamp(Some(Instant::from_ps(5))));
/// assert_eq!(first_set(&ug, Instant::from_ps(5)), Some(Instant::from_ps(5)));
/// assert_eq!(first_set(&ug, Instant::from_ps(6)), None);
/// ```
#[must_use]
pub fn first_set<S: LatchSource>(source: &S, from: Instant) -> Option<Instant> {
    source
        .first_set_from(Moment::open(from))
        .map(Moment::instant)
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
