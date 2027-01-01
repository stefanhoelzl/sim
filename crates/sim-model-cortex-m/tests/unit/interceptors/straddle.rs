//! An FP context that lies across an end of a RAM, on a chip that lists an interceptor
//! (specs/architecture/access-site.md, "The limits of a chip that lists an interceptor"): the code tests the offset of
//! the context's last word alone, after the test that it didn't wrap past 0, so a context whose first words lie below
//! the RAM, and one whose last words lie behind it, must move word by word. A window of registers lies on each side of
//! the RAM and keeps the words that reach it, which the bytes beside the RAM's can't stand for.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Interceptor, Master, MemoryView, Shape, Target,
    View,
};
use sim::signal::Input;
use sim::time::Clock;
use sim_arch_armv8m::Fpu;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash as Rom, Ram};
use sim_model_cortex_m::{CortexM, CortexMChip};

use super::fp::{ASPEN, CPACR, FPCCR, LSPEN, poke};
use super::{FLASH, HANDLER, LARGE, PROGRAM, bytes, cycle, datum};
use crate::agenda::mov32;
use crate::{BKPT, clock, config};

/// The bytes of a window, and the windows: one right before the RAM, one right behind it.
const WINDOW: u32 = 0x80;
const BEFORE: u32 = LARGE - WINDOW;
const BEHIND: u32 = LARGE + RAM_SIZE;
const RAM_SIZE: u32 = 0x1_0000;

/// The values of S0 to S15 that the thread loads, and those that its handler loads over them.
const THREAD: u32 = FLASH + 0xE00;
const OVER: u32 = FLASH + 0xE40;
/// The thread's FPSCR, N and V set [DDI0553 rB.z §D1.2.103].
const FPSCR: u32 = 0x9000_0000;

/// The words of the two windows, and the core's clock.
#[derive(Clone, Debug, PartialEq)]
struct Sides {
    words: [[u32; 32]; 2],
    clock: Input<Clock>,
}

/// A window of registers, callbacks both ways, no bytes.
struct Window;

impl MemoryView for Window {
    const SIZE: u32 = WINDOW;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: WINDOW,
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

/// The window `K` at `base`, which keeps each word.
const fn window<const K: usize>(base: u32) -> Target<Sides> {
    Target {
        base,
        shape: Shape::of::<Window>(),
        read: |sides, _, access| Ok(sides.words[K][access.offset() as usize / 4]),
        write: |sides, _, access, value| {
            sides.words[K][access.offset() as usize / 4] = value;
            Ok(())
        },
    }
}

/// The chip: a master that never wakes, and its interceptor, with no range.
struct Beside;

impl Chip for Beside {
    type State = Sides;
    const TARGETS: &'static [Target<Sides>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<Rom<0x1000>>(),
            read: |_, view, access| sim::memory::read(&mut Rom::<0x1000>, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut Rom::<0x1000>, view, access, value)
            },
        },
        window::<0>(BEFORE),
        Target {
            base: LARGE,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |_, view, access| sim::memory::read(&mut Ram::<RAM_SIZE>, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut Ram::<RAM_SIZE>, view, access, value)
            },
        },
        window::<1>(BEHIND),
    ];
    const MASTERS: &'static [Master<Sides>] = &[Master {
        target: BEFORE,
        wake: |_, _, _| None,
        answer: |_, _, _, _| None,
    }];
    const INTERCEPTORS: &'static [Interceptor<Sides>] = &[Interceptor {
        target: BEFORE,
        catch_up: |_, _, _| {},
    }];
}

impl CortexMChip for Beside {
    const CLOCK: fn(&Sides) -> &Input<Clock> = |sides| &sides.clock;
    const FPU: Fpu = Fpu::FPV5_SINGLE;
}

/// The word at `addr`, of a window or of the RAM.
fn held(core: &CortexM<Beside>, addr: u32) -> u32 {
    let sides = &core.bus().state().words;
    match addr {
        BEFORE..LARGE => sides[0][(addr - BEFORE) as usize / 4],
        BEHIND.. => sides[1][(addr - BEHIND) as usize / 4],
        _ => {
            let at = (addr - LARGE) as usize;
            let ram = core.bus().view(LARGE).expect("the RAM has bytes");
            u32::from_le_bytes(ram[at..at + 4].try_into().expect("four bytes"))
        }
    }
}

/// The thread's S0 to S15 and FPSCR: the words of its context.
fn words() -> [u32; 17] {
    core::array::from_fn(|k| match k {
        16 => FPSCR,
        _ => datum(THREAD, u32::try_from(k).expect("small")),
    })
}

/// A thread with an FP context, its frame's FP words at `context`, stored by the entry where `stored`, else by the lazy
/// save; the handler loads other values over S0 to S15 and FPSCR, and returns.
fn ran(context: u32, stored: bool) -> CortexM<Beside> {
    let fpccr = if stored { ASPEN } else { ASPEN | LSPEN };
    let program = [
        &poke(CPACR, 0xF << 20)[..],
        &poke(FPCCR, fpccr),
        &mov32(5, THREAD),
        &mov32(6, OVER),
        &mov32(7, FPSCR),
        &mov32(4, context - 0x20 + 0x68),
        // VLDMIA r5, {s0-s15} (T2, §C2.4.362); VMSR FPSCR, r7 (T1, §C2.4.407).
        &[0xEC95, 0x0A10, 0xEEE1, 0x7A10],
        // MOVS r7, #0 (T1, §C2.4.119); MOV sp, r4 (T1, §C2.4.120); SVC #0 (T1, §C2.4.250).
        &[0x2700, 0x46A5, 0xDF00, BKPT],
    ];
    // VLDMIA r6, {s0-s15}; VMSR FPSCR, r7; BX lr (T1, §C2.4.29).
    let handler = [0xEC96, 0x0A10, 0xEEE1, 0x7A10, 0x4770];
    let mut bus = Bus::<Beside>::new(Sides {
        words: [[0; 32]; 2],
        clock: clock(),
    });
    let flash = bus.view_mut(FLASH).expect("the flash has bytes");
    let mut put = |addr: u32, bytes: &[u8]| {
        let at = (addr - FLASH) as usize;
        flash[at..at + bytes.len()].copy_from_slice(bytes);
    };
    for n in 0..16 {
        let vector = match n {
            0 => LARGE + 0x400,
            1 => PROGRAM | 1,
            _ => HANDLER | 1,
        };
        put(FLASH + 4 * n, &vector.to_le_bytes());
    }
    put(PROGRAM, &bytes(&program.concat()));
    put(HANDLER, &bytes(&handler));
    for k in 0..32 {
        put(THREAD + 4 * k, &datum(THREAD, k).to_le_bytes());
    }
    let translator = Translator::new().expect("the translator builds");
    let mut core = CortexM::new(config(FLASH, true), bus, translator);
    core.run_until(cycle(1_000));
    assert!(core.stop().is_some(), "the thread halts");
    core
}

/// The context at `context` is stored word by word where each lies, and loaded from there.
fn moves(context: u32) {
    for stored in [false, true] {
        let core = ran(context, stored);
        for (addr, word) in (context..).step_by(4).zip(words()) {
            assert_eq!(held(&core, addr), word, "{addr:#x}, stored: {stored}");
        }
        let fp = &core.state().fp;
        assert_eq!(fp.s()[..16], words()[..16], "stored: {stored}");
        assert_eq!(fp.fpscr(), FPSCR, "stored: {stored}");
    }
}

/// The context's first 2, 8, or 16 words lie below the RAM, whose first bytes hold the others: the offset of the last
/// word, below the limit, is that of a word behind a wrap. And all 17 lie below it, with no wrap.
#[test]
fn a_context_that_begins_below_the_ram() {
    for below in [2, 8, 16, 18] {
        moves(LARGE - 4 * below);
    }
}

/// The last 15, 9, or 1 of the words of the context lie behind the RAM; and none, with a word to spare.
#[test]
fn a_context_that_ends_behind_the_ram() {
    for inside in [2, 8, 16, 18] {
        moves(BEHIND - 4 * inside);
    }
}
