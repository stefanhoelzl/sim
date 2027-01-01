//! A slot at the last instant that an `Instant` holds (specs/architecture/agenda.md, "Limits"): it reads back as empty,
//! and its model never wakes, beside a slot one picosecond earlier, which does.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Model, Shape, Target, Transfer, View,
    Width,
};
use sim::time::Instant;

/// The model: whether it was told a wake-up at its last write that its view then showed, and its wake-ups' instants.
#[derive(Clone, Debug, Default, PartialEq)]
struct Alarm {
    shown: Vec<Option<Instant>>,
    woken: Vec<Instant>,
}

impl MemoryView for Alarm {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }

    /// Sets the slot `value` picoseconds before the last instant.
    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        _: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.wake_at(Some(before_the_last(value)));
        self.shown.push(view.wake());
        Ok(())
    }
}

/// The instant `ps` picoseconds before the last.
fn before_the_last(ps: u32) -> Instant {
    Instant::from_ps(Instant::MAX.as_ps() - u64::from(ps))
}

struct Board;

impl Chip for Board {
    type State = Alarm;
    const TARGETS: &'static [Target<Alarm>] = &[Target {
        base: 0,
        shape: Shape::of::<Alarm>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }];
    const MODELS: &'static [Model<Alarm>] = &[Model {
        target: 0,
        wake: |alarm, _, at| alarm.woken.push(at),
    }];
}

/// What the view showed after the slot was set `ps` picoseconds before the last instant, the head then, and the instants
/// of the wake-ups through the last instant.
fn set(ps: u32) -> (Vec<Option<Instant>>, Option<Instant>, Vec<Instant>) {
    let mut bus = Bus::<Board>::new(Alarm::default());
    let word = Transfer::new(0, Width::W32).expect("an aligned word");
    bus.write(word, ps, || Instant::from_ps(0))
        .expect("the register takes the write");
    let head = bus.head();
    bus.wake(Instant::MAX);
    let Alarm { shown, woken } = bus.state().clone();
    (shown, head, woken)
}

#[test]
fn a_wake_up_at_the_last_instant_never_comes_and_the_view_shows_none() {
    assert_eq!(set(0), (vec![None], None, vec![]));
    let at = before_the_last(1);
    assert_eq!(set(1), (vec![Some(at)], Some(at), vec![at]));
}

/// The view of a model's unit test shows what the bus's does.
#[test]
fn a_test_s_view_shows_no_wake_up_at_the_last_instant() {
    let (mut bytes, mut slot) = ([0; 4], None);
    let mut view = View::with_wake(&mut bytes, &mut slot);
    view.wake_at(Some(Instant::MAX));
    assert_eq!(view.wake(), None);
    view.wake_at(Some(before_the_last(1)));
    assert_eq!(view.wake(), Some(before_the_last(1)));
    view.wake_at(None);
    assert_eq!(view.wake(), None);
}
