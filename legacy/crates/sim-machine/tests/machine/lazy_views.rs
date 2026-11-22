//! A lazy pin read by the CPU (mmio.md "Register image").
//!
//! A routed read of its part resolves it first, and a view of a register of the part is listed under the cells of
//! the pin's drive, so a write that changes the drive ends the view and the next read sees the new level.

use sim_machine::{EngineConfig, Machine, Memory, Recorder};

use crate::counts::FLASH;
use crate::desc::TestBoard;
use crate::image_kinds::{Asm, SRAM, modes, run, word};
use crate::image_views::{flips_and_mmio, times};
use pad::Pad;
use timed_pad::TimedPad;

/// The [`Pad`] model's window.
const PAD: u32 = 0x4000_3000;
/// The registers' offsets: `OUT` (what the pin drives: 0 strong low, else strong high) and `LVL` (the pin's level).
const OUT: u16 = 0x0;
const LVL: u16 = 0x4;

/// The registers of [`Pad`].
macro_rules! pad_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            OUT @ 0x0 reset 0x0 { V @ 0:32 rw; }
            LVL @ 0x4 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// A part with a lone polled pin `io` that drives what `OUT` says and a `&self` read of its level.
#[sim_regs_macro::model(regs = pad_regs)]
pub mod pad {
    use sim_periph::{Drive, Level, Pin, Polled};

    /// The part's description.
    pub struct Pad {}

    struct Model {
        pub io: Pin<Polled<Level>>,
    }

    impl Model {
        /// Strong high while `OUT` is set, else strong low.
        #[must_use]
        pub fn io(&self) -> Drive {
            Drive::Strong(Level::from(*self.out.v != 0))
        }

        #[read(LVL.V)]
        fn level(&self) -> u32 {
            u32::from(self.io.is_high())
        }
    }
}

/// The test machine in `mode`, counting, with a [`Pad`] at [`PAD`] and `code` in flash.
fn machine(mode: EngineConfig, code: &Asm, part: impl FnOnce(&mut TestBoard)) -> Machine {
    let (mut d, _) = TestBoard::clocked(100_000_000);
    d.jit(mode);
    d.profiler(Recorder::counting());
    d.memory("flash", FLASH, 0x2000, Memory::flash);
    d.memory("sram", SRAM, 0x2000, Memory::ram);
    part(&mut d);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &code.image()));
    m
}

/// A write of `value` to `OUT`, then 200 reads of `LVL` (the window in `r0`), the last stored at `SRAM + at`.
fn drive_and_poll(code: &mut Asm, value: u16, at: u16) {
    code.movs(2, value).str(2, 0, OUT);
    times(code, 200, |c| {
        c.ldr(1, 0, LVL);
    });
    code.str(1, 5, at);
}

#[test]
fn a_view_of_a_part_with_a_lazy_pin_ends_at_a_change_of_the_pin_s_drive() {
    let mut code = Asm::default();
    code.mov32(0, PAD).mov32(5, SRAM);
    drive_and_poll(&mut code, 1, 0);
    drive_and_poll(&mut code, 0, 4);
    drive_and_poll(&mut code, 1, 8);
    for mode in modes() {
        let mut m = machine(mode, &code, |d| {
            let _ = d.mapped("pad", Pad::default(), PAD, 0x400);
        });
        run(&mut m, 50_000);
        assert_eq!([0, 4, 8].map(|k| word(&m, SRAM + k)), [1, 0, 1], "{mode:?}");
        let (flips, mmio) = flips_and_mmio(&mut m);
        assert!(
            flips >= 5,
            "{mode:?}: views came and ended at the writes, {flips} kind flips"
        );
        assert!(mmio < 300, "{mode:?}: {mmio} accesses reached the model");
    }
}

/// [`Pad`] with a drive that reads the time, so its memo is direct.
#[sim_regs_macro::model(regs = pad_regs)]
pub mod timed_pad {
    use sim_periph::{Drive, Level, Now, Pin, Polled};

    /// The part's description.
    pub struct TimedPad {}

    struct Model {
        pub io: Pin<Polled<Level>>,
    }

    impl Model {
        /// Strong high while `OUT` is set, else strong low; it reads the time, which makes its memo direct.
        #[must_use]
        pub fn io(&self) -> Drive {
            let _ = Now::default().instant();
            Drive::Strong(Level::from(*self.out.v != 0))
        }

        #[read(LVL.V)]
        fn level(&self) -> u32 {
            u32::from(self.io.is_high())
        }
    }
}

#[test]
fn a_part_whose_lazy_drive_is_direct_gives_no_view_and_each_read_resolves_it() {
    let mut code = Asm::default();
    code.mov32(0, PAD).mov32(5, SRAM);
    drive_and_poll(&mut code, 1, 0);
    drive_and_poll(&mut code, 0, 4);
    for mode in modes() {
        let mut m = machine(mode, &code, |d| {
            let _ = d.mapped("pad", TimedPad::default(), PAD, 0x400);
        });
        run(&mut m, 50_000);
        assert_eq!([0, 4].map(|k| word(&m, SRAM + k)), [1, 0], "{mode:?}");
        let (flips, mmio) = flips_and_mmio(&mut m);
        assert_eq!(
            flips, 0,
            "{mode:?}: no view while the drive's memo is direct"
        );
        assert!(
            mmio >= 400,
            "{mode:?}: every read reaches the model, {mmio}"
        );
    }
}
