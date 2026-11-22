//! The Default Stub as a bus target of the core (peripheral-model.md "Default stub", acceptance-boot S1): placed
//! in the system bus or on the external PPB (the window of the U585 DBGMCU, `0xE004_4000`), it answers loads and
//! stores like any register window, `LDREX`/`STREX` included, and warns once per register.

use sim_cortex_m::CortexM;
use sim_machine::{Memory, Warned};
use sim_periph::{Power, Warning};
use sim_periph_generic::Supply;

use crate::desc::TestBoard;
use crate::support::{FLASH, SRAM, us};

/// The registers of the stubbed peripheral: `ID` (0x0, read-only, reset 0x1234) and `CR` (0x4, read-write, reset
/// 0x10), both `unmodeled`.
macro_rules! stubbed_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            window 0x400;
            ID @ 0x0 reset 0x1234 unmodeled { V @ 0:16 ro; }
            CR @ 0x4 reset 0x10 unmodeled { V @ 0:8 rw; }
        } }
    };
}

/// The stubbed peripheral in the form of the generated Default Stubs (`sim_periph_stm32::u585_stubs`): every
/// register `unmodeled` (storage by its field modes, one warning at its first access), sub-word accesses on their
/// byte lanes without a warning.
#[sim_regs_macro::model(regs = stubbed_regs)]
mod stubbed {
    /// The stubbed peripheral's description.
    pub struct Stubbed {}

    struct Model {}
}

/// The vector table (SP at the top of the first 4 KiB of SRAM, reset handler at 0x08) and the reset handler,
/// on the register at `cr`: `LDREX r0` (sets the monitor), `r0 += 1`, `STREX r2` (passes, stores), `LDR r3`,
/// `STREX r7` (monitor clear: fails, no store), `LDR r5`, `LDR r6` of the word before `cr`, then `b .`.
fn program(cr: u32) -> Vec<u8> {
    let mut code = Vec::new();
    code.extend_from_slice(&(SRAM + 0x1000).to_le_bytes());
    code.extend_from_slice(&(FLASH + 8 + 1).to_le_bytes());
    for half in [
        0x4906_u16, // 0x08 ldr r1, [pc, #24] -> 0x24
        0xE851,     // 0x0A ldrex r0, [r1]
        0x0F00,     //
        0x3001,     // 0x0E adds r0, #1
        0xE841,     // 0x10 strex r2, r0, [r1]
        0x0200,     //
        0x680B,     // 0x14 ldr r3, [r1]
        0xE841,     // 0x16 strex r7, r0, [r1]
        0x0700,     //
        0x680D,     // 0x1A ldr r5, [r1]
        0xF851,     // 0x1C ldr r6, [r1, #-4]
        0x6C04,     //
    ] {
        code.extend_from_slice(&half.to_le_bytes());
    }
    code.extend_from_slice(&0xE7FE_u16.to_le_bytes()); // 0x20 b . (stops the fall-through)
    code.extend_from_slice(&0_u16.to_le_bytes()); // 0x22 padding
    code.extend_from_slice(&cr.to_le_bytes()); // 0x24 literal
    code
}

/// The registers `r0` to `r7` after the program ran on a stub at `base`, and the warnings it raised. The core's
/// external PPB interface is on the bus matrix too ([`TestBoard`] attaches it), as the U585's is.
fn run(base: u32) -> ([u32; 8], Vec<Warned>) {
    let (mut d, _hclk) = TestBoard::clocked(100_000_000);
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.memory("sram", SRAM, 0x1000, Memory::ram);
    let vdd = d.part("vdd", Supply::builder().initial(Power::On).build());
    vdd.power().to(d.cpu.power());
    let _ = d.mapped("stub", stubbed::Stubbed::default(), base, 0x400);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &program(base + 4)));
    m.run_for(us(10)).unwrap();
    let r = m.core::<CortexM>().unwrap().registers().r;
    (
        [r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7]],
        m.take_warnings().kept,
    )
}

#[test]
fn ldrex_and_strex_on_a_stub_behave_as_on_any_register_window() {
    let base = 0x4000_0000;
    let ([r0, r1, r2, r3, r4, r5, r6, r7], warnings) = run(base);
    assert_eq!(r0, 0x11, "the incremented value");
    assert_eq!(r4, 0, "never written: the program stops at its branch");
    assert_eq!(r1, base + 4);
    assert_eq!(r2, 0, "STREX with the monitor set stores");
    assert_eq!(
        r3, 0x11,
        "the reset value LDREX loaded, plus 1, is read back"
    );
    assert_eq!(r7, 1, "STREX with the monitor clear fails without a fault");
    assert_eq!(r5, 0x11, "and stores nothing");
    assert_eq!(r6, 0x1234, "the read-only ID");
    let warned: Vec<Warning> = warnings.iter().map(|w| w.warning).collect();
    assert_eq!(
        warned,
        [
            Warning::Unmodeled { offset: 4 },
            Warning::Unmodeled { offset: 0 },
        ],
        "one warning per register"
    );
}

#[test]
fn a_stub_on_the_external_ppb_answers_the_core() {
    // The U585 DBGMCU window (DBGMCU_CR at 0xE004_4004): outside the core's own window (0xE000_0000-0xE000_EFFF).
    // The exclusives themselves are in `exclusives_on_the_external_ppb_bypass_the_monitor`.
    let base = 0xE004_4000;
    let ([r0, _, r2, r3, r4, _, r6, _], warnings) = run(base);
    assert_eq!((r0, r2, r3, r4, r6), (0x11, 0, 0x11, 0, 0x1234));
    assert_eq!(warnings.len(), 2);
}

/// Exclusives on the external PPB bypass the local monitor [100230 r1p0-08 §C.9 p.125]: `LDREX` does not set
/// it, and `STREX` reports success (0) and stores, with the monitor clear, again and again. (On the system bus
/// the second `STREX` fails, see the first test.)
#[test]
fn exclusives_on_the_external_ppb_bypass_the_monitor() {
    let ([r0, _, r2, r3, _, r5, r6, r7], warnings) = run(0xE004_4000);
    assert_eq!(r0, 0x11, "LDREX loads the register");
    assert_eq!(r2, 0, "the first STREX succeeds without a reservation");
    assert_eq!(r3, 0x11, "and stores");
    assert_eq!(r7, 0, "the second STREX succeeds too: no monitor to lose");
    assert_eq!((r5, r6), (0x11, 0x1234));
    assert_eq!(warnings.len(), 2);
}
