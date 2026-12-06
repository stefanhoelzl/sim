//! The code tracking per target (specs/planned/memory-access/code-tracking.md, "Tests that decide done"): a fetch
//! widens the translated range of its own target only, even with two targets in one 16 MB. The ranges are read through
//! the read-only seam `__private::marked`, a write is the core's, `__private::write`, and a change of code is the flush
//! of the next run.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use sim::memory::{Bus, Chip, Shape, Target, Transfer, Width};
use sim::time::CycleAt;
use sim::{CycleBudget, RunEnd};
use sim_engine::__private::{marked, stats, write};
use sim_engine::{Core, Translator};
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_model_bench::memory::Ram;

use crate::{clock, isa};

/// The lower target of the 16 MB of two.
const LOW: u32 = 0x2000_0000;
/// The higher target of the same 16 MB, 0x100 bytes above the lower one's end.
const HIGH: u32 = 0x2000_0200;
/// The bytes of each target.
const SIZE: u32 = 0x100;

/// The test chip's state: a RAM per target.
#[derive(Clone, Debug, PartialEq)]
struct Pair {
    low: Ram<SIZE>,
    high: Ram<SIZE>,
}

/// The test chip: two RAMs in one 16 MB, a gap between them.
const DESCRIPTION: &[Target<Pair>] = &[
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
];

/// The test chip's type.
struct Two;

impl Chip for Two {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = DESCRIPTION;
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): each RAM's.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let shapes: Vec<Shape> = DESCRIPTION.iter().map(|t| t.shape).collect();
    assert_eq!(shapes, [Shape::of::<Ram<SIZE>>(); 2]);
}

/// `BKPT #0` (§C2.4.25): a block of one instruction, which the run ends at.
const BKPT: u16 = 0xBE00;

/// A core on the test chip whose every halfword is a BKPT, and a translator.
fn machine() -> (Translator<Armv8m, Two>, Core<Armv8m, Bus<Two>>) {
    let mut bus = Bus::new(Pair {
        low: Ram,
        high: Ram,
    });
    for base in [LOW, HIGH] {
        bus.view_mut(base)
            .expect("each window has a view")
            .copy_from_slice(&BKPT.to_le_bytes().repeat(SIZE as usize / 2));
    }
    let core = Core::new(
        isa(48),
        Armv8mState {
            t: 1,
            ..Armv8mState::default()
        },
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        bus,
    );
    (Translator::new().expect("the translator builds"), core)
}

/// Runs the BKPT at `pc`: its block's fetch widens its target's range over its halfword.
fn translate(translator: &mut Translator<Armv8m, Two>, core: &mut Core<Armv8m, Bus<Two>>, pc: u32) {
    core.state.pc = pc;
    core.budget
        .set_deadline(CycleAt::new(core.budget.now().get() + 100));
    assert_eq!(translator.run(core), RunEnd::Breakpoint { pc });
}

/// A fetch from the end of the lower target and one from the start of the higher target, one 16 MB apart from no
/// other: each widens its own target's range, so the bytes between them, the rest of the lower target, the gap, and
/// the higher target's bytes below its fetch, lie in no range, and a write of other bytes there keeps the code.
#[test]
fn a_fetch_into_each_of_two_targets_in_one_16_mb_widens_only_its_own_range() {
    let (mut translator, mut core) = machine();
    let (low, high) = (LOW + SIZE - 4, HIGH + 0x40);
    translate(&mut translator, &mut core, low);
    translate(&mut translator, &mut core, high);
    assert!(marked(&core, low) && marked(&core, high));
    for addr in [LOW + SIZE, HIGH, HIGH + 0x3C] {
        assert!(!marked(&core, addr), "{addr:#x}");
    }
    let flushes = stats(&translator).flushes;
    for addr in [LOW, HIGH, HIGH + 0x3C] {
        let transfer = Transfer::new(addr, Width::W16).expect("an aligned halfword transfer");
        write(&mut core, transfer, 0x2001).expect("the bus accepts the write");
    }
    translate(&mut translator, &mut core, low);
    assert_eq!(stats(&translator).flushes, flushes);
}

/// Two pieces of code in one target make one range, their hull, its start on a word: a write between them discards
/// the code whatever its bytes; one just past the second piece, or below the first piece's word, keeps it.
#[test]
fn a_write_between_two_translated_pieces_of_one_target_discards_the_code() {
    for (addr, flushed) in [
        (LOW + 0x20, true),
        (LOW + 0x10, true),
        (LOW + 0x42, false),
        (LOW + 0xE, false),
    ] {
        let (mut translator, mut core) = machine();
        translate(&mut translator, &mut core, LOW + 0x12);
        translate(&mut translator, &mut core, LOW + 0x40);
        let flushes = stats(&translator).flushes;
        let transfer = Transfer::new(addr, Width::W16).expect("an aligned halfword transfer");
        write(&mut core, transfer, u32::from(BKPT)).expect("the bus accepts the write");
        translate(&mut translator, &mut core, LOW + 0x40);
        let label = format!("{addr:#x}");
        assert_eq!(stats(&translator).flushes != flushes, flushed, "{label}");
    }
}
