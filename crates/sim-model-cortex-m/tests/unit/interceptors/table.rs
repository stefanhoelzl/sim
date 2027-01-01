//! The page table that the engine's helpers read by a pointer (`table-is-the-bus-s`,
//! specs/architecture/access-site.md, "Invariants not enforced by types"), wherever a run may change it: a callback
//! that releases a range, whose run goes on; an `STM` whose first word sets a second range and whose others go on in the
//! cold copy; a bus dropped, and another run on the same translator; a clone; two buses in turns on one translator; and
//! two translators on one bus. An access of a range calls the interceptor once, and one beside it, on a page of its own,
//! never; each test counts the calls by hand. `./x memcheck` runs them too.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use sim::memory::{
    Access, AddressRange, Bus, BusFault, CallbackRange, Chip, Interceptor, Master, MemoryView,
    Shape, Target, View,
};
use sim::time::{CoreClock, CycleAt, CycleCount, Cycles1};
use sim::{Budget, CoreState};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, PriorityBits};
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::{Flash as Rom, Ram};

use super::{OTHER, SMALL, cycle};
use crate::agenda::{ldr, mov32, str};
use crate::{BKPT, PS_PER_CYCLE, clock};

/// The code; and the registers, right before the small RAM, so that an `STM` runs on from the last one into it.
const CODE: u32 = 0x0800_0000;
const REGISTERS: u32 = SMALL - 0x10;

/// A write of an address to `DROP` releases the range of the 8 bytes there, both ways, in the callback; one to `SET`
/// sets it.
const DROP: u32 = 0x8;
const SET: u32 = 0xC;

/// The master's registers, callbacks over `BACKED` bytes: with none an access of them answers on the quick path, which
/// leaves the end of the run that a set makes to a cold function; with some it takes the general path.
struct Registers<const BACKED: u32>;

impl<const BACKED: u32> MemoryView for Registers<BACKED> {
    const SIZE: u32 = 0x10;
    const BACKED: u32 = BACKED;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x10,
        read: true,
        write: true,
    }];

    /// A read sets the range of the 8 bytes past the registers.
    fn read(&mut self, view: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        view.intercept(range(SMALL));
        Ok(0)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        match access.offset() {
            DROP => view.release(range(value)),
            SET => view.intercept(range(value)),
            _ => return Err(BusFault::new()),
        }
        Ok(())
    }
}

/// The range of the 8 bytes at `start`, both ways.
fn range(start: u32) -> AddressRange {
    AddressRange {
        start: start.into(),
        end: u64::from(start) + 8,
        read: true,
        write: true,
    }
}

/// A page of registers with no bytes, each a callback, so that every access of them takes the helper.
struct Callbacks;

impl MemoryView for Callbacks {
    const SIZE: u32 = 0x400;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x400,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}

/// The target of the model `$model`, which has no state, at `$base`.
macro_rules! target {
    ($base:expr, $model:expr, $shape:ty) => {
        Target {
            base: $base,
            shape: Shape::of::<$shape>(),
            read: |_, view, access| sim::memory::read(&mut $model, view, access),
            write: |_, view, access, value| sim::memory::write(&mut $model, view, access, value),
        }
    };
}

/// The master of both chips, which never wakes, and its interceptor, which counts its calls in the chip's state.
const MASTERS: &[Master<u32>] = &[Master {
    target: REGISTERS,
    wake: |_, _, _| None,
    answer: |_, _, _, _| None,
}];
const INTERCEPTORS: &[Interceptor<u32>] = &[Interceptor {
    target: REGISTERS,
    catch_up: |called, _, _| *called += 1,
}];

/// The chip of two small RAMs.
struct Marks;

impl Chip for Marks {
    type State = u32;
    const TARGETS: &'static [Target<u32>] = &[
        target!(CODE, Rom::<0x1000>, Rom<0x1000>),
        target!(REGISTERS, Registers::<0>, Registers<0>),
        target!(SMALL, Ram::<0x400>, Ram<0x400>),
        target!(OTHER, Ram::<0x400>, Ram<0x400>),
    ];
    const MASTERS: &'static [Master<u32>] = MASTERS;
    const INTERCEPTORS: &'static [Interceptor<u32>] = INTERCEPTORS;
}

/// The chip whose master's registers lie over `BACKED` bytes, with [`Callbacks`] right after them.
struct Beside<const BACKED: u32>;

impl<const BACKED: u32> Chip for Beside<BACKED> {
    type State = u32;
    const TARGETS: &'static [Target<u32>] = &[
        target!(CODE, Rom::<0x1000>, Rom<0x1000>),
        target!(REGISTERS, Registers::<BACKED>, Registers<BACKED>),
        target!(SMALL, Callbacks, Callbacks),
    ];
    const MASTERS: &'static [Master<u32>] = MASTERS;
    const INTERCEPTORS: &'static [Interceptor<u32>] = INTERCEPTORS;
}

/// The registers of every program: r4 the master's, r5 and r6 a word of each RAM, r7 the master's `SET`; r0 to r3 are what
/// an `STM` stores, the first `SET`'s.
const REGS: [(usize, u32); 8] = [
    (0, SMALL),
    (1, 0x11),
    (2, 0x22),
    (3, 0x33),
    (4, REGISTERS),
    (5, SMALL),
    (6, OTHER),
    (7, REGISTERS + SET),
];

/// Sets and releases of the range at r5 and at r6; loads of each, into r0, so that an `STM` comes before them.
const fn set(register: u16) -> u16 {
    str(register, 4, 0xC)
}
const fn dropped(register: u16) -> u16 {
    str(register, 4, 0x8)
}
const fn load(register: u16) -> u16 {
    ldr(0, register, 0)
}

/// `STM r7!, {r0-r3}` (T1, §C2.4.181), and `LDM r7!, {r0-r3}` (T1, §C2.4.72).
const STM: u16 = 0xC70F;
const LDM: u16 = 0xCF0F;

/// The bus with each program of `programs` at its number of 0x100 bytes, a halt after it.
fn made<C: Chip<State = u32>>(programs: &[&[u16]]) -> Bus<C> {
    let mut bus = Bus::<C>::new(0);
    let code = bus.view_mut(CODE).expect("the code has bytes");
    for (n, program) in programs.iter().enumerate() {
        let halted = program.iter().chain(&[BKPT]);
        let bytes: Vec<u8> = halted.flat_map(|half| half.to_le_bytes()).collect();
        code[0x100 * n..][..bytes.len()].copy_from_slice(&bytes);
    }
    bus
}

fn bus(programs: &[&[u16]]) -> TrackedBus<Marks> {
    TrackedBus::new(made(programs))
}

fn translator<C: Chip<State = u32>>() -> Translator<Armv8m, C> {
    Translator::new().expect("the translator builds")
}

/// Runs the program `n` of `bus` to its halt on a new core, from the cycle `from` on: the interceptor's calls in it.
fn calls<C: Chip<State = u32>>(
    translator: &mut Translator<Armv8m, C>,
    bus: &mut TrackedBus<C>,
    (n, from): (u32, u64),
) -> u32 {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let mut arch = Armv8m::new(config, |_| Cycles1::ONE).expect("a valid configuration");
    let state = arch.state_mut();
    (state.t, state.halting_debug, state.pc) = (1, 1, CODE + 0x100 * n);
    for (register, value) in REGS {
        state.r[register] = value;
    }
    let mut core = Core::new(arch);
    let before = *bus.bus().state();
    let mut now = from;
    loop {
        let end = bus.wake(cycle(now), cycle(from + 100));
        let budget = Budget {
            clock: CoreClock::new(clock().value()),
            first: CycleAt::new(now),
            cycles: CycleCount::new(end.as_ps() / PS_PER_CYCLE - now),
        };
        let progress = translator.run(&mut core, bus, budget);
        now += progress.cycles.get();
        if let CoreState::Stopped { .. } = progress.core {
            return *bus.bus().state() - before;
        }
        assert!(now < from + 100, "a halt");
    }
}

/// The words of the small RAM from its start.
fn words(bus: &TrackedBus<Marks>) -> [u32; 3] {
    let bytes = bus.bus().view(SMALL).expect("the RAM has bytes");
    [0, 4, 8].map(|at| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes")))
}

/// Two ranges on a page each, then a release of one in a callback, whose run goes on: the loads and stores after it, through
/// the helpers, call the interceptor for the other alone. Before each callback of the master while a range stands comes a
/// call too: at the second set and at the release.
#[test]
fn after_a_release_in_a_callback_the_run_s_accesses_meet_the_ranges_left() {
    // LDR r0, [r5]; LDR r0, [r6]; STR r1, [r5]; LDR r0, [r5].
    let accesses = [load(5), load(6), str(1, 5, 0), load(5)];
    let of = |release: u16| {
        let program = [&[set(5), set(6), release], &accesses[..]].concat();
        let mut bus = bus(&[&program]);
        let called = calls(&mut translator(), &mut bus, (0, 0));
        assert_eq!(words(&bus), [0x11, 0, 0]);
        called
    };
    // NOP (T1, §C2.4.133).
    assert_eq!(of(0xBF00), 1 + 4);
    assert_eq!(of(dropped(5)), 2 + 1);
    assert_eq!(of(dropped(6)), 2 + 3);
}

/// The first word of an `STM` sets a second range, on a page with none; two of its other words lie in it and one past it,
/// in the cold copy that the end of the run leaves for. The first range, of the other small RAM, keeps the generated code
/// from serving any of them.
#[test]
fn the_other_words_of_an_stm_meet_the_range_that_its_first_word_set() {
    let mut bus = bus(&[&[set(6), STM]]);
    assert_eq!(calls(&mut translator(), &mut bus, (0, 0)), 1 + 2);
    assert_eq!(words(&bus), [0x11, 0x22, 0x33]);
}

/// The same where the `STM`'s range is the first one of the bus, whose table is new: its other words are served in the
/// generated code, whose limits are the run's start's, and the next instruction meets the range.
#[test]
fn the_instruction_after_an_stm_that_set_the_first_range_meets_it() {
    let mut bus = bus(&[&[STM, load(5), load(6)]]);
    assert_eq!(calls(&mut translator(), &mut bus, (0, 0)), 1);
    assert_eq!(words(&bus), [0x11, 0x22, 0x33]);
}

/// The first word of an `STM` or an `LDM` sets the first range of the bus, which gives it another table, over registers of
/// another target: its two other words there, whose helpers come after it in the same run, call the interceptor, and
/// the last one past the range doesn't. The access that sets the range leaves the quick path where the master's registers
/// back no bytes, and never takes it where they back some.
fn the_other_words_meet_the_first_range<const BACKED: u32>() {
    for several in [STM, LDM] {
        let mut bus = TrackedBus::new(made::<Beside<BACKED>>(&[&[several]]));
        let called = calls(&mut translator(), &mut bus, (0, 0));
        assert_eq!(called, 2, "{several:#x}");
    }
}

#[test]
fn the_other_words_of_an_stm_or_an_ldm_meet_the_first_range_that_its_first_word_set() {
    the_other_words_meet_the_first_range::<0>();
}

#[test]
fn the_other_words_meet_the_first_range_that_an_access_of_the_general_path_set() {
    the_other_words_meet_the_first_range::<0x10>();
}

/// A page that no window touches is marked too where a range touches it: a load and a store there call the interceptor
/// before they fault.
#[test]
fn an_access_of_a_range_in_no_window_calls_the_interceptor() {
    const NOWHERE: u32 = 0x3000_0000;
    // STR r0, [r4, #SET]; LDR r0, [r0], or STR r0, [r0].
    for access in [ldr(0, 0, 0), str(0, 0, 0)] {
        let called = |r0| {
            let program = [&mov32(0, r0)[..], &[set(0), access]].concat();
            calls(&mut translator(), &mut bus(&[&program]), (0, 0))
        };
        assert_eq!(called(NOWHERE), 1, "{access:#x}");
    }
}

/// A bus with a table of its own is dropped, which unmaps it, and the translator runs another, with no range, with one, and
/// a clone of it: each run reads its own bus's table.
#[test]
fn after_a_bus_is_dropped_its_translator_reads_the_next_one_s_table() {
    let mut translator = translator();
    let programs: [&[u16]; 2] = [
        &[set(5), load(5), load(6)],
        &[load(5), load(6), str(1, 6, 0)],
    ];
    let mut first = bus(&programs);
    assert_eq!(calls(&mut translator, &mut first, (0, 0)), 1);
    drop(first);
    let mut second = bus(&programs);
    assert_eq!(calls(&mut translator, &mut second, (1, 0)), 0);
    assert_eq!(calls(&mut translator, &mut second, (0, 100)), 1);
    let mut clone = TrackedBus::new(second.bus().clone());
    drop(second);
    assert_eq!(calls(&mut translator, &mut clone, (1, 200)), 1);
    // Host code puts another bus in its place, which drops it.
    *clone.bus_mut() = made(&programs);
    assert_eq!(calls(&mut translator, &mut clone, (1, 0)), 0);
}

/// Two buses in turns on one translator, each with a range of its own: one at the first RAM, one at the second.
#[test]
fn two_buses_in_turns_on_one_translator_keep_their_tables() {
    let mut translator = translator();
    // LDR r0, [r5]; LDR r0, [r6]; LDR r0, [r6].
    let looks = [load(5), load(6), load(6)];
    let mut buses = [5, 6].map(|register| bus(&[&[set(register)], &looks, &[dropped(5)]]));
    for (bus, called) in buses.iter_mut().zip([0, 0]) {
        assert_eq!(calls(&mut translator, bus, (0, 0)), called);
    }
    for turn in 1..4 {
        let got = buses
            .each_mut()
            .map(|bus| calls(&mut translator, bus, (1, 100 * turn)));
        assert_eq!(got, [1, 2], "turn {turn}");
    }
    // Both release the range at the first RAM, which the second bus doesn't have.
    let got = buses
        .each_mut()
        .map(|bus| [(2, 400), (1, 500)].map(|run| calls(&mut translator, bus, run)));
    assert_eq!(got, [[1, 0], [1, 2]]);
}

/// Two translators on one bus: the one that ran before the first range reads the new table at its next run, and after a
/// release by the other the table without it.
#[test]
fn two_translators_on_one_bus_read_the_table_as_the_other_left_it() {
    let [mut one, mut two] = [(); 2].map(|()| translator());
    let looks = [load(5), load(6), str(1, 6, 0)];
    let mut bus = bus(&[&looks, &[set(5)], &[set(6)], &[dropped(5)]]);
    let mut from = 0;
    let mut run = |translator: &mut Translator<Armv8m, Marks>, n| {
        from += 100;
        calls(translator, &mut bus, (n, from))
    };
    assert_eq!([run(&mut one, 0), run(&mut two, 0)], [0, 0]);
    // The other sets the first range, whose table is new, and then a second one.
    assert_eq!(
        [run(&mut two, 1), run(&mut one, 0), run(&mut two, 0)],
        [0, 1, 1]
    );
    assert_eq!(
        [run(&mut two, 2), run(&mut one, 0), run(&mut two, 0)],
        [1, 3, 3]
    );
    assert_eq!(
        [run(&mut two, 3), run(&mut one, 0), run(&mut two, 0)],
        [1, 2, 2]
    );
}
