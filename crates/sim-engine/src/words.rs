//! Tests of the context's limits on a chip that lists an interceptor (specs/architecture/access-site.md, "The limits of
//! a chip that lists an interceptor"; `limits-below-the-ranges`, `limits-inside-the-memory`): the words a run finds
//! after a set, a release, a lowering, another bus, and a clone, and the routines' words of each direction. The chip has
//! two RAMs of 64 KiB and a flash, its memories, and two small RAMs; its master sets and releases ranges in wake-ups
//! between runs, with no change of the code's key.

use sim::memory::{
    Access, AddressRange, BusFault, CallbackRange, Interceptor, Master, MemoryView, Shape, Target,
    Transfer, View, Width,
};
use sim::time::{Clock, CoreClock, CycleAt, Cycles1, Freq, Instant};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, PriorityBits};
use sim_model_bench::memory::{Flash, Ram};

use super::*;

const FLASH: u32 = 0x0800_0000;
const RAM: u32 = 0x2000_0000;
const SECOND: u32 = 0x3000_0000;
const SMALL: u32 = 0x4000_0000;
const OTHER: u32 = 0x4000_1000;
const DMA: u32 = 0x5000_0000;

/// The bytes of each memory.
const LEN: u32 = 0x1_0000;

/// What the master does at a wake-up.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Set(AddressRange),
    Release(AddressRange),
}

/// The registers of the master, which a write wakes at its instant.
struct Registers;

impl MemoryView for Registers {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        view.wake_at(Some(access.instant().into()));
        Ok(())
    }
}

/// The target at `base` of the model `M` of no state.
const fn target<M: MemoryView + Default>(base: u32) -> Target<Vec<Act>> {
    Target {
        base,
        shape: Shape::of::<M>(),
        read: |_, view, access| sim::memory::read(&mut M::default(), view, access),
        write: |_, view, access, value| sim::memory::write(&mut M::default(), view, access, value),
    }
}

/// The chip; its state, what the master has left to do, one act a wake-up, each a picosecond after the last.
struct Board;

impl Chip for Board {
    type State = Vec<Act>;
    const TARGETS: &'static [Target<Vec<Act>>] = &[
        target::<Flash<LEN>>(FLASH),
        target::<Ram<LEN>>(RAM),
        target::<Ram<LEN>>(SECOND),
        target::<Ram<0x400>>(SMALL),
        target::<Ram<0x400>>(OTHER),
        Target {
            base: DMA,
            shape: Shape::of::<Registers>(),
            read: |_, view, access| sim::memory::read(&mut Registers, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Registers, view, access, value),
        },
    ];
    const MASTERS: &'static [Master<Vec<Act>>] = &[Master {
        target: DMA,
        wake: |acts, view, now| {
            match acts.remove(0) {
                Act::Set(range) => view.intercept(range),
                Act::Release(range) => view.release(range),
            }
            let next = Instant::from_ps(now.as_ps() + 1);
            view.wake_at((!acts.is_empty()).then_some(next));
            None
        },
        answer: |_, _, _, _| None,
    }];
    const INTERCEPTORS: &'static [Interceptor<Vec<Act>>] = &[Interceptor {
        target: DMA,
        catch_up: |_, _, _| {},
    }];
}

/// A bus whose master does `acts`, one at each picosecond from 0 on; `B .` (T2, §C2.4.19) at the start of the flash and
/// at 0x200 of the first RAM.
fn bus(acts: &[Act]) -> TrackedBus<Board> {
    let mut bus = Bus::<Board>::new(acts.to_vec());
    for (base, at) in [(FLASH, 0), (RAM, 0x200)] {
        let bytes = bus.view_mut(base).expect("a memory has bytes");
        bytes[at..at + 2].copy_from_slice(&0xE7FE_u16.to_le_bytes());
    }
    if !acts.is_empty() {
        let start = Transfer::new(DMA, Width::W32).expect("an aligned word");
        bus.write(start, 0, || Instant::from_ps(0))
            .expect("a register");
    }
    TrackedBus::new(bus)
}

fn translator() -> Translator<Armv8m, Board> {
    Translator::new().expect("the translator builds")
}

/// The words of a memory of `bytes` free bytes: the offset below which each width, and a frame, lies wholly in them.
const fn of(bytes: u32) -> [u32; 4] {
    [
        bytes,
        bytes.saturating_sub(1),
        bytes.saturating_sub(3),
        bytes.saturating_sub(31),
    ]
}

/// What a run of a cycle at `pc` finds in the context, after the wake-ups up to `at`: the limits of the RAMs and the
/// flash, for reads and for writes, and the routines' addresses, the loads' and the stores'.
fn run(
    translator: &mut Translator<Armv8m, Board>,
    bus: &mut TrackedBus<Board>,
    (at, pc): (u64, u32),
) -> ([[[u32; 4]; 2]; 3], [[u64; 3]; 2]) {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let mut arch = Armv8m::new(config, |_| Cycles1::ONE).expect("a valid configuration");
    (arch.state_mut().t, arch.state_mut().pc) = (1, pc);
    let mut core = Core::new(arch);
    let _ = bus.wake(Instant::from_ps(at), Instant::MAX);
    let freq = Freq::from_hz(160_000_000).expect("160 MHz is a frequency");
    let budget = Budget {
        clock: CoreClock::new(Clock::new(freq, Instant::from_ps(0))),
        first: CycleAt::ZERO,
        cycles: CycleCount::new(1),
    };
    let progress = translator.run(&mut core, bus, budget);
    assert_eq!(progress.core, CoreState::Running);
    let context = translator.engine.stack.context();
    let limits = [0, 1, 2].map(|k| context.limits[k]);
    let routines = [0, 3].map(|first| [0, 1, 2].map(|w| context.routines[first + w]));
    (limits, routines)
}

fn range(base: u32, len: u32, read: bool) -> AddressRange {
    AddressRange {
        start: base.into(),
        end: u64::from(base) + u64::from(len),
        read,
        write: true,
    }
}

/// The limits with nothing set and no code in a RAM: every byte, but for the flash's writes, which are a callback.
const OPEN: [[[u32; 4]; 2]; 3] = [[of(LEN); 2], [of(LEN); 2], [of(LEN), of(0)]];

/// Each memory of the chip answers through its functions, the flash ignoring a write; the registers answer no read.
#[test]
fn the_chip_s_targets_answer_through_the_bus() {
    let mut bus = Bus::<Board>::new(vec![]);
    let at = || Instant::from_ps(0);
    let word = |addr| Transfer::new(addr, Width::W32).expect("an aligned word");
    for base in [FLASH, RAM, SECOND, SMALL, OTHER] {
        bus.write(word(base), 7, at).expect("a memory");
        let stored = if base == FLASH { 0 } else { 7 };
        assert_eq!(bus.read(word(base), at).map(|(value, _)| value), Ok(stored));
    }
    assert_eq!(bus.read(word(DMA), at), Err(BusFault::new()));
    // The description is made at run time too, as the coverage counts it.
    assert_eq!(target::<Ram<4>>(0x10).base, 0x10);
}

/// The memories in the order of the words: the RAMs, then the flash.
#[test]
fn the_words_are_the_memories_ends_with_no_range() {
    let bases: Vec<u32> = translator()
        .engine
        .chipset
        .map
        .memories
        .iter()
        .map(|m| m.base)
        .collect();
    assert_eq!(bases, [RAM, SECOND, FLASH]);
    assert_eq!(run(&mut translator(), &mut bus(&[]), (0, FLASH)).0, OPEN);
}

/// Each limit falls to the start of a range of its memory and direction, and rises again at the release: of the RAM an
/// output's both, of the second an input's writes alone; the flash's writes stay at 0.
#[test]
fn a_set_lowers_the_words_of_its_memory_and_direction_until_the_release() {
    let (output, input) = (
        range(RAM + 0x100, 64, true),
        range(SECOND + 0x40, 64, false),
    );
    let whole = range(FLASH, LEN, false);
    let acts = [
        Act::Set(output),
        Act::Set(input),
        Act::Set(whole),
        Act::Release(output),
        Act::Release(input),
    ];
    let (mut translator, mut bus) = (translator(), bus(&acts));
    let mut expected = OPEN;
    for (at, k, words) in [
        (0, 0, [of(0x100); 2]),
        (1, 1, [of(LEN), of(0x40)]),
        (2, 2, [of(LEN), of(0)]),
        (3, 0, [of(LEN); 2]),
        (4, 1, [of(LEN); 2]),
    ] {
        expected[k] = words;
        let found = run(&mut translator, &mut bus, (at, FLASH)).0;
        assert_eq!(found, expected, "after act {at}");
    }
    assert_eq!(translator.engine.stats.flushes, 0, "a set flushes nothing");
}

/// A range that starts nearer to the memory's start than an access is long leaves no offset for it.
#[test]
fn a_range_near_the_start_leaves_no_offset_for_a_wide_access() {
    for (free, words) in [
        (0, [0; 4]),
        (2, [2, 1, 0, 0]),
        (31, [31, 30, 28, 0]),
        (32, [32, 31, 29, 1]),
    ] {
        let mut bus = bus(&[Act::Set(range(RAM + free, 4, true))]);
        let found = run(&mut translator(), &mut bus, (0, FLASH)).0;
        assert_eq!(found[0], [words; 2], "{free} free bytes");
    }
}

/// Code translated in a run lowers the writes' word in that run, never above a range that stands; the release raises it
/// to the code, not past it. Reads go on past the code.
#[test]
fn a_lowering_keeps_the_ranges_bound_and_a_release_the_code_s() {
    let (low, high) = (range(RAM + 0x100, 64, true), range(RAM + 0x300, 64, true));
    for (range, writes) in [(low, 0x100), (high, 0x200)] {
        let acts = [Act::Set(range), Act::Release(range)];
        let (mut translator, mut bus) = (translator(), bus(&acts));
        let free = u32::try_from(range.start).expect("an address") - RAM;
        let lowered = run(&mut translator, &mut bus, (0, RAM + 0x200)).0[0];
        assert_eq!(lowered, [of(free), of(writes)]);
        assert_eq!(translator.engine.stats.flushes, 1, "the lowering's");
        let released = run(&mut translator, &mut bus, (1, RAM + 0x200)).0[0];
        assert_eq!(released, [of(LEN), of(0x200)]);
        assert_eq!(translator.engine.stats.flushes, 1);
    }
}

/// A run on another bus finds that one's limits, also where both changed as often; a run on the first again its own; a
/// clone has the ranges of its original, and follows its own changes.
#[test]
fn each_run_finds_the_words_of_its_own_bus() {
    let (near, far) = (range(RAM + 0x100, 64, true), range(RAM + 0x300, 64, true));
    let mut translator = translator();
    let mut one = bus(&[Act::Set(near), Act::Release(near)]);
    let mut other = bus(&[Act::Set(far)]);
    let mut first = |bus: &mut TrackedBus<Board>, at| run(&mut translator, bus, (at, FLASH)).0[0];
    assert_eq!(first(&mut one, 0), [of(0x100); 2]);
    assert_eq!(first(&mut other, 0), [of(0x300); 2]);
    assert_eq!(first(&mut one, 0), [of(0x100); 2]);
    let mut clone = one.clone();
    assert_eq!(first(&mut clone, 0), [of(0x100); 2]);
    assert_eq!(first(&mut one, 1), [of(LEN); 2]);
    assert_eq!(first(&mut clone, 0), [of(0x100); 2]);
}

/// Two translators of one bus each follow its changes at their own runs.
#[test]
fn each_translator_of_a_bus_follows_its_changes() {
    let near = range(RAM + 0x100, 64, true);
    let mut translators = [translator(), translator()];
    let mut bus = bus(&[Act::Set(near), Act::Release(near)]);
    for (at, expected) in [(0, of(0x100)), (1, of(LEN))] {
        for translator in &mut translators {
            assert_eq!(run(translator, &mut bus, (at, FLASH)).0[0], [expected; 2]);
        }
    }
}

/// While a range touches a small RAM, the routines' words of its directions name one routine that serves nothing; those
/// of the other direction serve on. A range elsewhere, or beside a small RAM, touches none.
#[test]
fn the_routines_of_a_touched_direction_serve_nothing() {
    let (input, output) = (range(SMALL + 0x3FC, 64, false), range(OTHER, 4, true));
    let beside = range(SMALL + 0x400, 0x40, true);
    let acts = [
        Act::Set(beside),
        Act::Set(input),
        Act::Set(output),
        Act::Release(input),
        Act::Release(output),
    ];
    let (mut translator, mut bus) = (translator(), bus(&acts));
    let mut routines = |at| run(&mut translator, &mut bus, (at, FLASH)).1;
    let [loads, stores] = routines(0);
    let mut distinct = [loads, stores].concat();
    distinct.dedup();
    assert_eq!(distinct.len(), 6, "a routine for each direction and width");
    let [_, nothing] = routines(1);
    assert_eq!(nothing, [nothing[0]; 3]);
    assert!(![loads, stores].concat().contains(&nothing[0]));
    assert_eq!(routines(1), [loads, nothing]);
    assert_eq!(routines(2), [nothing; 2]);
    assert_eq!(routines(3), [nothing; 2], "the output stands");
    assert_eq!(routines(4), [loads, stores]);
    // CLC (F8), RET (C3): it answers at once that it served nothing (`routine-carry`).
    let at = usize::try_from(nothing[0]).expect("a host address") - translator.engine.arena.base();
    assert_eq!(translator.engine.arena.code()[at..at + 2], [0xF8, 0xC3]);
}
