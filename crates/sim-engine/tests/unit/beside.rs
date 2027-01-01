//! The edges of the code tracking's test of a load (specs/architecture/memory.md, "Code tracking"): a read callback that
//! stores exactly the bytes of its transfer, so that the change is the transfer's and not the bus's record, in the byte
//! just below the translated code and in the one just past it. Neither is a translated byte, so the code is kept.
//!
//! The cycles: the test's costs (main.rs, `cost`); the encodings follow DDI0553 rB.z, each at its instruction.

use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, View};
use sim_arch_armv8m::{Armv8m, Armv8mState};
use sim_engine::__private::stats;
use sim_engine::Translator;

use crate::{BKPT, arch, bkpt, marked};

const BASE: u32 = 0x2000_0000;
/// The code: `LDRB r1, [r2]` (T1, §C2.4.81) and `BKPT`, 4 bytes between the two ranges of registers.
const PC: u32 = BASE + 0x10;
/// What a read stores and answers.
const STORED: u32 = 0x5A;

/// A device of 0x40 bytes, whose reads at 0xC to 0xF and at 0x14 to 0x17 store [`STORED`] where they read.
#[derive(Clone, Debug, PartialEq)]
struct Device;

const fn reads(start: u32) -> CallbackRange {
    CallbackRange {
        start,
        end: start + 4,
        read: true,
        write: false,
    }
}

impl MemoryView for Device {
    const SIZE: u32 = 0x40;
    const BACKED: u32 = 0x40;
    const RANGES: &'static [CallbackRange] = &[reads(0xC), reads(0x14)];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        view.store(access.offset(), access.width(), STORED)
            .map(|()| STORED)
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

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

/// The load of the plain byte at 0x20 first, which translates the code, and its flush for the write limit it lowers; then
/// that of each register's byte, which changes it, flushes nothing, and leaves the code translated.
#[test]
fn a_load_that_changes_the_byte_beside_the_code_keeps_it() {
    let mut bus = Bus::<OneDevice>::new(Device);
    let bytes = bus.view_mut(BASE).expect("the device has bytes");
    bytes[0x10..0x14].copy_from_slice(&[0x7811, BKPT].map(u16::to_le_bytes).concat());
    let state = Armv8mState {
        t: 1,
        ..Armv8mState::default()
    };
    let mut core = crate::timed_of(arch(48), state, bus);
    let mut translator = Translator::<Armv8m, OneDevice>::new().expect("the translator builds");
    let mut load = |addr| {
        core.state_mut().r[2] = addr;
        core.jump(PC);
        let deadline = core.now().get() + 100;
        let end = crate::run(&mut translator, &mut core, deadline);
        assert_eq!(end, bkpt(PC + 2), "{addr:#x}");
        let kept = marked(&core, PC) && marked(&core, PC + 3);
        (core.state().r[1], kept, stats(&translator).flushes)
    };
    let (_, _, flushes) = load(BASE + 0x20);
    for addr in [PC - 1, PC + 4] {
        assert_eq!(load(addr), (STORED, true, flushes), "{addr:#x}");
    }
    let bytes = core.bus().view(BASE).expect("the device has bytes");
    assert_eq!((bytes[0xF], bytes[0x14]), (0x5A, 0x5A));
}
