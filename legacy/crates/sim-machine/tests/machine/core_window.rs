//! The core's own register window on the routed path (mmio.md "Details and edge cases", "Guarantees", step 5):
//! a non-pure access ends the block, also a read with an effect; a pure read does not; an NVIC write that pends
//! an enabled interrupt has it taken before the next instruction, and a `CCR` write that changes the translation
//! configuration is seen by the next instruction. Each loop makes its access more than once, so the first access
//! keeps the key's route and the next ones take it, in every execution mode.

use sim_machine::{EngineConfig, Machine, Memory, Recorder};
use sim_profile::Counter;

use crate::desc::TestBoard;
use crate::support::{FLASH, SRAM, us};

/// The program's SRAM words: the mode it runs (written before the run), `DONE` (1 once a loop finished), the
/// `HardFault` count, the IRQ 0 count and the IRQ handler's stacked PCs (one word per entry, from `PCS`).
const MODE: u32 = SRAM;
const DONE: u32 = SRAM + 4;
const TRAPS: u32 = SRAM + 0xC;
const IRQS: u32 = SRAM + 0x10;
const PCS: u32 = SRAM + 0x14;
/// The modes.
const PEND: u32 = 0;
const PURE: u32 = 1;
const READ_EFFECT: u32 = 2;
const CCR_TOGGLE: u32 = 3;
/// Iterations of the read loops.
const READS: u64 = 100;
/// The address of `pend_next`, the instruction after the `NVIC_ISPR0` store.
const PEND_NEXT: u32 = 0x0800_0064;

/// The program, assembled for `0x0800_0000` (arm-none-eabi-as `-mcpu=cortex-m33`, ld `-Ttext=0x08000000`):
///
/// ```text
/// vectors: .word 0x20001000, reset+1, hard+1, hard+1, 12 x hard+1, irq0+1
/// reset:   ldr r0, =SRAM ; ldr r1, [r0] ; movs r4, #100 ; branch on the mode (1 pure, 2 impure, 3 ccr)
/// pend:    NVIC_ISER0 = 1 ; r2 = NVIC_ISPR0 ; movs r4, #2
/// pend_loop: str r1, [r2]                         @ pends IRQ 0
/// pend_next: subs r4, #1 ; bne pend_loop ; b spin
/// pure:    r1 = SYST_CVR, r2 = ICSR, r3 = DWT_CYCCNT
/// pure_loop: ldr r5, [r1] ; ldr r5, [r2] ; ldr r5, [r3] ; subs r4, #1 ; bne pure_loop ; b done
/// impure:  r1 = DHCSR
/// impure_loop: ldr r5, [r1] ; subs r4, #1 ; bne impure_loop ; b done    @ the read clears the sticky bits
/// ccr:     r1 = CCR ; movs r4, #2 ; movs r6, #0
/// ccr_loop: ldr r2, [r1] ; eor r2, r2, #0x10 ; str r2, [r1]           @ DIV_0_TRP toggled
///          udiv r3, r6, r6 ; subs r4, #1 ; bne ccr_loop               @ traps iff DIV_0_TRP is set
/// done:    movs r1, #1 ; str r1, [r0, #4]
/// spin:    b spin
/// irq0:    [SRAM+0x10] += 1 ; [SRAM+0x10 + 4 x count] = stacked PC ; bx lr
/// hard:    [SRAM+0xC] += 1 ; stacked PC += 4 (past the UDIV) ; bx lr
/// ```
const IMAGE: &[u8] = &[
    0x00, 0x10, 0x00, 0x20, 0x45, 0x00, 0x00, 0x08, 0xb3, 0x00, 0x00, 0x08, 0xb3, 0x00, 0x00, 0x08,
    0xb3, 0x00, 0x00, 0x08, 0xb3, 0x00, 0x00, 0x08, 0xb3, 0x00, 0x00, 0x08, 0xb3, 0x00, 0x00, 0x08,
    0xb3, 0x00, 0x00, 0x08, 0xb3, 0x00, 0x00, 0x08, 0xb3, 0x00, 0x00, 0x08, 0xb3, 0x00, 0x00, 0x08,
    0xb3, 0x00, 0x00, 0x08, 0xb3, 0x00, 0x00, 0x08, 0xb3, 0x00, 0x00, 0x08, 0xb3, 0x00, 0x00, 0x08,
    0xa3, 0x00, 0x00, 0x08, 0x4f, 0xf0, 0x00, 0x50, 0x01, 0x68, 0x64, 0x24, 0x01, 0x29, 0x0c, 0xd0,
    0x02, 0x29, 0x13, 0xd0, 0x03, 0x29, 0x16, 0xd0, 0x1a, 0x48, 0x01, 0x21, 0x01, 0x60, 0x1a, 0x4a,
    0x02, 0x24, 0x11, 0x60, 0x01, 0x3c, 0xfc, 0xd1, 0x1a, 0xe0, 0x18, 0x49, 0x18, 0x4a, 0x19, 0x4b,
    0x0d, 0x68, 0x15, 0x68, 0x1d, 0x68, 0x01, 0x3c, 0xfa, 0xd1, 0x0f, 0xe0, 0x16, 0x49, 0x0d, 0x68,
    0x01, 0x3c, 0xfc, 0xd1, 0x0a, 0xe0, 0x15, 0x49, 0x02, 0x24, 0x00, 0x26, 0x0a, 0x68, 0x82, 0xf0,
    0x10, 0x02, 0x0a, 0x60, 0xb6, 0xfb, 0xf6, 0xf3, 0x01, 0x3c, 0xf7, 0xd1, 0x01, 0x21, 0x41, 0x60,
    0xfe, 0xe7, 0x0f, 0x48, 0x03, 0x68, 0x01, 0x33, 0x03, 0x60, 0x06, 0x9d, 0x40, 0xf8, 0x23, 0x50,
    0x70, 0x47, 0x4f, 0xf0, 0x00, 0x50, 0xc3, 0x68, 0x01, 0x33, 0xc3, 0x60, 0x06, 0x9d, 0x04, 0x35,
    0x06, 0x95, 0x70, 0x47, 0x00, 0xe1, 0x00, 0xe0, 0x00, 0xe2, 0x00, 0xe0, 0x18, 0xe0, 0x00, 0xe0,
    0x04, 0xed, 0x00, 0xe0, 0x04, 0x10, 0x00, 0xe0, 0xf0, 0xed, 0x00, 0xe0, 0x14, 0xed, 0x00, 0xe0,
    0x10, 0x00, 0x00, 0x20,
];

/// A Cortex-M33 at 100 MHz with flash and SRAM, `IMAGE` in flash running `mode` in `exec`, after 20 us.
fn run(mode: u32, exec: EngineConfig) -> Machine {
    let (mut d, _) = TestBoard::clocked(100_000_000);
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.memory("sram", SRAM, 0x1000, Memory::ram);
    d.jit(exec);
    d.profiler(Recorder::counting());
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, IMAGE));
    assert!(m.write_memory(MODE, &mode.to_le_bytes()));
    m.run_for(us(20)).unwrap();
    m
}

fn word(m: &Machine, addr: u32) -> u32 {
    let mut b = [0; 4];
    assert!(m.read_memory(addr, &mut b));
    u32::from_le_bytes(b)
}

/// Runs `mode` in each execution mode and gives the machines.
fn in_each_mode(mode: u32) -> Vec<(EngineConfig, Machine)> {
    [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
        EngineConfig::production(),
    ]
    .into_iter()
    .map(|exec| (exec, run(mode, exec)))
    .collect()
}

#[test]
fn an_nvic_write_pending_an_enabled_interrupt_has_it_taken_before_the_next_instruction() {
    for (exec, m) in in_each_mode(PEND) {
        assert_eq!(word(&m, IRQS), 2, "{exec:?}: both stores pend IRQ 0");
        assert_eq!(
            [word(&m, PCS), word(&m, PCS + 4)],
            [PEND_NEXT; 2],
            "{exec:?}: the return address is the instruction after the store, generic and routed"
        );
    }
}

#[test]
fn a_ccr_write_ends_the_block_and_the_next_instruction_sees_the_new_configuration() {
    for (exec, mut m) in in_each_mode(CCR_TOGGLE) {
        assert_eq!(word(&m, DONE), 1, "{exec:?}");
        assert_eq!(
            word(&m, TRAPS),
            1,
            "{exec:?}: the UDIV after the setting store traps, the one after the clearing store does not"
        );
        assert_eq!(
            m.profiler().counts()[Counter::Flushes],
            2,
            "{exec:?}: one flush per change"
        );
    }
}

/// In generated code (the blocks the dispatcher entered: `blocks` less `chained`), a loop whose reads end the
/// block returns to the dispatcher once per iteration; a loop of pure reads does not.
#[test]
fn a_pure_read_of_the_core_does_not_end_the_block_and_a_read_with_an_effect_does() {
    let dispatched = |mode| {
        let mut machines = in_each_mode(mode);
        for (exec, m) in &machines {
            assert_eq!(word(m, DONE), 1, "{exec:?}, mode {mode}");
        }
        let (exec, mut m) = machines.swap_remove(0);
        assert_eq!(exec, EngineConfig::compile_first());
        let c = m.profiler().counts();
        c[Counter::Blocks] - c[Counter::Chained]
    };
    let pure = dispatched(PURE);
    let effect = dispatched(READ_EFFECT);
    assert!(
        pure < READS / 4,
        "pure reads (CVR, ICSR, CYCCNT): {pure} dispatches"
    );
    assert!(effect >= READS, "DHCSR reads: {effect} dispatches");
}
