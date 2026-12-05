//! The marks of the translated halfwords by address (specs/planned/memory-access/bus.md, "How it works"): two
//! executable windows in one 16 MB, each marked by a translated block and each changed by a write, and a window across
//! a 16 MB line, marked and changed on each side of it; and a host's write through `bus_mut` into translated code. The
//! marks are read through the read-only seam `__private::marked`, a write is the core's, `__private::write`, and a
//! change of code is the flush of the next run.
//!
//! The cycles: the test's costs (main.rs, `cost`); the encodings follow DDI0553 rB.z, each at its instruction.

use sim::memory::{Bus, Chip, ExecutableMemory, MemoryMapped, Ram, Target, Transfer, Width};
use sim::time::CycleAt;
use sim::{CycleBudget, RunEnd};
use sim_engine::__private::{marked, stats, write};
use sim_engine::Core;
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mState};

use crate::{clock, isa};

/// The lower window of the 16 MB of two.
const LOW: u32 = 0x2000_0000;
/// The higher window of the same 16 MB.
const HIGH: u32 = 0x2000_1000;
/// The window across the 16 MB line at `0x3100_0000`: 0x80 bytes below it, 0x80 above.
const ACROSS: u32 = 0x30FF_FF80;
/// The bytes of each window.
const SIZE: u32 = 0x100;

/// The test chip's state: a RAM per window.
#[derive(Clone, Debug, PartialEq)]
struct Rams {
    low: Ram,
    high: Ram,
    across: Ram,
}

/// The test chip: three executable RAMs, two in one 16 MB, one across a 16 MB line.
const DESCRIPTION: &[Target<Rams>] = &[
    Target {
        base: LOW,
        size: SIZE,
        peek: Some(|c, offset, width| c.low.peek(offset, width)),
        read: |c, access| c.low.read(access),
        write: |c, access, value| c.low.write(access, value),
    },
    Target {
        base: HIGH,
        size: SIZE,
        peek: Some(|c, offset, width| c.high.peek(offset, width)),
        read: |c, access| c.high.read(access),
        write: |c, access, value| c.high.write(access, value),
    },
    Target {
        base: ACROSS,
        size: SIZE,
        peek: Some(|c, offset, width| c.across.peek(offset, width)),
        read: |c, access| c.across.read(access),
        write: |c, access, value| c.across.write(access, value),
    },
];

/// The test chip's type.
struct Three;

impl Chip for Three {
    type State = Rams;
    const TARGETS: &'static [Target<Rams>] = DESCRIPTION;
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = DESCRIPTION);

/// Sorted and apart, checked at compile time; `even-ends` of the test chip.
#[test]
fn the_test_chip_s_description_is_sorted_and_its_ends_are_even() {
    let sorted = DESCRIPTION
        .windows(2)
        .all(|w| u64::from(w[0].base) + u64::from(w[0].size) <= u64::from(w[1].base));
    assert!(sorted);
    assert!(
        DESCRIPTION
            .iter()
            .all(|t| t.base % 4 == 0 && t.size % 4 == 0)
    );
}

/// `BKPT #0` (§C2.4.25): a block of one instruction, which the run ends at.
const BKPT: u16 = 0xBE00;

/// A core on the test chip whose every halfword is a BKPT.
fn core() -> Core<Armv8m, Bus<Three>> {
    let ram = || Ram::new(BKPT.to_le_bytes().repeat(SIZE as usize / 2));
    let rams = Rams {
        low: ram(),
        high: ram(),
        across: ram(),
    };
    Core::new(
        isa(48),
        Armv8mState {
            t: 1,
            ..Armv8mState::default()
        },
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        Bus::new(rams),
    )
}

/// Runs the BKPT at `pc` on `translator`: its block marks its halfword.
fn translate(
    translator: &mut Translator<Armv8m, Three>,
    core: &mut Core<Armv8m, Bus<Three>>,
    pc: u32,
) {
    core.state.pc = pc;
    core.budget
        .set_deadline(CycleAt::new(core.budget.now().get() + 100));
    assert_eq!(translator.run(core), RunEnd::Breakpoint { pc });
}

/// The halfword of the probe, a BKPT the tests run to read the key: never written, never one they mark.
const PROBE: u32 = LOW + 0xF0;

/// Writes the halfword `value` at `addr` as the core does, through its write, and gives whether it changed translated
/// code: whether the next run, the probe's, flushes `translator`.
fn changes(
    translator: &mut Translator<Armv8m, Three>,
    core: &mut Core<Armv8m, Bus<Three>>,
    addr: u32,
    value: u32,
) -> bool {
    let transfer = Transfer::new(addr, Width::W16).unwrap();
    write(core, transfer, value).unwrap();
    let flushes = stats(translator).flushes;
    translate(translator, core, PROBE);
    stats(translator).flushes != flushes
}

/// A write through `bus_mut` into translated code, a host's, runs the new code at the next run: `MOVS r0, #1` (T1,
/// §C2.4.119), then BKPT, turned into `MOVS r0, #7`.
#[test]
fn a_host_write_through_bus_mut_into_translated_code_runs_the_new_code() {
    let mut translator = Translator::new().unwrap();
    let mut core = core();
    let mut run_with = |core: &mut Core<Armv8m, Bus<Three>>, movs: u16| {
        core.bus_mut().state_mut().low.bytes_mut()[..2].copy_from_slice(&movs.to_le_bytes());
        core.state.pc = LOW;
        core.budget
            .set_deadline(CycleAt::new(core.budget.now().get() + 100));
        let end = translator.run(core);
        (end, core.state.r[0])
    };
    let bkpt = RunEnd::Breakpoint { pc: LOW + 2 };
    assert_eq!(run_with(&mut core, 0x2001), (bkpt, 1));
    assert_eq!(run_with(&mut core, 0x2007), (bkpt, 7));
    assert_eq!(stats(&translator).flushes, 1);
}

/// Each of two executable windows in one 16 MB is marked by a block translated from it, the other window's halfword at
/// the same offset not; a write that changes the other's halfword keeps the code, one that changes the marked halfword
/// changes it and clears the mark. The area of the 16 MB starts at the lower window's base, below the higher one.
#[test]
fn two_executable_windows_in_one_16_mb_are_each_marked_and_each_changed() {
    for (window, other) in [(LOW, HIGH), (HIGH, LOW)] {
        let mut translator = Translator::new().unwrap();
        let mut core = core();
        translate(&mut translator, &mut core, window + 0x42);
        let label = format!("{window:#x}");
        assert!(marked(&core, window + 0x42), "{label}");
        assert!(
            !marked(&core, window + 0x40) && !marked(&core, window + 0x44),
            "{label}"
        );
        assert!(!marked(&core, other + 0x42), "{label}");
        assert!(
            !changes(&mut translator, &mut core, other + 0x42, 0),
            "{label}"
        );
        assert!(
            !changes(&mut translator, &mut core, window + 0x40, 0),
            "{label}"
        );
        assert!(
            changes(&mut translator, &mut core, window + 0x42, 0),
            "{label}"
        );
        assert!(!marked(&core, window + 0x42), "{label}");
    }
}

/// A window across a 16 MB line is marked by a block on each side of the line, the last halfword below it and the
/// first above it, and a write that changes either changes the code; a write beside them keeps it.
#[test]
fn a_window_across_two_16_mb_is_marked_and_changed_on_each_side_of_the_line() {
    let line = ACROSS + 0x80;
    for (mark, beside) in [(line - 2, line), (line, line - 2)] {
        let mut translator = Translator::new().unwrap();
        let mut core = core();
        translate(&mut translator, &mut core, mark);
        let label = format!("{mark:#x}");
        assert!(marked(&core, mark) && !marked(&core, beside), "{label}");
        assert!(!changes(&mut translator, &mut core, beside, 0), "{label}");
        assert!(changes(&mut translator, &mut core, mark, 0), "{label}");
        assert!(!marked(&core, mark), "{label}");
    }
    // Both sides marked: a change on either side clears the other.
    let mut translator = Translator::new().unwrap();
    let mut core = core();
    translate(&mut translator, &mut core, line - 2);
    translate(&mut translator, &mut core, line);
    assert!(marked(&core, line - 2) && marked(&core, line));
    assert!(changes(&mut translator, &mut core, line, 0));
    assert!(!marked(&core, line - 2) && !marked(&core, line));
}

/// A chip of one RAM without `peek`: no executable window, so no area of marks.
struct DataOnly;

impl Chip for DataOnly {
    type State = Ram;
    const TARGETS: &'static [Target<Ram>] = &[Target {
        base: 0x2000_0000,
        size: 0x10,
        peek: None,
        read: Ram::read,
        write: Ram::write,
    }];
}

// The route of each access around the window's ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_route_to_the_data = DataOnly::TARGETS);

/// A core whose chip has no executable memory has no area of marks: its writes reach the bus, and no halfword is
/// marked, in its window's 16 MB or any other (the flags guard the areas).
#[test]
fn a_core_without_executable_memory_writes_and_marks_nothing() {
    let mut core = Core::new(
        isa(48),
        Armv8mState::default(),
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        Bus::<DataOnly>::new(Ram::new(vec![0; 0x10])),
    );
    for addr in [0x2000_0004, 0x3000_0004] {
        let transfer = Transfer::new(addr, Width::W32).unwrap();
        let written = write(&mut core, transfer, 0x1234_5678).is_ok();
        assert_eq!(written, addr == 0x2000_0004, "{addr:#x}");
        assert!(!marked(&core, addr), "{addr:#x}");
    }
    assert_eq!(core.bus().state().bytes()[4..8], [0x78, 0x56, 0x34, 0x12]);
}
