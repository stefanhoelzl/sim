//! What the fast path serves (specs/planned/memory-access/fast-path.md, "The site", "The routines"): an access the code
//! serves reads or writes a plain range's bytes and calls no target, one it doesn't goes to the helper, which calls the
//! target's functions. The test chip's targets break `shape-is-the-model-s` on purpose: each has a model's shape, but
//! its functions answer a constant read and take no write, so the bytes tell a served access from one of the helper.
//! The cases run every leaf of the routines: a range's hit and its miss, the alignment test of a window, and the gaps.
//!
//! The encodings follow DDI0553 rB.z, each at its form.

use sim::memory::{Bus, Chip, Shape, Target};
use sim::time::CycleAt;
use sim::{AccessKind, CycleBudget, Fault, FaultKind, RunEnd};
use sim_engine::{Core, Translator};
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_model_bench::memory::{Flash, Ram};

use crate::{clock, isa};

/// The flash of the code.
const CODE: u32 = 0x0800_0000;
const CODE_SIZE: u32 = 0x1_0000;
/// A memory, a small range of Normal memory, and a small target of Device memory with a callback word at 4.
const MEMORY: u32 = 0x2000_0000;
const NORMAL: u32 = 0x3000_0000;
const DEVICE: u32 = 0x4000_0000;

/// What a target's read answers: never its bytes.
const ANSWER: u32 = 0xA5A5_A5A5;

/// A target at `base` of the shape `shape` whose functions answer [`ANSWER`] and take no write.
const fn lying(base: u32, shape: Shape) -> Target<()> {
    Target {
        base,
        shape,
        read: |(), _, _| Ok(ANSWER),
        write: |(), _, _, _| Ok(()),
    }
}

/// The flash at [`CODE`].
const fn flash() -> Target<()> {
    Target {
        base: CODE,
        shape: Shape::of::<Flash<CODE_SIZE>>(),
        read: |(), view, access| sim::memory::read(&mut Flash::<CODE_SIZE>, view, access),
        write: |(), view, access, value| {
            sim::memory::write(&mut Flash::<CODE_SIZE>, view, access, value)
        },
    }
}

/// The test chip.
struct Lying;

impl Chip for Lying {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[
        flash(),
        lying(MEMORY, Shape::of::<Ram<0x1_0000>>()),
        lying(NORMAL, Shape::of::<Ram<16>>()),
        lying(DEVICE, Shape::of::<crate::synthetic::Mid<16, 4>>()),
    ];
}

/// `LDR r1, [r2]` (T1, §C2.4.78), `STR r1, [r2]` (T1, §C2.4.224), each followed by `BKPT` (§C2.4.25): at their
/// offsets 0 and 4 of the flash.
const PROGRAM: [u16; 4] = [0x6811, 0xBE00, 0x6011, 0xBE00];

/// A core of the test chip, every byte of its targets `0x11`.
fn core() -> Core<Armv8m, Bus<Lying>> {
    let mut bus = Bus::new(());
    for target in Lying::TARGETS {
        bus.view_mut(target.base)
            .expect("each target has bytes")
            .fill(0x11);
    }
    let code = bus.view_mut(CODE).expect("the flash has bytes");
    for (at, halfword) in PROGRAM.iter().enumerate() {
        code[2 * at..2 * at + 2].copy_from_slice(&halfword.to_le_bytes());
    }
    Core::new(
        isa(48),
        Armv8mState {
            t: 1,
            ..Armv8mState::default()
        },
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        bus,
    )
}

/// Runs the load (`store` false) or the store of `value` at `addr` on `core`: its end and r1.
fn access(
    translator: &mut Translator<Armv8m, Lying>,
    core: &mut Core<Armv8m, Bus<Lying>>,
    (store, addr, value): (bool, u32, u32),
) -> (RunEnd, u32) {
    core.state.pc = CODE + if store { 4 } else { 0 };
    core.state.r[1] = value;
    core.state.r[2] = addr;
    core.budget
        .set_deadline(CycleAt::new(core.budget.now().get() + 100));
    (translator.run(core), core.state.r[1])
}

/// The fault of a read at `addr`, its `kind`.
const fn read_fault(kind: FaultKind, addr: u32) -> RunEnd {
    RunEnd::Fault {
        pc: CODE,
        fault: Fault {
            kind,
            addr,
            access: AccessKind::Read,
        },
    }
}

/// A load the code serves reads the bytes; one it doesn't reads the target's answer, or faults: the memory and the
/// small ranges served, a callback word and an unaligned word in a small range not, an unaligned word in Device memory
/// UNALIGNED, an address in a gap a bus fault.
#[test]
fn a_served_load_reads_the_bytes_and_a_missed_one_the_target() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core();
    let breakpoint = RunEnd::Breakpoint { pc: CODE + 2 };
    let cases = [
        (MEMORY + 0x10, (breakpoint, 0x1111_1111)),
        (NORMAL + 4, (breakpoint, 0x1111_1111)),
        (DEVICE + 8, (breakpoint, 0x1111_1111)),
        (DEVICE + 4, (breakpoint, ANSWER)),
        (NORMAL + 1, (breakpoint, ANSWER)),
        (
            DEVICE + 9,
            (read_fault(FaultKind::Unaligned, DEVICE + 9), 0),
        ),
        (0x1000_0000, (read_fault(FaultKind::Bus, 0x1000_0000), 0)),
        (0x3800_0000, (read_fault(FaultKind::Bus, 0x3800_0000), 0)),
        (0x5000_0000, (read_fault(FaultKind::Bus, 0x5000_0000), 0)),
    ];
    for (addr, expected) in cases {
        assert_eq!(
            access(&mut translator, &mut core, (false, addr, 0)),
            expected,
            "{addr:#x}"
        );
    }
}

/// A store the code serves writes the bytes; one through a target writes none: the memory and the small ranges, but
/// their callback word.
#[test]
fn a_served_store_writes_the_bytes_and_a_missed_one_the_target() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core();
    for (addr, written) in [
        (MEMORY + 0x20, true),
        (NORMAL + 8, true),
        (DEVICE + 12, true),
        (DEVICE + 4, false),
    ] {
        let breakpoint = RunEnd::Breakpoint { pc: CODE + 6 };
        assert_eq!(
            access(&mut translator, &mut core, (true, addr, 0x2233_4455)).0,
            breakpoint
        );
        let base = Lying::TARGETS
            .iter()
            .rev()
            .find(|t| t.base <= addr)
            .expect("a target holds the address")
            .base;
        let bytes = core.bus().view(base).expect("the target has bytes");
        let at = (addr - base) as usize;
        let expected = if written {
            [0x55, 0x44, 0x33, 0x22]
        } else {
            [0x11; 4]
        };
        assert_eq!(bytes[at..at + 4], expected, "{addr:#x}");
    }
}

/// Every byte of the targets of `core` but the flash's set to `byte`, through the bus, outside a run.
fn fill(core: &mut Core<Armv8m, Bus<Lying>>, byte: u8) {
    for base in [MEMORY, NORMAL, DEVICE] {
        core.bus_mut()
            .view_mut(base)
            .expect("each target has bytes")
            .fill(byte);
    }
}

/// The word at `addr` of `core`'s target at `base`.
fn word_at(core: &Core<Armv8m, Bus<Lying>>, base: u32, addr: u32) -> u32 {
    let bytes = core.bus().view(base).expect("the target has bytes");
    let at = (addr - base) as usize;
    u32::from_le_bytes(
        bytes[at..at + 4]
            .try_into()
            .expect("four bytes make a word"),
    )
}

/// The served loads of the memory and of both small ranges read `byte`'s word, and a served store of `value` into each
/// writes `core`'s bytes.
fn serves(
    translator: &mut Translator<Armv8m, Lying>,
    core: &mut Core<Armv8m, Bus<Lying>>,
    (byte, value): (u8, u32),
) {
    let read = u32::from_ne_bytes([byte; 4]);
    for (base, addr) in [
        (MEMORY, MEMORY + 0x10),
        (NORMAL, NORMAL + 4),
        (DEVICE, DEVICE + 8),
    ] {
        let breakpoint = RunEnd::Breakpoint { pc: CODE + 2 };
        let load = access(translator, core, (false, addr, 0));
        assert_eq!(load, (breakpoint, read), "{addr:#x}");
        let breakpoint = RunEnd::Breakpoint { pc: CODE + 6 };
        let store = access(translator, core, (true, addr, value));
        assert_eq!(store.0, breakpoint, "{addr:#x}");
        assert_eq!(word_at(core, base, addr), value, "{addr:#x}");
    }
}

/// A core whose bus changed through `bus_mut` between two runs of one translator: the second run serves its accesses
/// from the bytes as they are then, also of a new bus, through the region's address the entry refreshes.
#[test]
fn a_run_after_bus_mut_serves_the_bytes_as_they_are_then() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core();
    serves(&mut translator, &mut core, (0x11, 0x1234_5678));
    fill(&mut core, 0x22);
    serves(&mut translator, &mut core, (0x22, 0x8765_4321));
    *core.bus_mut() = self::core().bus().clone();
    serves(&mut translator, &mut core, (0x11, 0x1357_9BDF));
}

/// A clone of a core and the core, run by turns on one translator: each run serves the accesses of its own core's
/// bytes, which the other's stores leave as they were.
#[test]
fn a_clone_and_its_core_run_by_turns_each_serve_their_own_bytes() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core();
    serves(&mut translator, &mut core, (0x11, 0x1111_1111));
    let mut clone = core.clone();
    fill(&mut clone, 0x33);
    serves(&mut translator, &mut clone, (0x33, 0x3333_3333));
    serves(&mut translator, &mut core, (0x11, 0x1111_1111));
    serves(&mut translator, &mut clone, (0x33, 0x3333_3333));
}

/// `LDR r1, [r2]` from the small range of Normal memory, `STR r1, [r3]` (T1, §C2.4.224) into it, `LDR r4, [r5]` from
/// the Device target's plain word, `ADDS r0, #1` (T2, §C2.4.5), and `B` back (T2, §C2.4.19), at offset 8 of the flash:
/// each access through the routines.
const ROUTINE_LOOP: [u16; 5] = [0x6811, 0x6019, 0x682C, 0x3001, 0xE7FA];

/// Once the translator is warm, a run whose loop takes the routines for its loads and its store allocates nothing; the
/// loads read the bytes, so the routines served them.
#[test]
fn the_steady_state_of_accesses_through_the_routines_allocates_nothing() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core();
    let flash = core.bus_mut().view_mut(CODE).expect("the flash has bytes");
    for (at, halfword) in ROUTINE_LOOP.iter().enumerate() {
        flash[8 + 2 * at..10 + 2 * at].copy_from_slice(&halfword.to_le_bytes());
    }
    core.state.pc = CODE + 8;
    (core.state.r[2], core.state.r[3], core.state.r[5]) = (NORMAL + 4, NORMAL + 8, DEVICE + 8);
    core.budget.set_deadline(CycleAt::new(10_000));
    assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
    core.budget.set_deadline(CycleAt::new(1_000_000));
    let mut end = None;
    let counted = sim_test_support::allocations(|| end = Some(translator.run(&mut core)));
    assert_eq!(end, Some(RunEnd::BudgetSpent));
    assert_eq!(
        (core.state.r[1], core.state.r[4]),
        (0x1111_1111, 0x1111_1111)
    );
    assert!(core.state.r[0] > 2_000, "{}", core.state.r[0]);
    assert_eq!(counted, 0);
}
