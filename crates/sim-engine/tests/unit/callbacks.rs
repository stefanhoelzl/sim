//! The core's code tracking of a callback's changes (specs/planned/memory-access/views.md, "Code tracking"): a write
//! callback that changes translated bytes of another register than the access's changes the code, one that writes
//! nothing or writes outside the translated range keeps it; a read callback that changes translated bytes, on a chip
//! whose reads may change code (`Bus::READS_CHANGE`), discards the code at the next instruction, by a load of one
//! transfer and by a split one, and one that changes bytes outside the translated range keeps it, as do a plain load
//! and a callback's that stores nothing; a load no window holds faults, and a plain store into the code changes it.
//! The ranges are read
//! through the read-only seam `__private::marked`, a write is the core's, `__private::write`, and a change of code is
//! the flush of the next run.
//!
//! The cycles: the test's costs (main.rs, `cost`); the encodings follow DDI0553 rB.z, each at its instruction.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, Transfer, View, Width,
};
use sim::time::CycleAt;
use sim::{AccessKind, CycleBudget, Fault, FaultKind, RunEnd};
use sim_engine::__private::{marked, stats, write};
use sim_engine::{Core, Translator};
use sim_isa_armv8m::{Armv8m, Armv8mState};

use crate::{clock, isa};

/// The window of the device: its bytes, code among them, and its registers.
const BASE: u32 = 0x2000_0000;

/// The register whose write stores the value's halfword at offset 0, in the code.
const INTO_CODE: u32 = 0x30;
/// The register whose write stores nothing.
const NOTHING: u32 = 0x34;
/// The register whose write stores the value's halfword at offset 0x20, outside the code, and whose read stores
/// [`READ_BESIDE`] there and answers 0.
const BESIDE: u32 = 0x38;
/// What a read of [`BESIDE`] stores at offset 0x20.
const READ_BESIDE: u16 = 0x5A5A;
/// The register whose read stores `MOVS r0, #7` at offset 2, in the code, and answers 0.
const READ_INTO_CODE: u32 = 0x3C;

/// `MOVS r0, #7` (T1, §C2.4.119): what a read of [`READ_INTO_CODE`] stores at offset 2.
const MOVS_7: u16 = 0x2007;

/// A device whose bytes below 0x30 read and write as plain bytes, and whose registers from 0x30 run its callbacks:
/// each write callback changes another part of the bytes than the access's, or nothing; the read callback changes
/// bytes too.
#[derive(Clone, Debug, PartialEq)]
struct Device;

impl MemoryView for Device {
    const SIZE: u32 = 0x40;
    const BACKED: u32 = 0x40;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: INTO_CODE,
        end: 0x40,
        read: true,
        write: true,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        match access.offset() {
            READ_INTO_CODE => view.store(2, Width::W16, u32::from(MOVS_7)).map(|()| 0),
            BESIDE => view
                .store(0x20, Width::W16, u32::from(READ_BESIDE))
                .map(|()| 0),
            _ => Ok(0),
        }
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        match access.offset() {
            INTO_CODE => view.store(0, Width::W16, value),
            BESIDE => view.store(0x20, Width::W16, value),
            _ => Ok(()),
        }
    }
}

/// The chip of the device.
struct OneDevice;

impl Chip for OneDevice {
    type State = Device;
    const TARGETS: &'static [Target<Device>] = &[Target {
        base: BASE,
        shape: Shape::of::<Device>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }];
}

// The route of each access around the window's ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_route_to_the_device = OneDevice::TARGETS);

/// The target's shape is that of the model its functions reach (`shape-is-the-model-s`): the device's.
#[test]
fn the_target_s_shape_is_its_model_s() {
    assert_eq!(OneDevice::TARGETS[0].shape, Shape::of::<Device>());
}

/// `BKPT #0` (§C2.4.25): the run ends at it.
const BKPT: u16 = 0xBE00;

/// The probe: a BKPT at 0x10, never written, which a test runs to read the key.
const PROBE: u32 = BASE + 0x10;

/// A core on the device whose bytes below its registers are BKPTs, but for `code` at its start.
fn core(code: &[u16]) -> Core<Armv8m, Bus<OneDevice>> {
    let mut bus = Bus::<OneDevice>::new(Device);
    let bytes = bus.view_mut(BASE).expect("the device has a view");
    for (at, halfword) in bytes[..INTO_CODE as usize]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(code.iter().chain([BKPT].iter().cycle()))
    {
        *at = halfword.to_le_bytes();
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

/// Runs the BKPT at `pc` on `translator`: its block widens the device's range over its halfword.
fn translate(
    translator: &mut Translator<Armv8m, OneDevice>,
    core: &mut Core<Armv8m, Bus<OneDevice>>,
    pc: u32,
) {
    core.state.pc = pc;
    core.budget
        .set_deadline(CycleAt::new(core.budget.now().get() + 100));
    assert_eq!(translator.run(core), RunEnd::Breakpoint { pc });
}

/// A word written to each register through the core's write, over the code translated at the device's start: the
/// callback that stores into that code, another register than the access's, changes it and empties the range; the one
/// that stores nothing, and the one that stores outside the translated range, keep it. The bytes show what each
/// stored.
#[test]
fn a_write_callback_changes_the_code_only_where_it_stores_into_translated_bytes() {
    for (register, changed) in [(INTO_CODE, true), (NOTHING, false), (BESIDE, false)] {
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = core(&[]);
        translate(&mut translator, &mut core, BASE);
        assert!(marked(&core, BASE) && !marked(&core, BASE + 0x20));
        let flushes = stats(&translator).flushes;
        let transfer =
            Transfer::new(BASE + register, Width::W32).expect("an aligned word transfer");
        write(&mut core, transfer, 0x0000_2001).expect("the bus accepts the write");
        let label = format!("{register:#x}");
        assert_eq!(marked(&core, BASE), !changed, "{label}");
        translate(&mut translator, &mut core, PROBE);
        assert_eq!(stats(&translator).flushes != flushes, changed, "{label}");
        let bytes = core.bus().view(BASE).expect("the device has a view");
        let halfword = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let stored = [halfword(0), halfword(0x20)];
        let expected = match register {
            INTO_CODE => [0x2001, BKPT],
            NOTHING => [BKPT, BKPT],
            _ => [BKPT, 0x2001],
        };
        assert_eq!(stored, expected, "{label}");
    }
}

/// `LDR r1, [r2]` (T1, §C2.4.78) of the register whose read stores `MOVS r0, #7` over the next instruction, `MOVS r0,
/// #1` (T1, §C2.4.119), then BKPT: the chip's reads may change code, so the run leaves the block after the load, the
/// code is discarded, and the new instruction runs.
#[test]
fn a_read_callback_that_changes_translated_bytes_discards_the_code() {
    const { assert!(Bus::<OneDevice>::READS_CHANGE) };
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&[0x6811, 0x2001, BKPT]);
    core.state.r[2] = BASE + READ_INTO_CODE;
    translate(&mut translator, &mut core, PROBE);
    let flushes = stats(&translator).flushes;
    core.state.pc = BASE;
    core.budget
        .set_deadline(CycleAt::new(core.budget.now().get() + 100));
    assert_eq!(
        translator.run(&mut core),
        RunEnd::Breakpoint { pc: BASE + 4 }
    );
    assert_eq!((core.state.r[0], core.state.r[1]), (7, 0));
    assert_eq!(stats(&translator).flushes, flushes + 2);
}

/// The run of `LDR r1, [r2]` (T1, §C2.4.78), `MOVS r0, #1` (T1, §C2.4.119), and BKPT from the device's start, r2
/// `addr`, after a run that takes the core's key: its end, the core, and the flushes of the run.
fn load(addr: u32) -> (RunEnd, Core<Armv8m, Bus<OneDevice>>, u64) {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&[0x6811, 0x2001, BKPT]);
    core.state.r[2] = addr;
    translate(&mut translator, &mut core, PROBE);
    let flushes = stats(&translator).flushes;
    core.state.pc = BASE;
    core.budget
        .set_deadline(CycleAt::new(core.budget.now().get() + 100));
    let end = translator.run(&mut core);
    let flushes = stats(&translator).flushes - flushes;
    (end, core, flushes)
}

/// The halfword at `offset` of the device's bytes.
fn halfword(core: &Core<Armv8m, Bus<OneDevice>>, offset: usize) -> u16 {
    let bytes = core.bus().view(BASE).expect("the device has a view");
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

/// An unaligned `LDR` over the registers, split into a byte at 0x39, a halfword at 0x3A, and a byte at 0x3C, whose
/// last transfer's read callback stores `MOVS r0, #7` over the next instruction: the split load discards the code, and
/// the new instruction runs.
#[test]
fn a_split_load_whose_read_callback_changes_translated_bytes_discards_the_code() {
    let (end, core, flushes) = load(BASE + 0x39);
    assert_eq!(end, RunEnd::Breakpoint { pc: BASE + 4 });
    assert_eq!((core.state.r[0], core.state.r[1], flushes), (7, 0, 2));
}

/// Loads of the same form that change no translated code: of the device's bytes, of a register whose read callback
/// stores nothing, and of one whose read callback stores outside the translated range, which it changes; each runs the
/// code as translated, `MOVS r0, #1`, with no flush. A load no window holds is a bus fault.
#[test]
fn a_load_that_changes_no_translated_bytes_keeps_the_code() {
    for (addr, loaded, beside) in [
        (BASE + 0x20, u32::from(BKPT) * 0x1_0001, BKPT),
        (BASE + INTO_CODE, 0, BKPT),
        (BASE + BESIDE, 0, READ_BESIDE),
    ] {
        let (end, core, flushes) = load(addr);
        let label = format!("{addr:#x}");
        assert_eq!(end, RunEnd::Breakpoint { pc: BASE + 4 }, "{label}");
        assert_eq!(
            (core.state.r[0], core.state.r[1], flushes),
            (1, loaded, 1),
            "{label}"
        );
        assert_eq!(
            (halfword(&core, 2), halfword(&core, 0x20)),
            (0x2001, beside),
            "{label}"
        );
    }
    let (end, _, _) = load(0x1000_0000);
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: 0x1000_0000,
        access: AccessKind::Read,
    };
    assert_eq!(end, RunEnd::Fault { pc: BASE, fault });
}

/// A split load of the same form past the device's end, a halfword at 0x3E and one at 0x40, which no window holds:
/// the second transfer's bus fault, at the load's address, and no flush.
#[test]
fn a_split_load_past_the_device_faults_at_its_second_transfer() {
    let (end, _, flushes) = load(BASE + 0x3E);
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: BASE + 0x3E,
        access: AccessKind::Read,
    };
    assert_eq!((end, flushes), (RunEnd::Fault { pc: BASE, fault }, 1));
}

/// A plain store into the translated code, outside the registers, changes it: the transfer's bytes are its change.
#[test]
fn a_plain_store_into_translated_code_changes_it() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&[]);
    translate(&mut translator, &mut core, BASE);
    let flushes = stats(&translator).flushes;
    write(
        &mut core,
        Transfer::new(BASE, Width::W16).expect("an aligned halfword transfer"),
        0x2001,
    )
    .expect("the bus accepts the write");
    assert!(!marked(&core, BASE));
    translate(&mut translator, &mut core, PROBE);
    assert_eq!(stats(&translator).flushes, flushes + 1);
    assert_eq!(halfword(&core, 0), 0x2001);
}
