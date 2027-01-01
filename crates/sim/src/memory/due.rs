//! Who is due, on the private items that tell it (specs/architecture/agenda.md, "One loop of wake-ups"): the models of
//! an instant without its masters, and how far the wake-ups went on a bus that has none to make.

use super::agenda::Agenda;
use super::intercept::tests::IDLE;
use super::table::Table;
use super::{
    Access, Bus, BusFault, CallbackRange, Chip, Master, MemoryView, Model, Shape, Target, View,
    WakeUntil, model_at,
};
use crate::time::Instant;

/// A word of plain bytes.
struct Word;

impl MemoryView for Word {
    const SIZE: u32 = 4;
    const BACKED: u32 = 4;
    const RANGES: &'static [CallbackRange] = &[];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The word at `base`.
const fn word(base: u32) -> Target<()> {
    Target {
        base,
        shape: Shape::of::<Word>(),
        read: |(), view, access| super::read(&mut Word, view, access),
        write: |(), view, access, value| super::write(&mut Word, view, access, value),
    }
}

/// A chip of one model, slot 0, and one master, slot 1.
struct Both;

impl Chip for Both {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[word(0x100), word(0x400)];
    const MODELS: &'static [Model<()>] = &[Model {
        target: 0x100,
        wake: |(), _, _| {},
    }];
    const MASTERS: &'static [Master<()>] = &[IDLE];
}

const AT: Instant = Instant::from_ps(100);

/// The models due at an instant are those of the chip's list: not its first master, whose slot follows the last
/// model's. Taken for a model, it would be due again and again.
#[test]
fn a_master_due_at_an_instant_is_no_model_due_there() {
    let mut agenda = Agenda::new(2, Table::of::<Both>());
    agenda.slots().set(1, Some(AT));
    assert_eq!(model_at::<Both>(&agenda, AT), None);
    agenda.slots().set(0, Some(AT));
    assert_eq!(model_at::<Both>(&agenda, AT), Some(0));
}

/// Over a region shorter than the layout, a bug of sim (`region-is-the-layout`), the bus wakes nothing and answers the
/// instant it was asked for, as where nothing is due.
#[test]
fn the_wake_ups_over_a_region_shorter_than_the_layout_reach_their_bound() {
    let mut bus = Bus::<Both>::new(());
    bus.agenda.slots().set(0, Some(AT));
    bus.region = Box::new([0; 3]);
    let reached = bus.wake_each(Instant::from_ps(300), WakeUntil::Due, |_| {});
    assert_eq!((reached, bus.head()), (Instant::from_ps(300), Some(AT)));
}
