//! The author's tests of the core's own registers (specs/architecture/interrupts.md, "The core's own
//! registers"): ICSR and SHPR1 to SHPR3 as a program reads and writes them, the accesses that are bus faults, the
//! unprivileged forms, a frame there, the instructions of several transfers, and the exception that a store makes due,
//! taken at the boundary after it in the same run. Each scenario runs once to its halt in one run, on a chip without
//! models, and once cut at every cycle, and ends alike. Every expected value is worked out by hand from the rule of
//! DDI0553 rB.z cited at its test, or from the board's answer at its place in the spike's report
//! (specs/planned/interrupts/spikes/board-programs.md at f1260dc14, "The options and the accesses", here "the
//! spike"), never taken from a run of the code. The cycles are the test's cost classes: SVC and BKPT 3, an entry 12, a
//! return 10, BX 3, others 1. The encodings were checked with the pinned `arm-none-eabi-as`.

use super::{
    BFARVALID, BKPT, BX_LR, CODE, FLASH, FORCED, HARD_FAULT, MSP, Machine, PRECISERR, SV_CALL, SVC,
    T, THREAD_MSP, UNALIGNED, cost, handler, machine,
};
use sim::CoreState;
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits, Stop};
use sim_engine::__private::stats;
use sim_model_cortex_m::unpredictable::m33;
use sim_test_support::allocations;

/// ICSR [§D1.2.126 p.1675] and SHPR1 to SHPR3 [§D1.2.234 p.1844, §D1.2.235 p.1846, §D1.2.236 p.1847].
const ICSR: u32 = 0xE000_ED04;
const SHPR1: u32 = 0xE000_ED18;
const SHPR2: u32 = 0xE000_ED1C;
const SHPR3: u32 = 0xE000_ED20;
/// SHCSR, the word after SHPR3 [§D1.2.233 p.1836], which isn't built.
const SHCSR: u32 = 0xE000_ED24;

/// ICSR's bits [§D1.2.126 p.1675-1679].
const PENDNMISET: u32 = 1 << 31;
const PENDNMICLR: u32 = 1 << 30;
const PENDSVSET: u32 = 1 << 28;
const PENDSVCLR: u32 = 1 << 27;
const PENDSTSET: u32 = 1 << 26;
const PENDSTCLR: u32 = 1 << 25;
const RETTOBASE: u32 = 1 << 11;

/// The exception numbers of `BusFault`, `PendSV`, and `SysTick` [§B3.9 p.80].
const BUS_FAULT: u32 = 5;
const PEND_SV: u32 = 14;
const SYS_TICK: u32 = 15;
/// SHCSR's BUSFAULTENA [§D1.2.233 p.1836], and BFSR's STKERR, CFSR bit 12 [§D1.2.7 p.1467-1469].
const BUSFAULTENA: u32 = 1 << 17;
const STKERR: u32 = 1 << 12;

/// The single accesses of r0 at \[r1\]: STR, STRH, STRB, LDR, LDRH, LDRB (T1), LDRSB (T1), and LDRSH (T1).
const STR: &[u16] = &[0x6008];
const STRH: &[u16] = &[0x8008];
const STRB: &[u16] = &[0x7008];
const LDR: &[u16] = &[0x6808];
const LDRH: &[u16] = &[0x8808];
const LDRB: &[u16] = &[0x7808];
const LDRSB: &[u16] = &[0xF991, 0x0000];
const LDRSH: &[u16] = &[0xF9B1, 0x0000];
/// The unprivileged forms of r0 at \[r1\], each with its width in bytes: LDRT, LDRHT, LDRBT, LDRSBT, LDRSHT, STRT,
/// STRHT, and STRBT (T1).
const UNPRIVILEGED: [(&[u16], u32); 8] = [
    (&[0xF851, 0x0E00], 4),
    (&[0xF831, 0x0E00], 2),
    (&[0xF811, 0x0E00], 1),
    (&[0xF911, 0x0E00], 1),
    (&[0xF931, 0x0E00], 2),
    (&[0xF841, 0x0E00], 4),
    (&[0xF821, 0x0E00], 2),
    (&[0xF801, 0x0E00], 1),
];
/// NOP; MOVS r2, #9; MOVS r5, #9; ITTT EQ; MOVS (MOVEQ) r3, #7.
const NOP: u16 = 0xBF00;
const MOVS_R2_9: u16 = 0x2209;
const MOVS_R5_9: u16 = 0x2509;
const ITTT_EQ: u16 = 0xBF02;
const MOVS_R3_7: u16 = 0x2307;

/// The machine of `build` once it halts, and the pc: in one run, and by runs cut at every cycle, which end the same,
/// the whole state, the cycles, and the memory.
fn halted(build: impl Fn() -> Machine) -> (Machine, u32) {
    let mut whole = build();
    let pc = whole.halt();
    let mut cut = build();
    let stop = Stop::Halted;
    loop {
        match cut.run(1) {
            CoreState::Running => assert!(cut.cycles < 10_000, "a halt"),
            end @ CoreState::Stopped { .. } => {
                assert_eq!(end, CoreState::Stopped { stop, pc }, "cut");
                break;
            }
        }
    }
    assert_eq!((cut.state(), cut.cycles), (whole.state(), whole.cycles));
    assert!(
        cut.core.bus() == whole.core.bus(),
        "the memory of the cut run"
    );
    (whole, pc)
}

/// `code`, then a BKPT.
fn then_halt(code: &[u16]) -> Vec<u16> {
    [code, &[BKPT]].concat()
}

/// The machine once the program `code` halts in the state that `setup` leaves at its start.
fn ran(
    code: &[u16],
    handlers: &[(u32, &[u16])],
    setup: impl Fn(&mut Armv8mState),
) -> (Machine, u32) {
    halted(|| {
        let mut m = machine(code, handlers);
        setup(m.state_mut());
        m
    })
}

/// The machine once `access` at `addr` with r0 `value` completes: the BKPT after it halts, no exception taken.
fn accessed(
    access: &[u16],
    (addr, value): (u32, u32),
    setup: impl Fn(&mut Armv8mState),
) -> Machine {
    let (m, pc) = ran(&then_halt(access), &[], |s| {
        setup(s);
        (s.r[0], s.r[1]) = (value, addr);
    });
    let end = CODE + 2 * u32::try_from(access.len()).expect("a short program");
    assert_eq!(pc, end, "{access:x?} at {addr:#x}");
    m
}

/// What the load `access` at `addr` gives in the state of `setup`.
fn loaded(access: &[u16], addr: u32, setup: impl Fn(&mut Armv8mState)) -> u32 {
    accessed(access, (addr, 0xDEAD_BEEF), setup).state().r[0]
}

/// PRIMASK set, which holds every pending exception of a configurable priority [§B3.13 p.94], in Thread mode.
fn masked(s: &mut Armv8mState) {
    s.primask = 1;
}

/// `PendSV` and `SysTick`'s exception pending under PRIMASK.
fn both_pending(s: &mut Armv8mState) {
    masked(s);
    s.pending = 1 << PEND_SV | 1 << SYS_TICK;
}

/// The access `access` at `addr` with r0 `value` is a precise bus fault with its address in BFAR [§D1.2.6 p.1466,
/// §D1.2.7 p.1467-1469], in the state of `setup`, `HardFault`'s by escalation [§E2.1.117 p.1969-1970]: the pending bits
/// and the priorities stay [§B8.2 p.267, RNSWG], r0 too, and the instruction charges no cycle.
fn refused(access: &[u16], (addr, value): (u32, u32), setup: impl Fn(&mut Armv8mState)) {
    let start = |s: &mut Armv8mState| {
        setup(s);
        (s.r[0], s.r[1]) = (value, addr);
    };
    let before = {
        let mut m = machine(&then_halt(access), &[]);
        start(m.state_mut());
        *m.state()
    };
    let (m, pc) = ran(&then_halt(access), &[], start);
    let at = format!("{access:x?} at {addr:#x}");
    assert_eq!(pc, handler(HARD_FAULT), "{at}");
    let active = before.active | 1 << HARD_FAULT;
    let cfsr = PRECISERR | BFARVALID;
    let taken = (HARD_FAULT, active, before.pending, cfsr, FORCED);
    assert_eq!(m.taken(), taken, "{at}");
    let s = m.state();
    assert_eq!((s.bfar, s.shpr), (addr, before.shpr), "{at}");
    assert_eq!((s.r[0], m.frame(MSP - 0x20)[6]), (value, CODE), "{at}");
    assert_eq!(m.cycles, 12 + 3, "{at}");
}

// ---- a store that makes an exception due ----

/// A store of PENDSVSET pends `PendSV` [§D1.2.126 p.1676], due at once in Thread mode with no mask [§B3.13 p.93]: taken
/// at the boundary after the store, in the same run, its return address the next instruction's [§B3.18 p.105], the
/// pending bit clear and the exception active [§E2.1.16 p.1932-1933]. The store charges its cycle.
#[test]
fn a_store_of_pendsvset_is_followed_by_pendsv_s_entry() {
    let (m, pc) = ran(&[0x6008, MOVS_R2_9, BKPT], &[], |s| {
        (s.r[0], s.r[1]) = (PENDSVSET, ICSR);
    });
    assert_eq!(pc, handler(PEND_SV));
    assert_eq!(m.taken(), (PEND_SV, 1 << PEND_SV, 0, 0, 0));
    assert_eq!(m.frame(MSP - 0x20)[6..], [CODE + 2, T]);
    assert_eq!((m.state().r[2], m.state().lr), (0, THREAD_MSP));
    assert_eq!(m.cycles, 1 + 12 + 3);
}

/// The same with the store as the last instruction of a block of the cap, 48, after 47 NOPs, and with the handler's
/// return, after which the program goes on: the whole run is one.
#[test]
fn a_store_that_asks_at_a_block_s_end_is_followed_by_the_entry_and_the_program_goes_on() {
    let mut code = vec![NOP; 47];
    code.extend([0x6008, MOVS_R2_9, BKPT]);
    let setup = |s: &mut Armv8mState| (s.r[0], s.r[1]) = (PENDSTSET, ICSR);
    let (m, pc) = ran(&code, &[], setup);
    assert_eq!(pc, handler(SYS_TICK));
    assert_eq!(m.frame(MSP - 0x20)[6], CODE + 96);
    assert_eq!(m.cycles, 47 + 1 + 12 + 3);
    let (m, pc) = ran(&code, &[(SYS_TICK, &[MOVS_R5_9, BX_LR])], setup);
    assert_eq!((pc, m.state().r[2], m.state().r[5]), (CODE + 98, 9, 9));
    assert_eq!(m.taken(), (0, 0, 0, 0, 0));
    assert_eq!(m.cycles, 47 + 1 + 12 + (1 + 3 + 10) + 1 + 3);
}

/// The store inside an IT block, `ITTT EQ`: the frame's RETPSR holds ITSTATE after it, `0b0000_0100`, IT\[7:2\] at bits
/// 15:10 [§D1.2.221 p.1817], and the block goes on after the return. Where the condition fails, nothing pends.
#[test]
fn a_store_that_asks_inside_an_it_block_keeps_the_block_s_state() {
    let code = [ITTT_EQ, 0x6008, MOVS_R2_9, MOVS_R3_7, BKPT];
    let with = |z: u32| {
        move |s: &mut Armv8mState| {
            (s.r[0], s.r[1], s.z) = (PENDSVSET, ICSR, z);
        }
    };
    let (m, pc) = ran(&code, &[], with(1));
    assert_eq!((pc, m.state().r[2]), (handler(PEND_SV), 0));
    let retpsr = 1 << 30 | T | 1 << 10;
    assert_eq!(m.frame(MSP - 0x20)[6..], [CODE + 4, retpsr]);
    let (m, pc) = ran(&code, &[(PEND_SV, &[MOVS_R5_9, BX_LR])], with(1));
    let s = m.state();
    assert_eq!((pc, s.r[2], s.r[3], s.r[5]), (CODE + 8, 9, 7, 9));
    let (m, pc) = ran(&code, &[], with(0));
    assert_eq!((pc, m.state().r[2]), (CODE + 8, 0));
    assert_eq!(m.taken(), (0, 0, 0, 0, 0));
}

/// In a handler of higher priority `PendSV` pends and isn't due [§B3.13 p.93]: the handler runs on, and its return
/// tail-chains into it [§E2.1.400 p.2079], with the frame of the SVC.
#[test]
fn a_store_of_pendsvset_in_a_handler_of_higher_priority_waits_for_its_return() {
    let svcall: &[u16] = &[0x6008, MOVS_R5_9, BX_LR];
    let (m, pc) = ran(&[SVC, BKPT], &[(SV_CALL, svcall)], |s| {
        (s.r[0], s.r[1]) = (PENDSVSET, ICSR);
        (s.shpr[1], s.shpr[2]) = (0x20 << 24, 0x40 << 16);
    });
    assert_eq!((pc, m.state().r[5]), (handler(PEND_SV), 9));
    assert_eq!(m.taken(), (PEND_SV, 1 << PEND_SV, 0, 0, 0));
    assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2);
    assert_eq!(m.cycles, 3 + 12 + (1 + 1 + 3) + 10 + 12 + 3);
}

/// A store to SHPR3 that raises the priority of a pending `PendSV` above BASEPRI makes it due [§B3.13 p.93, §E2.1.128
/// p.1978]: a byte store of `PRI_14` at 0x20 under BASEPRI 0x40. One at BASEPRI's value doesn't.
#[test]
fn a_store_of_a_priority_that_makes_a_pending_exception_due_is_followed_by_its_entry() {
    let setup = |priority| {
        move |s: &mut Armv8mState| {
            (s.r[0], s.r[1]) = (priority, SHPR3 + 2);
            (s.pending, s.basepri, s.shpr[2]) = (1 << PEND_SV, 0x40, 0x80 << 16);
        }
    };
    let (m, pc) = ran(&then_halt(STRB), &[], setup(0x20));
    assert_eq!((pc, m.state().shpr[2]), (handler(PEND_SV), 0x20 << 16));
    assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2);
    let (m, pc) = ran(&then_halt(STRB), &[], setup(0x40));
    assert_eq!((pc, m.state().pending), (CODE + 2, 1 << PEND_SV));
}

/// A store that pends `PendSV` under PRIMASK makes nothing due, so it returns as any store: the run enters the
/// generated code as often as with a store into the RAM.
#[test]
fn a_store_that_makes_nothing_due_stays_in_its_block() {
    let entries = |addr: u32, pending: u32| {
        let mut m = machine(&then_halt(STR), &[]);
        let s = m.state_mut();
        (s.r[0], s.r[1], s.primask) = (PENDSVSET, addr, 1);
        assert_eq!(m.halt(), CODE + 2);
        assert_eq!(m.state().pending, pending);
        stats(&m.translator).entries
    };
    assert_eq!(entries(ICSR, 1 << PEND_SV), entries(MSP, 0));
}

/// A loop of yields, the store and a branch, with a handler that returns: once warm it allocates nothing
/// (coding-guidelines.md, "Runtime hygiene").
#[test]
fn a_steady_state_of_stores_that_pend_pendsv_allocates_nothing() {
    // STR r0, [r1]; B to it (T2, -6).
    let mut m = machine(&[0x6008, 0xE7FD], &[(PEND_SV, &[BX_LR])]);
    let s = m.state_mut();
    (s.r[0], s.r[1]) = (PENDSVSET, ICSR);
    assert_eq!(m.run(5_000), CoreState::Running);
    let mut end = None;
    let counted = allocations(|| end = Some(m.run(50_000)));
    assert_eq!((end, counted), (Some(CoreState::Running), 0));
}

// ---- ICSR ----

/// ICSR's word with `PendSV` and `SysTick`'s exception pending under PRIMASK, in Thread mode: PENDSVSET, PENDSTSET, and
/// VECTPENDING 14, the lower number of one priority [§D1.2.126 p.1676-1679, §B3.13 p.95]; the CLR bits read zero, and
/// RETTOBASE reads 0 in Thread mode (the spike, "ICSR in detail").
#[test]
fn icsr_reads_what_pends_under_primask() {
    let word = loaded(LDR, ICSR, both_pending);
    assert_eq!(word, PENDSVSET | PENDSTSET | PEND_SV << 12);
    assert_eq!(loaded(LDR, ICSR, |_| {}), 0, "nothing pends");
}

/// A byte or a halfword load of ICSR gives its lanes of the word `0x1400_E000` (the spike, "The accesses"), extended as
/// its instruction says.
#[test]
fn a_narrow_load_of_icsr_gives_its_lanes() {
    for (lane, byte) in [(0, 0x00), (1, 0xE0), (2, 0x00), (3, 0x14)] {
        assert_eq!(loaded(LDRB, ICSR + lane, both_pending), byte, "{lane}");
    }
    for (lane, half) in [(0, 0xE000), (2, 0x1400)] {
        assert_eq!(loaded(LDRH, ICSR + lane, both_pending), half, "{lane}");
    }
    assert_eq!(loaded(LDRSB, ICSR + 1, both_pending), 0xFFFF_FFE0);
    assert_eq!(loaded(LDRSH, ICSR, both_pending), 0xFFFF_E000);
}

/// A byte or a halfword store of ICSR acts on its lanes alone, with the register's low bits: 0x14 to the top byte pends
/// `PendSV` and `SysTick`'s exception (the spike, "The accesses"), 0x0A clears both; the other lanes hold no bit that a
/// write changes.
#[test]
fn a_narrow_store_of_icsr_acts_on_its_lanes() {
    let both = 1 << PEND_SV | 1 << SYS_TICK;
    for (access, addr, value, before, after) in [
        (STRB, ICSR + 3, 0x14, 0, both),
        (STRB, ICSR + 3, 0x0A, both, 0),
        (STRB, ICSR + 3, 0xFFFF_FF10, 0, 1 << PEND_SV),
        (STRB, ICSR + 2, 0xFF, 0, 0),
        (STRB, ICSR, 0xFF, both, both),
        (STRH, ICSR + 2, 0x0400, 0, 1 << SYS_TICK),
        (STRH, ICSR + 2, 0xFFFF_0800, both, 1 << SYS_TICK),
        (STRH, ICSR, 0xFFFF, both, both),
        (STRB, ICSR, 0x1400_0000, 0, 0),
        (STRH, ICSR, 0x1400_0000, 0, 0),
    ] {
        let m = accessed(access, (addr, value), |s| {
            masked(s);
            s.pending = before;
        });
        assert_eq!(m.state().pending, after, "{value:#x} at {addr:#x}");
    }
}

/// A write of 1 to a SET bit pends and to a CLR bit clears, each exception's alone, and a write of 0 does nothing
/// [§D1.2.126 p.1676-1678]; the read-only bits take no write. A SET bit with its CLR bit, UNKNOWN there, toggles the
/// pending state (the spike, "The accesses").
#[test]
fn the_set_and_clear_bits_of_icsr_change_what_pends() {
    let (sv, st) = (1 << PEND_SV, 1 << SYS_TICK);
    for (value, before, after) in [
        (PENDSVSET, 0, sv),
        (PENDSTSET, sv, sv | st),
        (PENDSVCLR, sv | st, st),
        (PENDSTCLR, sv | st, sv),
        (PENDSVCLR, 0, 0),
        (0, sv | st, sv | st),
        (0x01FF_FFFF, sv, sv),
        (PENDSVSET | PENDSVCLR, 0, sv),
        (PENDSVSET | PENDSVCLR, sv | st, st),
        (PENDSTSET | PENDSTCLR, 0, st),
        (PENDSTSET | PENDSTCLR, sv | st, sv),
        (PENDSVSET | PENDSTCLR, st, sv),
    ] {
        let m = accessed(STR, (ICSR, value), |s| {
            masked(s);
            s.pending = before;
        });
        assert_eq!(m.state().pending, after, "{value:#x} with {before:#x}");
    }
}

/// In a handler VECTACTIVE is IPSR's number, and RETTOBASE is 1 with one exception active and 0 with two [§D1.2.126
/// p.1679]. In Thread mode, where RETTOBASE is UNKNOWN, it reads 0 (the spike, "ICSR in detail"), also with one active.
#[test]
fn icsr_reads_the_active_exception_and_whether_it_is_the_only_one() {
    let read = |others: u32| {
        loaded(LDR, ICSR, move |s| {
            (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL | others);
        })
    };
    assert_eq!(read(0), RETTOBASE | SV_CALL);
    assert_eq!(read(1 << BUS_FAULT), SV_CALL);
    let thread = loaded(LDR, ICSR, |s| s.active = 1 << SV_CALL);
    assert_eq!(thread, 0);
}

/// VECTPENDING is the pending exception of the highest priority, the lowest value, then the lowest number [§D1.2.126
/// p.1679, §B3.13 p.95], also in a handler of higher priority, which it doesn't preempt (the spike, the program
/// `preempt`).
#[test]
fn icsr_names_the_pending_exception_of_the_highest_priority() {
    for (shpr3, named) in [(0x4080_0000, SYS_TICK), (0x8080_0000, PEND_SV)] {
        let word = loaded(LDR, ICSR, |s| {
            both_pending(s);
            s.primask = 0;
            (s.ipsr, s.active, s.shpr[2]) = (SV_CALL, 1 << SV_CALL, shpr3);
        });
        let pending = PENDSVSET | PENDSTSET | named << 12;
        assert_eq!(word, pending | RETTOBASE | SV_CALL, "{shpr3:#x}");
    }
}

/// A store with PENDNMISET or PENDNMICLR is refused, since no NMI is built (specs/architecture/interrupts.md, "The
/// parts built"), and leaves the register as it was, also with PENDSVSET in the same store [§B8.2 p.267, RNSWG]. The
/// NMI's pending state reads 0.
#[test]
fn a_store_of_an_nmi_bit_is_refused_whole() {
    for value in [
        PENDNMISET,
        PENDNMICLR,
        PENDNMISET | PENDSVSET,
        PENDNMICLR | PENDSVCLR | PENDSTSET,
    ] {
        refused(STR, (ICSR, value), both_pending);
        refused(STR, (ICSR, value), masked);
    }
    refused(STRB, (ICSR + 3, 0x90), masked);
    refused(STRH, (ICSR + 2, 0x9000), masked);
}

// ---- SHPR1 to SHPR3 ----

/// What each SHPR reads after a store of ones: on a core of `bits` priority bits.
fn after_ones(bits: u8) -> [u32; 3] {
    let build = || {
        // STM r1, {r2-r4}; LDM r1, {r2-r4} (T2).
        let mut m = machine(&[0xE881, 0x001C, 0xE891, 0x001C, BKPT], &[]);
        let config = Armv8mConfig {
            priority_bits: PriorityBits::new(bits).expect("3 to 8 priority bits"),
            dsp: true,
        };
        let mut arch = Armv8m::new(config, cost)
            .expect("the test's costs fit a charge")
            .with_unpredictable(m33);
        arch.reset(m.core.bus(), FLASH, true);
        *m.core.arch_mut() = arch;
        let s = m.state_mut();
        (s.r[1], s.r[2], s.r[3], s.r[4]) = (SHPR1, u32::MAX, u32::MAX, u32::MAX);
        m
    };
    let (m, pc) = halted(build);
    assert_eq!(pc, CODE + 8);
    let s = m.state();
    assert_eq!(s.shpr, [s.r[2], s.r[3], s.r[4]]);
    s.shpr
}

/// The fields that exist without the Security Extension, `MemManage`'s, `BusFault`'s, `UsageFault`'s, `SVCall`'s,
/// `DebugMonitor`'s, `PendSV`'s, and `SysTick`'s, hold the implemented bits, their top ones, and the rest read as zero
/// [§D1.2.234 p.1844-1845, §D1.2.235 p.1846, §D1.2.236 p.1847-1848]: with 4 bits as the board does (the spike, "The
/// options"), and with 3 and with 8.
#[test]
fn the_shprs_keep_the_implemented_priority_bits() {
    assert_eq!(after_ones(4), [0x00F0_F0F0, 0xF000_0000, 0xF0F0_00F0]);
    assert_eq!(after_ones(3), [0x00E0_E0E0, 0xE000_0000, 0xE0E0_00E0]);
    assert_eq!(after_ones(8), [0x00FF_FFFF, 0xFF00_0000, 0xFFFF_00FF]);
}

/// A byte or a halfword of an SHPR is its lanes, and the store of one leaves the others [§D1.2.234 p.1844].
#[test]
fn a_narrow_access_of_an_shpr_is_its_lanes() {
    let held = |s: &mut Armv8mState| s.shpr = [0x0010_2030, 0x4000_0000, 0x5060_0070];
    for (access, addr, value, after) in [
        (
            STRB,
            SHPR1 + 1,
            0xFFFF_FFA7,
            [0x0010_A030, 0x4000_0000, 0x5060_0070],
        ),
        (
            STRH,
            SHPR1 + 2,
            0xBBC1,
            [0x00C0_2030, 0x4000_0000, 0x5060_0070],
        ),
        (
            STRB,
            SHPR2 + 3,
            0xD0,
            [0x0010_2030, 0xD000_0000, 0x5060_0070],
        ),
        (STRH, SHPR3, 0xE0E0, [0x0010_2030, 0x4000_0000, 0x5060_00E0]),
        (
            STRB,
            SHPR3 + 1,
            0xF0,
            [0x0010_2030, 0x4000_0000, 0x5060_0070],
        ),
    ] {
        let m = accessed(access, (addr, value), held);
        assert_eq!(m.state().shpr, after, "{value:#x} at {addr:#x}");
    }
    for (access, addr, value) in [
        (LDRB, SHPR1 + 2, 0x10),
        (LDRH, SHPR1, 0x2030),
        (LDRB, SHPR2 + 3, 0x40),
        (LDRH, SHPR3 + 2, 0x5060),
        (LDR, SHPR3, 0x5060_0070),
    ] {
        assert_eq!(loaded(access, addr, held), value, "{addr:#x}");
    }
    let high = |s: &mut Armv8mState| s.shpr[2] = 0x90 << 24;
    assert_eq!(loaded(LDRSB, SHPR3 + 3, high), 0xFFFF_FF90);
}

// ---- the accesses that are bus faults ----

/// Thread mode with CONTROL.nPRIV 1 is unprivileged [§E2.1.67 p.1949]: a load or a store of a built register is a bus
/// fault [§B8.2 p.267], its address in BFAR and the register unchanged (the spike, "The accesses"). In Handler mode the
/// bit changes nothing.
#[test]
fn an_unprivileged_access_is_a_bus_fault() {
    let unprivileged = |s: &mut Armv8mState| {
        both_pending(s);
        s.control = 1;
        s.shpr = [0x10, 0x2000_0000, 0x3040_0000];
    };
    for addr in [ICSR, SHPR1, SHPR2, SHPR3] {
        refused(LDR, (addr, 0x5A), unprivileged);
        refused(STR, (addr, PENDSVCLR), unprivileged);
    }
    refused(LDRB, (SHPR3 + 2, 0x5A), unprivileged);
    refused(STRB, (SHPR3 + 2, 0x80), unprivileged);
    refused(STRH, (ICSR + 2, 0x0800), unprivileged);
    let word = loaded(LDR, ICSR, |s| {
        (s.control, s.ipsr, s.active) = (1, SV_CALL, 1 << SV_CALL);
    });
    assert_eq!(word, RETTOBASE | SV_CALL);
}

/// An address of the System Control Space, `0xE000_E000` to `0xE000_EFFF` [§B8.2 p.266], without a built register is a
/// bus fault (specs/architecture/interrupts.md, "The parts built"), as each address beside the space, which no target
/// holds: ICTR's word, `SYST_CALIB`, `NVIC_ISER0`, `NVIC_IPR0`, CPUID, VTOR, CCR, SHCSR, and the space's first and last
/// words.
#[test]
fn an_address_without_a_built_register_is_a_bus_fault() {
    for addr in [
        0xE000_DFFC,
        0xE000_E000,
        0xE000_E004,
        0xE000_E01C,
        0xE000_E100,
        0xE000_E400,
        0xE000_ED00,
        0xE000_ED08,
        0xE000_ED14,
        SHCSR,
        0xE000_EFFC,
        0xE000_F000,
    ] {
        refused(LDR, (addr, 0x5A), masked);
        refused(STR, (addr, u32::MAX), masked);
        refused(LDRB, (addr + 3, 0x5A), masked);
        refused(STRH, (addr + 2, u32::MAX), masked);
    }
}

/// An unaligned access of the System Control Space, Device memory, is UNALIGNED before it reaches a register [§E2.1.419
/// p.2088 lines 40-47] (the spike, "The accesses"): the pending bits stay, and BFAR has no address.
#[test]
fn an_unaligned_access_never_reaches_a_register() {
    for (access, addr) in [(LDR, ICSR + 2), (STR, ICSR + 1), (STRH, ICSR + 3)] {
        unaligned(access, addr, |_| {});
    }
}

/// The access `access` at `addr` in the state of `setup` is UNALIGNED, escalated: nothing pends, and BFAR stays.
fn unaligned(access: &[u16], addr: u32, setup: impl Fn(&mut Armv8mState)) {
    let (m, pc) = ran(&then_halt(access), &[], |s| {
        setup(s);
        (s.r[0], s.r[1]) = (u32::MAX, addr);
    });
    assert_eq!(pc, handler(HARD_FAULT), "{access:x?} at {addr:#x}");
    let (ipsr, _, pending, cfsr, hfsr) = m.taken();
    let taken = (ipsr, pending, cfsr, hfsr);
    assert_eq!(taken, (HARD_FAULT, 0, UNALIGNED, FORCED), "{access:x?}");
    assert_eq!((m.state().bfar, m.cycles), (0, 12 + 3), "{access:x?}");
}

// ---- the unprivileged forms ----

/// LDRT, STRT, and the six others access unprivileged in every mode [§E2.1.301 p.2045], so at a built register they are
/// bus faults [§B8.2 p.267] with BFAR, the register unchanged, and the cycles of an access's fault, none of the
/// instruction's: in privileged and unprivileged Thread mode and in Handler mode.
#[test]
fn an_unprivileged_form_at_a_built_register_is_a_bus_fault_in_every_mode() {
    let modes: [fn(&mut Armv8mState); 3] = [
        both_pending,
        |s| {
            both_pending(s);
            s.control = 1;
        },
        |s| {
            both_pending(s);
            (s.ipsr, s.active) = (SV_CALL, 1 << SV_CALL);
        },
    ];
    for mode in modes {
        for (form, _) in UNPRIVILEGED {
            for addr in [ICSR, SHPR1, SHPR3] {
                refused(form, (addr, 0x0800_0800), mode);
            }
        }
    }
}

/// The same forms at the last byte, halfword, or word of the space are bus faults too, and at an address that their
/// size doesn't divide UNALIGNED comes first [§E2.1.419 p.2088 lines 40-47].
#[test]
fn an_unaligned_unprivileged_form_stays_unaligned() {
    for (form, bytes) in UNPRIVILEGED {
        refused(form, (0xE000_F000 - bytes, 0x5A), masked);
        for offset in 1..bytes {
            unaligned(form, ICSR + offset, |_| {});
        }
    }
}

/// Inside a block and an IT block an unprivileged form's fault keeps the state before it: the flags and ITSTATE in
/// RETPSR [§D1.2.221 p.1817], the instructions before it done and charged, those after it not run.
#[test]
fn an_unprivileged_form_s_fault_keeps_the_flags_and_the_it_block() {
    // MOVS r5, #0, which sets Z; ITTT EQ; LDRTEQ or STRTEQ r0, [r1]; MOVEQ r2, #9; MOVEQ r3, #7.
    for second in [[0xF851, 0x0E00], [0xF841, 0x0E00]] {
        let code = [
            0x2500, ITTT_EQ, second[0], second[1], MOVS_R2_9, MOVS_R3_7, BKPT,
        ];
        let (m, pc) = ran(&code, &[], |s| (s.r[1], s.r[5]) = (ICSR, 1));
        assert_eq!(pc, handler(HARD_FAULT));
        // ITSTATE 0b0000_0010, its bits 1:0 at 26:25.
        let retpsr = 1 << 30 | T | 0b10 << 25;
        assert_eq!(m.frame(MSP - 0x20)[6..], [CODE + 4, retpsr]);
        let s = m.state();
        assert_eq!((s.r[2], s.r[3], s.r[5], s.bfar), (0, 0, 0, ICSR));
        assert_eq!(m.cycles, 2 + 12 + 3);
    }
}

/// Only the unprivileged form is unprivileged: an LDR behind an LDRT in one block reads ICSR.
#[test]
fn a_load_behind_an_unprivileged_form_reads_a_register() {
    // LDRT r0, [r4]; LDR r0, [r1].
    let (m, pc) = ran(&[0xF854, 0x0E00, 0x6808, BKPT], &[], |s| {
        both_pending(s);
        (s.r[1], s.r[4]) = (ICSR, MSP);
    });
    assert_eq!(pc, CODE + 6);
    let word = PENDSVSET | PENDSTSET | PEND_SV << 12;
    assert_eq!(m.state().r[0], word);
}

// ---- a frame ----

/// An entry whose frame lies over the built registers: each of its stores there is refused, one of the outcomes that
/// [§B8.2 p.267, RRJHJ] allows, STKERR [§E2.1.294 p.2041 lines 122-124], and no register changes. The process stack is
/// there, the main one in the RAM; the derived `BusFault` beats `SVCall`, which waits [§E2.1.103 p.1962 lines 32-59].
#[test]
fn a_frame_s_store_at_a_built_register_is_a_stacking_error() {
    let shpr = [0x20 << 8, 0x40 << 24, 0];
    // The frame's first word at SHPR1; and at CPUID, its second at ICSR.
    for frame in [SHPR1, ICSR - 4] {
        let (m, pc) = ran(&[SVC, BKPT], &[], |s| {
            (s.control, s.sp, s.other_sp) = (0b10, frame + 0x20, MSP);
            (s.r[0], s.r[1], s.r[2]) = (0x1010_1010, PENDSVSET, u32::MAX);
            (s.shcsr, s.shpr) = (BUSFAULTENA, shpr);
        });
        assert_eq!(pc, handler(BUS_FAULT), "{frame:#x}");
        let taken = (BUS_FAULT, 1 << BUS_FAULT, 1 << SV_CALL, STKERR, 0);
        assert_eq!(m.taken(), taken, "{frame:#x}");
        assert_eq!((m.state().shpr, m.state().bfar), (shpr, 0), "{frame:#x}");
    }
}

// ---- the instructions of several transfers ----

/// The SHPRs' words that the loads below read.
const HELD: [u32; 3] = [0x0010_2030, 0x4000_0000, 0x5060_0070];

/// LDM, LDRD, the exclusive loads, and LDA read the registers word by word, or their lanes.
#[test]
fn the_loads_of_several_registers_and_the_exclusive_loads_read_the_registers() {
    let [first, second, third] = HELD;
    let ldm: &[u16] = &[0xE891, 0x001C];
    for (load, addr, read) in [
        (ldm, SHPR1, HELD),
        // LDRD r2, r3, [r1]; LDREX, LDREXH, LDREXB, and LDA r2, [r1].
        (&[0xE9D1, 0x2300], SHPR2, [second, third, 4]),
        (&[0xE851, 0x2F00], SHPR3, [third, 3, 4]),
        (&[0xE8D1, 0x2F5F], SHPR3 + 2, [0x5060, 3, 4]),
        (&[0xE8D1, 0x2F4F], SHPR3, [0x70, 3, 4]),
        (&[0xE8D1, 0x2FAF], SHPR1, [first, 3, 4]),
    ] {
        let (m, pc) = ran(&then_halt(load), &[], |s| {
            (s.r[1], s.r[2], s.r[3], s.r[4], s.shpr) = (addr, 2, 3, 4, HELD);
        });
        assert_eq!(pc, CODE + 4, "{load:x?}");
        let r = m.state().r;
        assert_eq!([r[2], r[3], r[4]], read, "{load:x?}");
    }
}

/// STM, STRD, the exclusive stores with the monitor exclusive, and STL write the registers word by word, or their
/// lanes; STM's writeback follows its last store.
#[test]
fn the_stores_of_several_registers_and_the_exclusive_stores_write_the_registers() {
    let [_, second, third] = HELD;
    let values = [0x0050_6070, 0x8000_0000, 0x90A0_00B0];
    let stm: &[u16] = &[0xC11C];
    for (store, addr, after, base, status) in [
        // STM r1!, {r2-r4}; STRD r2, r3, [r1]; STREX, STREXH, and STREXB r0, r2, [r1]; STL r2, [r1].
        (stm, SHPR1, values, SHCSR, 7),
        (
            &[0xE9C1, 0x2300],
            SHPR1,
            [values[0], values[1], third],
            SHPR1,
            7,
        ),
        (
            &[0xE841, 0x2000],
            SHPR1,
            [values[0], second, third],
            SHPR1,
            0,
        ),
        (
            &[0xE8C1, 0x2F50],
            SHPR1,
            [0x0010_6070, second, third],
            SHPR1,
            0,
        ),
        (
            &[0xE8C1, 0x2F40],
            SHPR1,
            [0x0010_2070, second, third],
            SHPR1,
            0,
        ),
        (
            &[0xE8C1, 0x2FAF],
            SHPR1,
            [values[0], second, third],
            SHPR1,
            7,
        ),
    ] {
        let (m, _) = ran(&then_halt(store), &[], |s| {
            (s.r[0], s.r[1], s.exclusive, s.shpr) = (7, addr, 1, HELD);
            (s.r[2], s.r[3], s.r[4]) = (values[0], values[1], values[2]);
        });
        let s = m.state();
        assert_eq!(
            (s.shpr, s.r[1], s.r[0]),
            (after, base, status),
            "{store:x?}"
        );
        assert_eq!(s.ipsr, 0, "{store:x?}");
    }
}

/// TBB and TBH take their entry from a register's lanes: SHPR3 with `DebugMonitor`'s priority 0x10, so both branch
/// 2 x 0x10 bytes past their pc, the instruction's address plus 4 [§C2.4.249 p.957]. An entry without a register is a
/// bus fault.
#[test]
fn a_table_branch_reads_its_entry_from_a_register() {
    for branch in [[0xE8D1, 0xF002], [0xE8D1, 0xF012]] {
        let mut code = branch.to_vec();
        code.resize(2 + 0x10, NOP);
        code.push(BKPT);
        let (m, pc) = ran(&code, &[], |s| (s.r[1], s.shpr[2]) = (SHPR3, 0x10));
        assert_eq!((pc, m.state().ipsr), (CODE + 4 + 0x20, 0), "{branch:x?}");
        refused(&branch, (SHCSR, 0x5A), masked);
    }
}

/// An `STRD` over SHPR2 and SHPR3 whose first word raises a pending `SVCall` above BASEPRI: the second word is stored
/// too, then `SVCall` is taken at the boundary after the instruction. An `STM` over the three whose second word does
/// it: the third word and the writeback are done.
#[test]
fn a_store_of_several_words_whose_first_word_asks_completes_before_the_entry() {
    let strd: &[u16] = &[0xE9C1, 0x2300];
    let stm: &[u16] = &[0xC11C];
    let words = [0x0030_0000, 0x2000_0000, 0x00C0_0000];
    for (store, addr, stored, base) in [
        (strd, SHPR2, [words[1], words[2], 0], SHPR2),
        (stm, SHPR1, words, SHCSR),
    ] {
        let (m, pc) = ran(&then_halt(store), &[], |s| {
            (s.r[1], s.r[2], s.r[3], s.r[4]) = (addr, stored[0], stored[1], stored[2]);
            (s.pending, s.basepri, s.shpr[1]) = (1 << SV_CALL, 0x40, 0x80 << 24);
        });
        assert_eq!(pc, handler(SV_CALL), "{store:x?}");
        let first = if addr == SHPR1 { words[0] } else { 0 };
        assert_eq!(m.state().shpr, [first, words[1], words[2]], "{store:x?}");
        let frame = m.frame(MSP - 0x20);
        let next = CODE + 2 * u32::try_from(store.len()).expect("a short program");
        assert_eq!((frame[1], frame[6]), (base, next), "{store:x?}");
        assert_eq!(m.cycles, 1 + 12 + 3, "{store:x?}");
    }
}

/// An `STRD` with writeback over SHPR3 and SHCSR whose first word makes `PendSV` due and whose second word faults,
/// since SHCSR isn't built: the first store stays, the base doesn't change, and the fault is taken with the
/// instruction's address, `HardFault` by escalation under BASEPRI [§E2.1.117 p.1969-1970]; `PendSV` waits.
#[test]
fn a_store_whose_first_word_asks_and_whose_second_faults_takes_the_fault() {
    // STRD r2, r3, [r1, #8]!
    let (m, pc) = ran(&[0xE9E1, 0x2302, BKPT], &[], |s| {
        (s.r[1], s.r[2], s.r[3]) = (SHPR1, 0x0020_0000, 0x5A);
        (s.pending, s.basepri, s.shpr[2]) = (1 << PEND_SV, 0x40, 0x80 << 16);
    });
    assert_eq!(pc, handler(HARD_FAULT));
    let cfsr = PRECISERR | BFARVALID;
    let taken = (HARD_FAULT, 1 << HARD_FAULT, 1 << PEND_SV, cfsr, FORCED);
    assert_eq!(m.taken(), taken);
    let s = m.state();
    assert_eq!((s.bfar, s.shpr[2], s.r[1]), (SHCSR, 0x0020_0000, SHPR1));
    assert_eq!((m.frame(MSP - 0x20)[6], m.cycles), (CODE, 12 + 3));
}

/// An exclusive store that makes `PendSV` due writes its status, 0, before the entry [§C2.4.230 p.924].
#[test]
fn an_exclusive_store_that_asks_writes_its_status_before_the_entry() {
    // STREX r0, r2, [r1].
    let (m, pc) = ran(&[0xE841, 0x2000, BKPT], &[], |s| {
        (s.r[0], s.r[1], s.r[2]) = (7, SHPR3, 0x0020_0000);
        (s.pending, s.basepri, s.shpr[2]) = (1 << PEND_SV, 0x40, 0x80 << 16);
        s.exclusive = 1;
    });
    assert_eq!(pc, handler(PEND_SV));
    let frame = m.frame(MSP - 0x20);
    assert_eq!((frame[0], frame[6]), (0, CODE + 4));
}
