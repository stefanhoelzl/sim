//! An exception's frame in the first memory of the map that takes a word's access (sim-arch-armv8m's
//! `Emitter::frame_address`; specs/architecture/access-site.md, "Decisions"): the code reads and writes its words in
//! place, by one test, and calls no target. The test chip's RAM breaks `shape-is-the-model-s` on purpose, as served.rs's
//! targets do: it has a RAM's shape, but its functions answer a constant read and take no write, so the bytes tell a
//! frame served in place from one of the helper.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use sim::memory::{Bus, Chip, Shape, Target};
use sim_arch_armv8m::Armv8m;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash, Ram};

use crate::{BKPT, CODE, RAM, SV_CALL, bkpt, handler, run, vectors};

const FLASH_SIZE: u32 = 0x400;
/// The smallest memory of the map: a smaller plain range is served by a routine, which no frame takes.
const MEMORY_SIZE: u32 = 0x1_0000;

/// What the RAM's functions answer a read: no register's value here.
const ANSWER: u32 = 0xA5A5_A5A5;

struct Lying;

impl Chip for Lying {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[
        Target {
            base: CODE,
            shape: Shape::of::<Flash<FLASH_SIZE>>(),
            read: |(), view, access| sim::memory::read(&mut Flash::<FLASH_SIZE>, view, access),
            write: |(), view, access, value| {
                sim::memory::write(&mut Flash::<FLASH_SIZE>, view, access, value)
            },
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<MEMORY_SIZE>>(),
            read: |(), _, _| Ok(ANSWER),
            write: |(), _, _, _| Ok(()),
        },
    ];
}

/// `SVC #0` (T1, §C2.4.243) and `BKPT`, the handler `BX LR` (T1, §C2.4.29): the entry stacks R0 to R3, R12, LR, the return
/// address, and RETPSR, whose T is bit 24 [DDI0553 rB.z §E2.1.335 p.2061], in the RAM's bytes, and the return loads the
/// registers from them.
#[test]
fn a_frame_in_a_memory_is_stacked_and_unstacked_in_place() {
    let mut bus = Bus::<Lying>::new(());
    let program = [0xDF00, BKPT].map(u16::to_le_bytes).concat();
    bus.view_mut(CODE).expect("the flash has bytes")[..4].copy_from_slice(&program);
    let regs = [
        (access!(r[0]), 0x10),
        (access!(r[1]), 0x11),
        (access!(r[2]), 0x12),
        (access!(r[3]), 0x13),
        (access!(r[12]), 0x1C),
        (access!(lr), 0x1E),
    ];
    let mut core = crate::timed_on(bus, &regs);
    let at = (handler(vectors(FLASH_SIZE), SV_CALL) - CODE) as usize;
    let flash = core.bus_mut().view_mut(CODE).expect("the flash has bytes");
    flash[at..at + 2].copy_from_slice(&0x4770_u16.to_le_bytes());
    let sp = core.state().sp;

    let mut translator = Translator::<Armv8m, Lying>::new().expect("the translator builds");
    assert_eq!(run(&mut translator, &mut core, 2_000), bkpt(CODE + 2));
    let s = core.state();
    assert_eq!(
        (s.r[0], s.r[1], s.r[2], s.r[3], s.r[12], s.lr, s.sp, s.ipsr),
        (0x10, 0x11, 0x12, 0x13, 0x1C, 0x1E, sp, 0)
    );
    core.state_mut().sp = sp - 0x20;
    let frame = [0x10, 0x11, 0x12, 0x13, 0x1C, 0x1E, CODE + 2, 1 << 24];
    assert_eq!(core.frame(), frame);
}
