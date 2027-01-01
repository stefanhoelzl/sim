//! Who is due, on the private items that tell it (specs/architecture/masters.md, "One loop of wake-ups"): the models of
//! an instant without its masters, and how far the wake-ups went on a bus that has none to make.

use super::agenda::Agenda;
use super::intercept::tests::IDLE;
use super::table::Table;
use super::{
    Access, Bus, BusFault, CallbackRange, Chip, Master, MemoryView, Model, Shape, Target, Transfer,
    View, WakeUntil, Width, model_at,
};
use crate::time::Instant;

/// A word of plain bytes, then a word whose callbacks refuse every access.
struct Word;

impl MemoryView for Word {
    const SIZE: u32 = 8;
    const BACKED: u32 = 8;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 4,
        end: 8,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// A chip of one model, slot 0, and one master, slot 1.
struct Both;

impl Chip for Both {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[
        Target {
            base: 0x100,
            shape: Shape::of::<Word>(),
            read: |(), view, access| super::read(&mut Word, view, access),
            write: |(), view, access, value| super::write(&mut Word, view, access, value),
        },
        Target {
            base: 0x400,
            shape: Shape::of::<Word>(),
            read: |(), view, access| super::read(&mut Word, view, access),
            write: |(), view, access, value| super::write(&mut Word, view, access, value),
        },
    ];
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
    let reached = bus.wake_each(Instant::from_ps(300), WakeUntil::Due, drop);
    assert_eq!((reached, bus.head()), (Instant::from_ps(300), Some(AT)));
}

/// Over the whole region the bus wakes the model due, and the chip's words are what the two tests above take them
/// for: plain bytes that keep a write, and a word that refuses.
#[test]
fn over_the_whole_region_the_model_due_wakes_and_the_words_answer() {
    let mut bus = Bus::<Both>::new(());
    bus.agenda.slots().set(0, Some(AT));
    let reached = bus.wake_each(Instant::from_ps(300), WakeUntil::Due, drop);
    assert_eq!((reached, bus.head()), (Instant::from_ps(300), None));
    for base in [0x100, 0x400] {
        let plain = Transfer::new(base, Width::W32).expect("an aligned word");
        let refused = Transfer::new(base + 4, Width::W32).expect("an aligned word");
        assert_eq!(bus.write(plain, 5, || AT).map(|_| ()), Ok(()));
        assert_eq!(bus.read(plain, || AT).map(|(value, _)| value), Ok(5));
        assert_eq!(
            bus.write(refused, 5, || AT).map(|_| ()),
            Err(BusFault::new())
        );
        assert_eq!(
            bus.read(refused, || AT).map(|(value, _)| value),
            Err(BusFault::new())
        );
    }
}
