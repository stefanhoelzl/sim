//! The translated range of each target (specs/planned/memory-access/code-tracking.md, "How it works"): two windows
//! in one 16 MB, each widened by a translated block and each changed by a write, and a window across a 16 MB
//! line, widened and changed on each side of it; and a host's write through `bus_mut` into translated code. The ranges
//! are read through the read-only seam `__private::marked`, a write is the core's, `__private::write`, and a change of
//! code is the flush of the next run.
//!
//! The cycles: the test's costs (main.rs, `cost`); the encodings follow DDI0553 rB.z, each at its instruction.

use sim::memory::{Bus, Chip, Shape, Target, Transfer, Width};
use sim::time::CycleAt;
use sim::{CycleBudget, RunEnd};
use sim_engine::__private::{marked, stats, write};
use sim_engine::Core;
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_model_bench::memory::Ram;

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
    low: Ram<SIZE>,
    high: Ram<SIZE>,
    across: Ram<SIZE>,
}

/// The test chip: three executable RAMs, two in one 16 MB, one across a 16 MB line.
const DESCRIPTION: &[Target<Rams>] = &[
    Target {
        base: LOW,
        shape: Shape::of::<Ram<SIZE>>(),
        read: |c, view, access| sim::memory::read(&mut c.low, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.low, view, access, value),
    },
    Target {
        base: HIGH,
        shape: Shape::of::<Ram<SIZE>>(),
        read: |c, view, access| sim::memory::read(&mut c.high, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.high, view, access, value),
    },
    Target {
        base: ACROSS,
        shape: Shape::of::<Ram<SIZE>>(),
        read: |c, view, access| sim::memory::read(&mut c.across, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.across, view, access, value),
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

/// Sorted and apart, checked at compile time, of the test chip: each base and size a multiple of 4.
#[test]
fn the_test_chip_s_description_is_sorted_and_its_ends_are_even() {
    let sorted = DESCRIPTION
        .windows(2)
        .all(|w| u64::from(w[0].base) + u64::from(w[0].shape.size()) <= u64::from(w[1].base));
    assert!(sorted);
    assert!(
        DESCRIPTION
            .iter()
            .all(|t| t.base % 4 == 0 && t.shape.size() % 4 == 0)
    );
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): each RAM's of the three, and
/// the data-only chip's RAM's.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let shapes: Vec<Shape> = DESCRIPTION.iter().map(|t| t.shape).collect();
    assert_eq!(shapes, [Shape::of::<Ram<SIZE>>(); 3]);
    assert_eq!(DataOnly::TARGETS[0].shape, Shape::of::<Ram<0x10>>());
}

/// `BKPT #0` (§C2.4.25): a block of one instruction, which the run ends at.
const BKPT: u16 = 0xBE00;

/// A core on the test chip whose every halfword is a BKPT.
fn core() -> Core<Armv8m, Bus<Three>> {
    let rams = Rams {
        low: Ram,
        high: Ram,
        across: Ram,
    };
    let mut bus = Bus::new(rams);
    for base in [LOW, HIGH, ACROSS] {
        bus.view_mut(base)
            .expect("each window has a view")
            .copy_from_slice(&BKPT.to_le_bytes().repeat(SIZE as usize / 2));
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

/// Runs the BKPT at `pc` on `translator`: its block widens its target's range over its halfword.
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

/// The halfword of the probe, a BKPT the tests run to read the key: never written.
const PROBE: u32 = LOW + 0xF0;

/// Writes the halfword `value` at `addr` as the core does, through its write, and gives whether it changed translated
/// code: whether the next run, the probe's, flushes `translator`.
fn changes(
    translator: &mut Translator<Armv8m, Three>,
    core: &mut Core<Armv8m, Bus<Three>>,
    addr: u32,
    value: u32,
) -> bool {
    let transfer = Transfer::new(addr, Width::W16).expect("an aligned halfword transfer");
    write(core, transfer, value).expect("the bus accepts the write");
    let flushes = stats(translator).flushes;
    translate(translator, core, PROBE);
    stats(translator).flushes != flushes
}

/// A write through `bus_mut` into translated code, a host's, runs the new code at the next run: `MOVS r0, #1` (T1,
/// §C2.4.119), then BKPT, turned into `MOVS r0, #7`.
#[test]
fn a_host_write_through_bus_mut_into_translated_code_runs_the_new_code() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core();
    let mut run_with = |core: &mut Core<Armv8m, Bus<Three>>, movs: u16| {
        core.bus_mut()
            .view_mut(LOW)
            .expect("the low window has a view")[..2]
            .copy_from_slice(&movs.to_le_bytes());
        core.state.pc = LOW;
        core.budget
            .set_deadline(CycleAt::new(core.budget.now().get() + 100));
        let end = translator.run(core);
        (end, core.state.r[0])
    };
    let bkpt = RunEnd::Breakpoint { pc: LOW + 2 };
    assert_eq!(run_with(&mut core, 0x2001), (bkpt, 1));
    assert_eq!(run_with(&mut core, 0x2007), (bkpt, 7));
    assert_eq!(stats(&translator).flushes, 2);
}

/// Each of two windows in one 16 MB is widened by a block translated from it, the other window's halfword at
/// the same offset not; a write to the other's halfword or past the range keeps the code, one to the fetched halfword
/// changes it and empties the range (a range per target, its start on a word).
#[test]
fn two_windows_in_one_16_mb_have_each_its_range_and_are_each_changed() {
    for (window, other) in [(LOW, HIGH), (HIGH, LOW)] {
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = core();
        translate(&mut translator, &mut core, window + 0x42);
        let label = format!("{window:#x}");
        assert!(marked(&core, window + 0x42), "{label}");
        assert!(
            !marked(&core, window + 0x3E) && !marked(&core, window + 0x44),
            "{label}"
        );
        assert!(!marked(&core, other + 0x42), "{label}");
        // The probe's first translation may lower its window's write limit, a flush that `changes` would read as a change.
        translate(&mut translator, &mut core, PROBE);
        assert!(
            !changes(&mut translator, &mut core, other + 0x42, 0),
            "{label}"
        );
        assert!(
            !changes(&mut translator, &mut core, window + 0x3C, 0),
            "{label}"
        );
        assert!(
            changes(&mut translator, &mut core, window + 0x42, 0),
            "{label}"
        );
        assert!(!marked(&core, window + 0x42), "{label}");
    }
}

/// A window across a 16 MB line is widened by a block on each side of the line, the last halfword below it and the
/// first above it, and a write that changes either changes the code; a write beside them keeps it.
#[test]
fn a_window_across_two_16_mb_is_widened_and_changed_on_each_side_of_the_line() {
    let line = ACROSS + 0x80;
    for (fetched, beside) in [(line - 2, line), (line, line - 2)] {
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = core();
        translate(&mut translator, &mut core, fetched);
        let label = format!("{fetched:#x}");
        assert!(marked(&core, fetched) && !marked(&core, beside), "{label}");
        // As above: the probe translated once before the first write.
        translate(&mut translator, &mut core, PROBE);
        assert!(!changes(&mut translator, &mut core, beside, 0), "{label}");
        assert!(changes(&mut translator, &mut core, fetched, 0), "{label}");
        assert!(!marked(&core, fetched), "{label}");
    }
    // Both sides fetched: a change on either side empties the range of both.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core();
    translate(&mut translator, &mut core, line - 2);
    translate(&mut translator, &mut core, line);
    assert!(marked(&core, line - 2) && marked(&core, line));
    assert!(changes(&mut translator, &mut core, line, 0));
    assert!(!marked(&core, line - 2) && !marked(&core, line));
}

/// A chip of one RAM, from which no test fetches: it has no range.
struct DataOnly;

impl Chip for DataOnly {
    type State = Ram<0x10>;
    const TARGETS: &'static [Target<Ram<0x10>>] = &[Target {
        base: 0x2000_0000,
        shape: Shape::of::<Ram<0x10>>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }];
}

// The route of each access around the window's ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_route_to_the_data = DataOnly::TARGETS);

/// A core that fetched nothing from its chip has no range: its writes reach the bus, and no byte lies in a
/// translated range, in its window's 16 MB or any other.
#[test]
fn a_core_that_fetched_nothing_writes_and_widens_no_range() {
    let mut core = Core::new(
        isa(48),
        Armv8mState::default(),
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        Bus::<DataOnly>::new(Ram),
    );
    for addr in [0x2000_0004, 0x3000_0004] {
        let transfer = Transfer::new(addr, Width::W32).expect("an aligned word transfer");
        let written = write(&mut core, transfer, 0x1234_5678).is_ok();
        assert_eq!(written, addr == 0x2000_0004, "{addr:#x}");
        assert!(!marked(&core, addr), "{addr:#x}");
    }
    assert_eq!(
        core.bus()
            .view(0x2000_0000)
            .expect("the RAM at 0x2000_0000 has a view")[4..8],
        [0x78, 0x56, 0x34, 0x12]
    );
}
