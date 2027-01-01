//! A listed count that isn't one to one with the core's clock, read by the second function of a load
//! (specs/architecture/route.md, "The frameless helper"): the counter's window fills its page, so that the page's route is
//! the target's and not the shared one. The load answers the count at its instruction's first edge, whether the first
//! function or the second makes it.
//!
//! The cycles: the test's costs (main.rs, `cost`) at 160 MHz; the encodings follow DDI0553 rB.z, each at its
//! instruction.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Counted, MemoryView, Model, Shape, Target, View,
};
use sim::signal::Edges;
use sim::time::{Clock, Freq, Instant};
use sim_arch_armv8m::Armv8m;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash, Ram};

use crate::{B_SELF, CODE, RAM, run};

const COUNTER: u32 = 0x4000_0000;

/// A page of registers, callbacks both ways, no bytes.
struct Regs;

impl MemoryView for Regs {
    const SIZE: u32 = 0x400;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x400,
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

/// A flash, a RAM, and a counter with a model.
struct Board;

impl Chip for Board {
    type State = Edges;
    const TARGETS: &'static [Target<Edges>] = &[
        Target {
            base: CODE,
            shape: Shape::of::<Flash<0x400>>(),
            read: |_, view, access| sim::memory::read(&mut Flash::<0x400>, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut Flash::<0x400>, view, access, value)
            },
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<0x400>>(),
            read: |_, view, access| sim::memory::read(&mut Ram::<0x400>, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut Ram::<0x400>, view, access, value)
            },
        },
        Target {
            base: COUNTER,
            shape: Shape::of::<Regs>(),
            read: |edges, _, access| {
                Ok(u32::try_from(edges.count(access.instant())).expect("a short count"))
            },
            write: |_, _, _, _| Ok(()),
        },
    ];
    const MODELS: &'static [Model<Edges>] = &[Model {
        target: COUNTER,
        wake: |_, _, _| {},
    }];
    const COUNTS: &'static [Counted<Edges>] = &[Counted {
        target: COUNTER,
        edges: |edges| edges,
    }];
}

/// `MOVS r0, #1` (T1, §C2.4.119), Alu 1, and four `LDR` of the counter into r1, r3, r4, and r5 (T1, §C2.4.78), Load 3: at
/// the core's edges 1, 4, 7, and 10. A count of 320 MHz from instant 0 has two edges a cycle, so it is twice each, and a
/// cycle too early or too late is 2 off.
#[test]
fn a_count_at_twice_the_core_s_clock_is_that_of_each_load_s_first_edge() {
    const { assert!(Bus::<Board>::reads_by_call::<2>()) };
    let freq = Freq::from_hz(320_000_000).expect("a frequency");
    let zero = Instant::from_ps(0);
    let mut bus = Bus::<Board>::new(Edges::new(Clock::new(freq, zero), zero));
    let program = [0x2001, 0x6811, 0x6813, 0x6814, 0x6815, B_SELF];
    let bytes = program.map(u16::to_le_bytes).concat();
    bus.view_mut(CODE).expect("the flash has bytes")[..bytes.len()].copy_from_slice(&bytes);
    let mut core = crate::timed_on(bus, &[(access!(r[2]), COUNTER)]);
    let mut translator = Translator::<Armv8m, Board>::new().expect("the translator builds");
    run(&mut translator, &mut core, 200);
    let r = core.state().r;
    assert_eq!([r[1], r[3], r[4], r[5]], [2, 8, 14, 20]);
}
