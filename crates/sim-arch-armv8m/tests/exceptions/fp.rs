//! The author's tests of the FP check, of the FPU's registers, and of the FP loads and stores that end in an exception
//! (specs/planned/floating-point/fp-state.md, "Tests that decide done"), on a core with `Fpv5Single`. Each scenario
//! runs once to its halt in one run and once cut at every cycle, which runs the stepping versions, and ends alike.
//! Every expected value is worked out by hand from the rule of DDI0553 rB.z cited at its test, never taken from a run
//! of the code. An exception from reset escalates to `HardFault` [§E2.1.117 p.1969-1970]. The cycles are the test's
//! cost classes: SVC, BKPT, and a raise 3, an entry 12, others 1. The encodings were checked with the pinned
//! `arm-none-eabi-as`.

use super::{
    BFARVALID, BKPT, BX_LR, CODE, FLASH, FORCED, HARD_FAULT, LOCKUP, MSP, Machine, NOCP, PRECISERR,
    PSP, RAM, RAM_SIZE, SV_CALL, SVC, T, UNALIGNED, UNDEFINSTR, handler, machine,
};
use sim::CoreState;
use sim_arch_armv8m::{Armv8mState, FpState, Fpu, Stop};

/// CPACR [§D1.2.14 p.1483], FPCCR [§D1.2.100 p.1633], FPCAR [§D1.2.99 p.1632], FPDSCR [§D1.2.102], and MVFR0 to MVFR2
/// [§D1.2.178 to §D1.2.180].
const CPACR: u32 = 0xE000_ED88;
const FPCCR: u32 = 0xE000_EF34;
const FPCAR: u32 = 0xE000_EF38;
const FPDSCR: u32 = 0xE000_EF3C;
const MVFR0: u32 = 0xE000_EF40;
const MVFR1: u32 = 0xE000_EF44;
const MVFR2: u32 = 0xE000_EF48;

/// CPACR with CP10 and CP11 11, on, and 01, on for privileged code alone.
const ON: u32 = 0xF << 20;
const PRIVILEGED: u32 = 0x5 << 20;
/// FPCCR.ASPEN and LSPEN, its reset value.
const ASPEN_LSPEN: u32 = 0xC000_0000;
/// CONTROL's nPRIV, SPSEL, and FPCA [§D1.2.29 p.1517].
const NPRIV: u32 = 1;
const SPSEL: u32 = 2;
pub(super) const FPCA: u32 = 4;
/// UFSR's STKOF, CFSR bit 20.
const STKOF: u32 = 1 << 20;

/// VMOV.F32 s0, #1.0; VMOV.F32 s1, #2.0; and the two values.
const S0_ONE: [u16; 2] = [0xEEB7, 0x0A00];
const S1_TWO: [u16; 2] = [0xEEF0, 0x0A00];
const ONE: u32 = 0x3F80_0000;
const TWO: u32 = 0x4000_0000;
/// STR r0, \[r1\]; LDR r0, \[r1\].
const STR: u16 = 0x6008;
const LDR: u16 = 0x6808;
/// MRS r6, CONTROL; MSR CONTROL, r0.
const MRS_R6: [u16; 2] = [0xF3EF, 0x8614];
const MSR_CONTROL: [u16; 2] = [0xF380, 0x8814];
/// CMP r0, r0, which sets Z and C.
const CMP_EQUAL: u16 = 0x4280;
/// IT EQ and IT NE.
const IT_EQ: u16 = 0xBF08;
const IT_NE: u16 = 0xBF18;

/// The frame of an exception from an active FP context, at the main stack's top.
const FP_FRAME: u32 = MSP - 0x68;
/// What an entry from a privileged thread's context records in FPCCR: LSPACT, THREAD, and HFRDY [§E2.1.418
/// p.2086-2087].
const RESERVED: u32 = 0x19;

/// Where no memory is, and the end of a locked-up run.
const NOWHERE: u32 = 0x7000_0000;
const LOCKED_UP: CoreState<Stop> = CoreState::Stopped {
    stop: Stop::Lockup,
    pc: LOCKUP,
};

/// The machine of `code` and `handlers` on a core with the FPU, in the state `setup` leaves.
pub(super) fn built(
    code: &[u16],
    handlers: &[(u32, &[u16])],
    setup: impl Fn(&mut Armv8mState),
) -> Machine {
    let mut m = machine(code, handlers);
    let arch = m.core.arch().clone().with_fpu(Fpu::FPV5_SINGLE);
    *m.core.arch_mut() = arch;
    setup(m.state_mut());
    m
}

/// The machine of `build` once it halts, and the pc: in one run, and by runs cut at every cycle, which end the same.
pub(super) fn halted(build: impl Fn() -> Machine) -> (Machine, u32) {
    let mut whole = build();
    let pc = whole.halt();
    let mut cut = build();
    while cut.run(1) == CoreState::Running {
        assert!(cut.cycles < 10_000, "a halt");
    }
    let end = CoreState::Stopped {
        stop: Stop::Halted,
        pc,
    };
    assert_eq!(cut.run(1), end, "cut");
    assert_eq!((cut.state(), cut.cycles), (whole.state(), whole.cycles));
    assert!(
        cut.core.bus() == whole.core.bus(),
        "the memory of the cut run"
    );
    (whole, pc)
}

/// The machine once `parts`, one after the other, and then a BKPT halt, in the state `setup` leaves at their start.
fn ran(parts: &[&[u16]], setup: impl Fn(&mut Armv8mState)) -> (Machine, u32) {
    let code = [parts.concat(), vec![BKPT]].concat();
    halted(|| built(&code, &[], &setup))
}

/// [`ran`] where the program completes: its BKPT halts, no exception taken.
fn completed(parts: &[&[u16]], setup: impl Fn(&mut Armv8mState)) -> Machine {
    let (m, pc) = ran(parts, setup);
    let end = CODE + 2 * u32::try_from(parts.concat().len()).expect("a short program");
    assert_eq!(
        (pc, m.state().cfsr, m.state().ipsr),
        (end, 0, 0),
        "{parts:04x?}"
    );
    m
}

/// [`ran`] where the instruction at `CODE + at` raises the fault of CFSR's `cause`, `HardFault`'s by escalation, on a
/// basic frame at the main stack's top, no FP context active.
fn raised(parts: &[&[u16]], cause: (u32, u32), setup: impl Fn(&mut Armv8mState)) -> Machine {
    raised_on(MSP - 0x20, parts, cause, setup)
}

/// As [`raised`], an FP context active, so on a frame with room for it, 0x68 bytes [§E2.1.335 p.2061 lines 9-22].
fn raised_in_a_context(
    parts: &[&[u16]],
    cause: (u32, u32),
    setup: impl Fn(&mut Armv8mState),
) -> Machine {
    raised_on(FP_FRAME, parts, cause, setup)
}

/// As [`raised`], on the frame at `frame`.
fn raised_on(
    frame: u32,
    parts: &[&[u16]],
    (at, cause): (u32, u32),
    setup: impl Fn(&mut Armv8mState),
) -> Machine {
    let (m, pc) = ran(parts, setup);
    let what = format!("{parts:04x?}");
    assert_eq!(pc, handler(HARD_FAULT), "{what}");
    assert_eq!((m.state().cfsr, m.state().hfsr), (cause, FORCED), "{what}");
    assert_eq!(m.frame(frame)[6], CODE + at, "{what}");
    m
}

/// CP10 and CP11 on.
pub(super) fn on(s: &mut Armv8mState) {
    s.fp.set_cpacr(ON);
}

/// CP10 and CP11 on, a store or a load of `r0` at `addr`.
fn at(addr: u32, r0: u32) -> impl Fn(&mut Armv8mState) {
    move |s| {
        on(s);
        (s.r[0], s.r[1]) = (r0, addr);
    }
}

/// S0 and S1.
fn s0_s1(m: &Machine) -> [u32; 2] {
    let s = m.state().fp.s();
    [s[0], s[1]]
}

// ---- the registers ----

/// The register at `addr` as LDR reads it, after STR of each of `stores` at its address, from reset.
fn after_stores(addr: u32, stores: &[(u32, u32)]) -> u32 {
    let m = halted(|| {
        // The stores from a table in the RAM, by a loop of LDMIA r4!, {r2, r3}; STR r2, [r3]; SUBS r5, #1; BNE; then
        // the load.
        let code = [0xCC0C, 0x601A, 0x3D01, 0xD1FB, LDR, BKPT];
        let mut m = built(&code, &[], |s| {
            (s.r[1], s.r[4]) = (addr, RAM);
            s.r[5] = u32::try_from(stores.len()).expect("a short table");
        });
        for (k, &(at, value)) in (0..).zip(stores) {
            m.set_word(RAM + 8 * k, value);
            m.set_word(RAM + 8 * k + 4, at);
        }
        m
    })
    .0;
    assert_eq!(m.state().ipsr, 0, "{addr:#x}");
    m.state().r[0]
}

/// The reset values: CPACR, UNKNOWN in the architecture [§D1.2.14 p.1483], the M33's 0 [100230 r1p0-08 §3.1 p.33];
/// FPCCR.ASPEN and LSPEN 1 [§D1.2.100 p.1633-1638]; FPCAR, UNKNOWN, the simulator's 0 [§D1.2.99 p.1632]; FPDSCR 0; and
/// MVFR0 to MVFR2 of a single-precision `FPv5` [§D1.2.178 to §D1.2.180].
#[test]
fn the_registers_have_their_reset_values() {
    for (addr, value) in [
        (CPACR, 0),
        (FPCCR, ASPEN_LSPEN),
        (FPCAR, 0),
        (FPDSCR, 0),
        (MVFR0, 0x1011_0021),
        (MVFR1, 0x1100_0011),
        (MVFR2, 0x0000_0040),
    ] {
        let m = completed(&[&[LDR]], |s| s.r[1] = addr);
        assert_eq!(m.state().r[0], value, "{addr:#x}");
    }
}

/// A store of ones, then one of zeros, sets and clears the writable bits alone: CPACR's CP10 and CP11; FPCCR's ASPEN,
/// LSPEN, CLRONRET, UFRDY, SPLIMVIOL, MONRDY, BFRDY, MMRDY, HFRDY, THREAD, USER, and LSPACT, LSPENS, CLRONRETS, TS,
/// SFRDY, and S being RAZ/WI from Non-secure state [§D1.2.100 p.1633-1638]; FPCAR's bits 31:3; FPDSCR's AHP, DN, FZ,
/// and `RMode`; none of MVFR0 to MVFR2.
#[test]
fn a_store_writes_the_writable_bits() {
    for (addr, ones, zeros) in [
        (CPACR, ON, 0),
        (FPCCR, 0xD000_077B, 0),
        (FPCAR, 0xFFFF_FFF8, 0),
        (FPDSCR, 0x07C0_0000, 0),
        (MVFR0, 0x1011_0021, 0x1011_0021),
        (MVFR1, 0x1100_0011, 0x1100_0011),
        (MVFR2, 0x0000_0040, 0x0000_0040),
    ] {
        assert_eq!(after_stores(addr, &[(addr, u32::MAX)]), ones, "{addr:#x}");
        let both = after_stores(addr, &[(addr, u32::MAX), (addr, 0)]);
        assert_eq!(both, zeros, "{addr:#x}");
    }
}

/// CP11 follows CP10 where a store writes them apart, which is UNPREDICTABLE [§D1.2.14 p.1483].
#[test]
fn cp11_follows_cp10() {
    for (stored, read) in [
        (0x00C0_0000, 0),
        (0x0010_0000, PRIVILEGED),
        (0x0070_0000, ON),
        (0x0020_0000, 0x00A0_0000),
    ] {
        let value = after_stores(CPACR, &[(CPACR, stored)]);
        assert_eq!(value, read, "{stored:#x}");
    }
}

/// A byte and a halfword reach their lanes: STRB r0, \[r1\]; STRH; LDRB; LDRH. But a store to FPCAR writes 0 to its other
/// bytes, and SPLIMVIOL, bit 9 of FPCCR, goes with byte 0, whose store writes 0 to it, as on the board, where the manual
/// has the narrow accesses UNPREDICTABLE (`sweep-fp` and `fp-choices/narrow-fpccr` of tests/vectors/programs).
#[test]
fn a_narrow_access_reaches_its_lanes() {
    const STRB: u16 = 0x7008;
    const STRH: u16 = 0x8008;
    const LDRB: u16 = 0x7808;
    const LDRH: u16 = 0x8808;
    for (store, addr, value, word) in [
        (STRB, CPACR + 2, 0xF0, ON),
        (STRB, CPACR + 1, 0xFF, 0),
        (STRB, FPCCR + 3, 0x40, 0x4000_0000),
        (STRB, FPCCR, 0x01, ASPEN_LSPEN | 1),
        (STRH, FPDSCR + 2, 0xFFFF, 0x07C0_0000),
        (STRH, FPDSCR, 0xFFFF, 0),
    ] {
        // LDR r2, [r3]: the whole word.
        let m = completed(&[&[store, 0x681A]], |s| {
            (s.r[0], s.r[1], s.r[3]) = (value, addr, addr & !3);
        });
        assert_eq!(m.state().r[2], word, "{addr:#x}");
    }
    for (load, addr, value) in [
        (LDRB, FPCCR + 3, 0xC0),
        (LDRH, MVFR0 + 2, 0x1011),
        (LDRB, MVFR0, 0x21),
    ] {
        let m = completed(&[&[load]], |s| s.r[1] = addr);
        assert_eq!(m.state().r[0], value, "{addr:#x}");
    }
}

/// The word that a store of `value` by the instruction `store` at `offset` in the register `addr`, which holds `before`,
/// leaves.
fn narrow_store(store: u16, (addr, offset): (u32, u32), before: u32, value: u32) -> u32 {
    // STR r2, [r3]; the store; LDR r2, [r3].
    let m = completed(&[&[0x601A, store, 0x681A]], |s| {
        (s.r[0], s.r[1], s.r[2], s.r[3]) = (value, addr + offset, before, addr);
    });
    m.state().r[2]
}

/// What the board's narrow stores leave of FPCAR and of FPCCR, SPLIMVIOL at 1 and at 0 before (`sweep-fp/fpcar-thread`
/// and `fp-choices/narrow-fpccr` of tests/vectors/programs): each word is the recorded one.
#[test]
fn a_narrow_store_to_fpcar_and_fpccr_writes_what_the_board_s_does() {
    const STRB: u16 = 0x7008;
    const STRH: u16 = 0x8008;
    let fpcar = 0x4F3E_2D18;
    for (store, offset, value, word) in [
        (STRH, 0, 0xA584, 0x0000_A580),
        (STRH, 2, 0xB796, 0xB796_0000),
        (STRB, 0, 0x84, 0x80),
        (STRB, 1, 0xA5, 0xA500),
        (STRB, 2, 0x96, 0x0096_0000),
        (STRB, 3, 0xB7, 0xB700_0000),
    ] {
        let left = narrow_store(store, (FPCAR, offset), fpcar, value);
        assert_eq!(left, word, "FPCAR + {offset}");
    }
    for (before, store, offset, value, word) in [
        (0x772, STRB, 0, 0x00, 0x500),
        (0x772, STRB, 0, 0xFF, 0x57B),
        (0, STRB, 0, 0xFF, 0x07B),
        (0x772, STRB, 1, 0x00, 0x272),
        (0, STRB, 1, 0x07, 0x500),
        (0x772, STRH, 0, 0, 0),
        (0x772, STRH, 2, 0xFFFF, 0xD000_0772),
        (0x772, STRB, 3, 0xFF, 0xD000_0772),
    ] {
        let left = narrow_store(store, (FPCCR, offset), before, value);
        assert_eq!(left, word, "FPCCR + {offset} over {before:x}");
    }
}

/// `access` at `addr` is a precise bus fault.
fn refused(m: &Machine, access: u16, addr: u32) {
    let s = m.state();
    let taken = (s.ipsr, s.cfsr, s.bfar);
    let fault = (HARD_FAULT, PRECISERR | BFARVALID, addr);
    assert_eq!(taken, fault, "{access:x} at {addr:#x}");
}

/// Unprivileged code reaches none of the registers [§B8.2 p.267], a core without an FPU has none of them, and the words
/// beside them aren't built: a bus fault each.
#[test]
fn an_access_that_reaches_no_register_is_a_bus_fault() {
    let registers = [CPACR, FPCCR, FPCAR, FPDSCR, MVFR0, MVFR1, MVFR2];
    for access in [LDR, STR] {
        for addr in registers {
            let unprivileged = |s: &mut Armv8mState| (s.r[1], s.control) = (addr, NPRIV);
            refused(&ran(&[&[access]], unprivileged).0, access, addr);
            let mut without = machine(&[access, BKPT], &[]);
            without.state_mut().r[1] = addr;
            without.halt();
            refused(&without, access, addr);
        }
        for addr in [CPACR - 4, CPACR + 4, FPCCR - 4, MVFR2 + 4] {
            refused(&ran(&[&[access]], |s| s.r[1] = addr).0, access, addr);
        }
    }
}

// ---- the check ----

/// NOCP at the first FP instruction of a core whose CPACR refuses CP10 [§E2.1.242 p.2025]: 00, 10, which the simulator
/// refuses as 00, and 01 in unprivileged code. The flags of the CMP before it are in the frame, Z and C, and the raise
/// costs its class: 1 of the CMP, 3, the entry's 12, and the BKPT's 3.
#[test]
fn an_fp_instruction_with_cp10_off_raises_nocp_with_the_flags_before_it() {
    for (cpacr, control) in [(0, 0), (0x00A0_0000, 0), (PRIVILEGED, NPRIV)] {
        let code: &[&[u16]] = &[&[CMP_EQUAL], &S0_ONE];
        let m = raised(code, (2, NOCP), |s| {
            s.fp.set_cpacr(cpacr);
            s.control = control;
        });
        assert_eq!(m.frame(MSP - 0x20)[7], 0x6000_0000 | T, "{cpacr:#x}");
        assert_eq!(
            (s0_s1(&m), m.cycles),
            ([0, 0], 1 + 3 + 12 + 3),
            "{cpacr:#x}"
        );
        assert_eq!(m.state().control, control, "no context: {cpacr:#x}");
    }
}

/// CP10 01 lets privileged code run FP instructions, 11 all code.
#[test]
fn an_fp_instruction_with_cp10_on_runs() {
    for (cpacr, control) in [(PRIVILEGED, 0), (ON, 0), (ON, NPRIV)] {
        let m = completed(&[&S0_ONE, &S1_TWO], |s| {
            s.fp.set_cpacr(cpacr);
            s.control = control;
        });
        assert_eq!(s0_s1(&m), [ONE, TWO], "{cpacr:#x}");
        assert_eq!(m.state().control, control | FPCA, "{cpacr:#x}");
    }
}

/// The words that don't execute, the coprocessor checked first: NOCP with CP10 off, else UNDEFINSTR, with no new context,
/// since the decode raises it [§E2.1.46 p.1941], before the operation's `ExecuteFPCheck` [§C2.4.397 p.1235]. UNDEFINED: VMOV.F64 d0, d1,
/// whose double precision the FPU lacks, and VMOV.F64 d16 of two core registers. UNPREDICTABLE: a
/// VLDM past S31 and one from the pc, VMOV r2, r2, s0, s1, VMOV sp, s0, VMSR FPSCR, sp, VMSR of another register than
/// FPSCR, and VMOV of S31 and the register after it [100230 r1p0-08 §C.2 p.121 to §C.11 p.127].
#[test]
fn a_word_that_does_not_execute_raises_nocp_first_then_undefinstr() {
    for word in [
        [0xEEB0, 0x0B41],
        [0xEC43, 0x2B30],
        [0xECF1, 0x0A20],
        [0xEC9F, 0x0A01],
        [0xEC52, 0x2A10],
        [0xEE10, 0xDA10],
        [0xEEE1, 0xDA10],
        [0xEEE0, 0x4A10],
        [0xEC43, 0x2A3F],
    ] {
        let code: &[&[u16]] = &[&[CMP_EQUAL], &word];
        raised(code, (2, NOCP), |_| {});
        let m = raised(code, (2, UNDEFINSTR), on);
        assert_eq!(m.frame(MSP - 0x20)[7], 0x6000_0000 | T, "{word:04x?}");
    }
}

/// VLLDM and VLSTM r0, also with D set, whose bit is (0), are UNDEFINED from Non-secure state before they check CP10
/// [§C2.4.367 p.1174-1175, §C2.4.368 p.1177-1178], the two exceptions to NOCP's precedence [§B3.19 p.111 IGGMG]:
/// UNDEFINSTR with CP10 off as with it on, and no new context.
#[test]
fn vlldm_and_vlstm_raise_undefinstr_without_the_check() {
    for hw1 in [0xEC30, 0xEC20, 0xEC70, 0xEC60] {
        let code: &[&[u16]] = &[&[CMP_EQUAL], &[hw1, 0x0A00]];
        for cpacr in [0, ON] {
            let m = raised(code, (2, UNDEFINSTR), |s| s.fp.set_cpacr(cpacr));
            assert_eq!(m.state().control, 0, "{hw1:04x} {cpacr:#x}");
        }
    }
}

/// A list of no register, which is UNPREDICTABLE, also from D16 on, which the FPU lacks [§C2.4.362 p.1153, §C2.4.482
/// p.1409], is a NOP behind the check [100230 r1p0-08 §C.4 p.122]: VLDM r1! of no S register, VLDM r1! from d16 of an
/// `imm8` of 0 and of 1, VSTM r1! from d16, and VLDM r1! from d17. The check is the whole one: it makes a context, FPCA 1 and FPSCR FPDSCR
/// [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, specs/planned/floating-point/spikes/fp-vectors.md, "The
/// differences"]; one that its IT block skips makes none.
#[test]
fn a_list_of_no_register_is_a_nop_behind_the_check() {
    let default = 1 << 25;
    let with_default = |s: &mut Armv8mState| {
        at(RAM, 0)(s);
        s.fp.set_fpscr(0xF000_009F);
        s.fp.set_fpdscr(default);
    };
    for empty in [
        [0xECB1, 0x0A00],
        [0xECF1, 0x0B00],
        [0xECF1, 0x0B01],
        [0xECE1, 0x0B00],
        [0xECF1, 0x1B00],
    ] {
        raised(&[&empty], (0, NOCP), |_| {});
        let m = completed(&[&empty], with_default);
        assert_eq!(m.state().r[1], RAM, "{empty:04x?}");
        assert_eq!((s0_s1(&m), m.state().control), ([0, 0], FPCA));
        assert_eq!(m.state().fp.fpscr(), default, "{empty:04x?}");
        let skipped = completed(&[&[CMP_EQUAL, IT_NE], &empty], with_default);
        let s = skipped.state();
        assert_eq!((s.control, s.fp.fpscr()), (0, 0xF000_009F), "{empty:04x?}");
    }
}

/// VMRS of `APSR_nzcv` gives FPSCR's flags, or no trace where a later compare sets them all: N, Z, C, and V.
#[test]
fn vmrs_to_the_flags_gives_fpscr_s_unless_the_next_instruction_sets_them() {
    let vmrs: [u16; 2] = [0xEEF1, 0xFA10];
    let with_v = |s: &mut Armv8mState| {
        on(s);
        s.control = FPCA;
        s.fp.set_fpscr(0x9000_0000);
    };
    for (code, flags) in [
        (&[&vmrs[..]][..], [1, 0, 0, 1]),
        (&[&vmrs, &[CMP_EQUAL]], [0, 1, 1, 0]),
    ] {
        let m = completed(code, with_v);
        let s = m.state();
        assert_eq!([s.n, s.z, s.c, s.v], flags);
    }
}

/// VSELEQ.F32 s0, s1, s2 in an IT block, which is UNPREDICTABLE, runs under the block's condition [100230 r1p0-08 §C.7
/// p.123-124]: S0 of S1 behind IT EQ, and as it was behind IT NE.
#[test]
fn vsel_in_an_it_block_is_conditional() {
    let vsel: [u16; 2] = [0xFE00, 0x0A81];
    for (it, s0) in [(IT_EQ, 7), (IT_NE, 5)] {
        let m = completed(&[&[CMP_EQUAL, it], &vsel], |s| {
            on(s);
            let mut words = [0; 32];
            (words[0], words[1], words[2]) = (5, 7, 9);
            s.fp.set_s(words);
        });
        assert_eq!(m.state().fp.s()[0], s0, "{it:x}");
    }
}

/// With ASPEN 1 and FPCA 0 the first FP instruction makes a new context: FPCA 1, and FPSCR FPDSCR, its condition flags
/// and cumulative bits 0 [§E2.1.127 p.1977-1978]; in an active one, or with ASPEN 0, neither changes. VMRS r4, FPSCR.
#[test]
fn a_new_context_takes_fpscr_from_fpdscr() {
    let vmrs: [u16; 2] = [0xEEF1, 0x4A10];
    let old = 0xF000_009F;
    for (fpccr, control, fpscr, after) in [
        (ASPEN_LSPEN, 0, 0x03C0_0000, FPCA),
        (ASPEN_LSPEN, FPCA, old, FPCA),
        (0, 0, old, 0),
    ] {
        let m = completed(&[&vmrs], |s| {
            on(s);
            s.fp.set_fpscr(old);
            s.fp.set_fpdscr(0x03C0_0000);
            s.fp.set_fpccr(fpccr);
            s.control = control;
        });
        assert_eq!((m.state().r[4], m.state().control), (fpscr, after));
        assert_eq!(m.state().fp.fpscr(), fpscr);
    }
}

// ---- arithmetic, comparisons, and conversions (specs/planned/floating-point/soft-float.md, "Tests that decide done") ----

/// An instruction of each kind that calls the soft float, with a condition in an IT block.
pub(super) const ARITHMETIC: [[u16; 2]; 35] = [
    [0xEE30, 0x0A81], // vadd.f32 s0, s1, s2
    [0xEE30, 0x0AC1], // vsub.f32 s0, s1, s2
    [0xEE20, 0x0A81], // vmul.f32 s0, s1, s2
    [0xEE20, 0x0AC1], // vnmul.f32 s0, s1, s2
    [0xEE80, 0x0A81], // vdiv.f32 s0, s1, s2
    [0xEEB1, 0x0AE0], // vsqrt.f32 s0, s1
    [0xEE00, 0x0A81], // vmla.f32 s0, s1, s2
    [0xEE00, 0x0AC1], // vmls.f32 s0, s1, s2
    [0xEE10, 0x0AC1], // vnmla.f32 s0, s1, s2
    [0xEE10, 0x0A81], // vnmls.f32 s0, s1, s2
    [0xEEA0, 0x0A81], // vfma.f32 s0, s1, s2
    [0xEEA0, 0x0AC1], // vfms.f32 s0, s1, s2
    [0xEE90, 0x0AC1], // vfnma.f32 s0, s1, s2
    [0xEE90, 0x0A81], // vfnms.f32 s0, s1, s2
    [0xEEB4, 0x0A60], // vcmp.f32 s0, s1
    [0xEEB4, 0x0AE0], // vcmpe.f32 s0, s1
    [0xEEB5, 0x0A40], // vcmp.f32 s0, #0.0
    [0xEEB5, 0x0AC0], // vcmpe.f32 s0, #0.0
    [0xEEBD, 0x0AE0], // vcvt.s32.f32 s0, s1
    [0xEEBC, 0x0AE0], // vcvt.u32.f32 s0, s1
    [0xEEBD, 0x0A60], // vcvtr.s32.f32 s0, s1
    [0xEEBC, 0x0A60], // vcvtr.u32.f32 s0, s1
    [0xEEB8, 0x0AE0], // vcvt.f32.s32 s0, s1
    [0xEEB8, 0x0A60], // vcvt.f32.u32 s0, s1
    [0xEEBE, 0x0A46], // vcvt.s16.f32 s0, s0, #4
    [0xEEBF, 0x0ACE], // vcvt.u32.f32 s0, s0, #4
    [0xEEBB, 0x0A46], // vcvt.f32.u16 s0, s0, #4
    [0xEEBA, 0x0ACE], // vcvt.f32.s32 s0, s0, #4
    [0xEEB2, 0x0A60], // vcvtb.f32.f16 s0, s1
    [0xEEB2, 0x0AE0], // vcvtt.f32.f16 s0, s1
    [0xEEB3, 0x0A60], // vcvtb.f16.f32 s0, s1
    [0xEEB3, 0x0AE0], // vcvtt.f16.f32 s0, s1
    [0xEEB6, 0x0A60], // vrintr.f32 s0, s1
    [0xEEB7, 0x0A60], // vrintx.f32 s0, s1
    [0xEEB6, 0x0AE0], // vrintz.f32 s0, s1
];

/// Those without a condition.
pub(super) const UNCONDITIONAL: [[u16; 2]; 10] = [
    [0xFEBC, 0x0AE0], // vcvta.s32.f32 s0, s1
    [0xFEBD, 0x0AE0], // vcvtn.s32.f32 s0, s1
    [0xFEBE, 0x0A60], // vcvtp.u32.f32 s0, s1
    [0xFEBF, 0x0AE0], // vcvtm.s32.f32 s0, s1
    [0xFEB8, 0x0A60], // vrinta.f32 s0, s1
    [0xFEB9, 0x0A60], // vrintn.f32 s0, s1
    [0xFEBA, 0x0A60], // vrintp.f32 s0, s1
    [0xFEBB, 0x0A60], // vrintm.f32 s0, s1
    [0xFE80, 0x0A81], // vmaxnm.f32 s0, s1, s2
    [0xFE80, 0x0AC1], // vminnm.f32 s0, s1, s2
];

/// The double-precision form of each kind, and VCVT.F64.F32, whose word lies among the single-precision ones.
const DOUBLE: [[u16; 2]; 40] = [
    [0xEE31, 0x0B02], // vadd.f64 d0, d1, d2
    [0xEE31, 0x0B42], // vsub.f64 d0, d1, d2
    [0xEE21, 0x0B02], // vmul.f64 d0, d1, d2
    [0xEE21, 0x0B42], // vnmul.f64 d0, d1, d2
    [0xEE81, 0x0B02], // vdiv.f64 d0, d1, d2
    [0xEEB1, 0x0BC1], // vsqrt.f64 d0, d1
    [0xEE01, 0x0B02], // vmla.f64 d0, d1, d2
    [0xEE01, 0x0B42], // vmls.f64 d0, d1, d2
    [0xEE11, 0x0B42], // vnmla.f64 d0, d1, d2
    [0xEE11, 0x0B02], // vnmls.f64 d0, d1, d2
    [0xEEA1, 0x0B02], // vfma.f64 d0, d1, d2
    [0xEEA1, 0x0B42], // vfms.f64 d0, d1, d2
    [0xEE91, 0x0B42], // vfnma.f64 d0, d1, d2
    [0xEE91, 0x0B02], // vfnms.f64 d0, d1, d2
    [0xEEB4, 0x0B41], // vcmp.f64 d0, d1
    [0xEEB4, 0x0BC1], // vcmpe.f64 d0, d1
    [0xEEB5, 0x0B40], // vcmp.f64 d0, #0.0
    [0xEEB5, 0x0BC0], // vcmpe.f64 d0, #0.0
    [0xEEBD, 0x0BC1], // vcvt.s32.f64 s0, d1
    [0xEEBC, 0x0B41], // vcvtr.u32.f64 s0, d1
    [0xFEBC, 0x0BC1], // vcvta.s32.f64 s0, d1
    [0xFEBD, 0x0BC1], // vcvtn.s32.f64 s0, d1
    [0xFEBE, 0x0B41], // vcvtp.u32.f64 s0, d1
    [0xFEBF, 0x0BC1], // vcvtm.s32.f64 s0, d1
    [0xEEB8, 0x0BE0], // vcvt.f64.s32 d0, s1
    [0xEEB7, 0x0AE0], // vcvt.f64.f32 d0, s1
    [0xEEB7, 0x0BC1], // vcvt.f32.f64 s0, d1
    [0xEEBE, 0x0B46], // vcvt.s16.f64 d0, d0, #4
    [0xEEBB, 0x0BCE], // vcvt.f64.u32 d0, d0, #4
    [0xEEB2, 0x0B60], // vcvtb.f64.f16 d0, s1
    [0xEEB3, 0x0BC1], // vcvtt.f16.f64 s0, d1
    [0xFEB8, 0x0B41], // vrinta.f64 d0, d1
    [0xFEB9, 0x0B41], // vrintn.f64 d0, d1
    [0xFEBA, 0x0B41], // vrintp.f64 d0, d1
    [0xFEBB, 0x0B41], // vrintm.f64 d0, d1
    [0xEEB6, 0x0B41], // vrintr.f64 d0, d1
    [0xEEB7, 0x0B41], // vrintx.f64 d0, d1
    [0xEEB6, 0x0BC1], // vrintz.f64 d0, d1
    [0xFE81, 0x0B02], // vmaxnm.f64 d0, d1, d2
    [0xFE81, 0x0B42], // vminnm.f64 d0, d1, d2
];

/// CP10 on in an active context, S`k` 1.5 times 2^k, and FPSCR `fpscr`.
fn with_values(fpscr: u32) -> impl Fn(&mut Armv8mState) {
    move |s| {
        on(s);
        s.control = FPCA;
        s.fp.set_fpscr(fpscr);
        s.fp.set_s(core::array::from_fn(value));
    }
}

/// 1.5 times 2^k.
fn value(k: usize) -> u32 {
    0x3FC0_0000 + (u32::try_from(k).expect("a register") << 23)
}

/// Each kind raises NOCP with CP10 off, the FP registers as before it, and executes with it on.
#[test]
fn each_kind_of_arithmetic_makes_the_check_first() {
    for word in ARITHMETIC.iter().chain(&UNCONDITIONAL) {
        let m = raised_in_a_context(&[word], (0, NOCP), |s| {
            with_values(0x9000_0000)(s);
            s.fp.set_cpacr(0);
        });
        let fp = m.state().fp;
        let before = (core::array::from_fn(value), 0x9000_0000);
        assert_eq!((fp.s(), fp.fpscr()), before, "{word:04x?}");
        let m = completed(&[word], with_values(0x9000_0000));
        let fp = m.state().fp;
        assert_ne!((fp.s(), fp.fpscr()), before, "{word:04x?}");
    }
}

/// The FPU has no double precision: UNDEFINSTR, behind the check.
#[test]
fn each_double_precision_form_is_undefined_behind_the_check() {
    for word in &DOUBLE {
        raised(&[word], (0, NOCP), |_| {});
        raised(&[word], (0, UNDEFINSTR), on);
    }
}

/// VCVT of fixed point of 16 bits with 17 or 31 taken from them, a negative count of fraction bits, is UNPREDICTABLE
/// [§C2.4.324 p.1076]; the M33 converts the 16-bit value with 32 less those, 15 or 1, fraction bits, behind the check and
/// where its condition passes [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`,
/// specs/planned/floating-point/spikes/fp-vectors.md, "The words"]: S0 from S16, from U16, and to S16, which saturates.
/// With 16 taken it has no fraction bit.
#[test]
fn a_negative_count_of_fraction_bits_converts_16_bits() {
    let value = |s: &mut Armv8mState| {
        on(s);
        let mut words = [0; 32];
        words[0] = 0x4011_2233;
        s.fp.set_s(words);
    };
    for (word, s0, flags) in [
        ([0xEEBA, 0x0A68], 0x3E88_CC00, 0),
        ([0xEEBB, 0x0A6F], 0x4588_CC00, 0),
        ([0xEEBE, 0x0A68], 0x0000_7FFF, 1),
        ([0xEEBA, 0x0A48], 0x4608_CC00, 0),
    ] {
        raised(&[&word], (0, NOCP), |_| {});
        let after = |m: &Machine| (m.state().fp.s()[0], m.state().fp.fpscr());
        let m = completed(&[&word], value);
        assert_eq!(after(&m), (s0, flags), "{word:04x?}");
        let taken = completed(&[&[CMP_EQUAL, IT_EQ], &word], value);
        assert_eq!(after(&taken), (s0, flags), "{word:04x?}");
        let skipped = completed(&[&[CMP_EQUAL, IT_NE], &word], value);
        assert_eq!(after(&skipped), (0x4011_2233, 0), "{word:04x?}");
    }
}

/// The (0) bits of VCMP and VCMPE with zero, each 1, change nothing: S0, 1.5, is greater than 0.
#[test]
fn a_comparison_with_zero_ignores_its_should_be_zero_bits() {
    for hw2 in [0x0A40, 0x0AC0, 0x0A60, 0x0A41, 0x0A48, 0x0AEF] {
        let m = completed(&[&[0xEEB5, hw2]], with_values(0x9000_0000));
        assert_eq!(m.state().fp.fpscr(), 0x2000_0000, "{hw2:04x}");
    }
}

/// Each kind runs under the condition of its IT block, also one that has no condition, for which that is UNPREDICTABLE
/// [100230 r1p0-08 §C.7 p.123-124]: behind IT EQ as outside a block, and behind IT NE not at all.
#[test]
fn each_kind_of_arithmetic_is_conditional_in_an_it_block() {
    for word in ARITHMETIC.iter().chain(&UNCONDITIONAL) {
        let outside = completed(&[&[CMP_EQUAL], word], with_values(0));
        let taken = completed(&[&[CMP_EQUAL, IT_EQ], word], with_values(0));
        assert_eq!(taken.state().fp, outside.state().fp, "{word:04x?}");
        let skipped = completed(&[&[CMP_EQUAL, IT_NE], word], with_values(0));
        let fp = skipped.state().fp;
        let before = (core::array::from_fn(value), 0);
        assert_eq!((fp.s(), fp.fpscr()), before, "{word:04x?}");
    }
}

/// VMOV.F32 s3, s3, which makes the FP check of a block before its flags are set: the check stores them too.
const CHECK: [u16; 2] = [0xEEF0, 0x1A61];

/// VADD.F32 s2, s0, s1, 1.5 and 3 to 4.5, between the instruction that sets the flags and the one that reads them, in
/// one block: CMP r0, r1; VADD; then BEQ, BCS, BMI, or BVS past MOVS r2, #1. Each flag set and clear.
#[test]
fn the_flags_cross_a_call_of_the_soft_float() {
    const VADD: [u16; 2] = [0xEE30, 0x1A20];
    const MAX: u32 = 0x7FFF_FFFF;
    // R0 and R1, and N, Z, C, and V of R0 - R1.
    let rows = [
        (5, 5, [false, true, true, false]),
        (5, 6, [true, false, false, false]),
        (6, 5, [false, false, true, false]),
        (MAX, u32::MAX, [true, false, false, true]),
    ];
    let branches = [0xD400, 0xD000, 0xD200, 0xD600]; // BMI, BEQ, BCS, BVS
    for (r0, r1, flags) in rows {
        for (branch, set) in branches.into_iter().zip(flags) {
            let m = completed(&[&CHECK, &[0x4288], &VADD, &[branch, 0x2201]], |s| {
                with_values(0)(s);
                (s.r[0], s.r[1]) = (r0, r1);
            });
            let s = m.state();
            let expected = (u32::from(!set), 0x4090_0000);
            assert_eq!((s.r[2], s.fp.s()[2]), expected, "{r0:x} {r1:x} {branch:x}");
        }
    }
}

/// The same in an IT block: CMP r0, r1; ITT EQ; VADDEQ s2, s0, s1; ADDEQ r2, #1; then BEQ past MOVS r3, #1.
#[test]
fn the_flags_cross_a_call_of_the_soft_float_in_an_it_block() {
    for (r1, equal) in [(5, true), (6, false)] {
        let code = [0x4288, 0xBF04, 0xEE30, 0x1A20, 0x3201, 0xD000, 0x2301];
        // IXC, so that the new FPSCR isn't 0, which would set the host's flags as an equal comparison does.
        let m = completed(&[&CHECK, &code], |s| {
            with_values(0x10)(s);
            (s.r[0], s.r[1]) = (5, r1);
        });
        let s = m.state();
        let sum = if equal { 0x4090_0000 } else { value(2) };
        assert_eq!(
            (s.fp.s()[2], s.r[2], s.r[3]),
            (sum, u32::from(equal), u32::from(!equal))
        );
    }
}

/// A call keeps every core register, those of the host's caller-saved registers among them: VFMA.F32 s0, s1, s2 in the
/// middle of a block that writes R0 before it and reads it after.
#[test]
fn a_call_of_the_soft_float_keeps_the_core_registers() {
    // ADDS r0, #1; VFMA; ADDS r0, #1.
    let m = completed(&[&[0x3001, 0xEEA0, 0x0A81, 0x3001]], |s| {
        with_values(0)(s);
        s.r = core::array::from_fn(|k| 0x100 + u32::try_from(k).expect("a register"));
        s.lr = 0x1234_5678;
    });
    let s = m.state();
    let mut r: [u32; 13] = core::array::from_fn(|k| 0x100 + u32::try_from(k).expect("a register"));
    r[0] += 2;
    assert_eq!((s.r, s.lr, s.sp), (r, 0x1234_5678, MSP));
    // 1.5 + 3 * 6.
    assert_eq!(s.fp.s()[0], 0x419C_0000);
}

/// VCMP.F32 s0, s1; VMRS `APSR_nzcv`, FPSCR; BMI past MOVS r2, #1: 1.5 is less than 3.
#[test]
fn a_branch_reads_a_comparison_s_flags() {
    let code = [0xEEB4, 0x0A60, 0xEEF1, 0xFA10, 0xD400, 0x2201];
    let m = completed(&[&code], with_values(0x6000_0000));
    assert_eq!((m.state().r[2], m.state().fp.fpscr()), (0, 0x8000_0000));
}

// ---- the writers of what the check's word mirrors ----

/// A store that turns CP10 off, after an FP instruction in the same block: the next one raises NOCP. By STR, and by
/// VSTR s2, \[r1\], an FP instruction itself.
#[test]
fn a_store_to_cpacr_makes_the_next_fp_instruction_check_again() {
    let vstr: [u16; 2] = [0xED81, 0x1A00];
    for (store, after) in [(&[STR][..], 6), (&vstr, 8)] {
        let m = raised_in_a_context(&[&S0_ONE, store, &S1_TWO], (after, NOCP), at(CPACR, 0));
        assert_eq!(s0_s1(&m), [ONE, 0]);
    }
    let m = completed(&[&S0_ONE, &[STR], &S1_TWO], at(CPACR, ON));
    assert_eq!(s0_s1(&m), [ONE, TWO]);
}

/// A store that sets ASPEN, after an FP instruction that made no context, ASPEN 0: the next one makes it. LSPACT 1,
/// which the store sets too, makes it save the registers first, at FPCAR. MRS r6, CONTROL; STR; VMOV; MRS r5, CONTROL.
#[test]
fn a_store_to_fpccr_makes_the_next_fp_instruction_check_again() {
    let mrs_r5: [u16; 2] = [0xF3EF, 0x8514];
    let code: &[&[u16]] = &[&S0_ONE, &MRS_R6, &[STR], &S1_TWO, &mrs_r5];
    let m = completed(code, |s| {
        at(FPCCR, ASPEN_LSPEN | 1)(s);
        s.fp.set_fpccr(0);
        s.fp.set_fpcar(RAM);
        s.fp.set_fpscr(0xF000_0000);
    });
    assert_eq!((m.word(RAM), m.word(RAM + 0x40)), (ONE, 0xF000_0000));
    assert_eq!(m.state().fp.fpccr(), ASPEN_LSPEN);
    assert_eq!((m.state().r[6], m.state().r[5]), (0, FPCA));
    assert_eq!((s0_s1(&m), m.state().fp.fpscr()), ([ONE, TWO], 0));
}

/// MSR CONTROL that clears FPCA ends the context, as `R[n]<2>` writes it [§C2.4.126 p.763]: the next FP instruction
/// makes a new one, FPSCR FPDSCR. VMSR FPSCR, r4 before it.
#[test]
fn msr_of_fpca_makes_the_next_fp_instruction_check_again() {
    let vmsr: [u16; 2] = [0xEEE1, 0x4A10];
    let code: &[&[u16]] = &[&vmsr, &MSR_CONTROL, &MRS_R6, &S1_TWO];
    let m = completed(code, |s| {
        on(s);
        s.r[4] = 0xF000_0000;
        s.fp.set_fpdscr(0x0040_0000);
    });
    assert_eq!((m.state().r[6], m.state().control), (0, FPCA));
    assert_eq!(m.state().fp.fpscr(), 0x0040_0000);
}

/// MSR CONTROL that sets nPRIV, CP10 on for privileged code alone: the next FP instruction raises NOCP.
#[test]
fn msr_of_npriv_makes_the_next_fp_instruction_check_again() {
    let code: &[&[u16]] = &[&S0_ONE, &MSR_CONTROL, &S1_TWO];
    let m = raised_in_a_context(code, (8, NOCP), |s| {
        s.fp.set_cpacr(PRIVILEGED);
        s.r[0] = NPRIV | FPCA;
    });
    assert_eq!(s0_s1(&m), [ONE, 0]);
}

/// The same in an IT block whose condition holds: CMP; IT EQ; MSR CONTROL, r0, behind which the check doesn't hold.
#[test]
fn a_conditional_msr_of_npriv_makes_the_next_fp_instruction_check_again() {
    let code: &[&[u16]] = &[&S0_ONE, &[CMP_EQUAL, IT_EQ], &MSR_CONTROL, &S1_TWO];
    let m = raised_in_a_context(code, (12, NOCP), |s| {
        s.fp.set_cpacr(PRIVILEGED);
        s.r[0] = NPRIV | FPCA;
    });
    assert_eq!(s0_s1(&m), [ONE, 0]);
}

/// The return's change of the privilege, CP10 on for privileged code alone: SVC's handler runs its FP instruction, after one the thread ran
/// privileged; it sets nPRIV and returns, and the thread's next one raises NOCP. ASPEN 0, so that no context is active
/// and the return has none to load, whose own check of CP10 would raise NOCP before the thread's.
#[test]
fn a_return_to_an_unprivileged_thread_makes_the_next_fp_instruction_check_again() {
    // MSR CONTROL, r0 in the handler, SPSEL 0 there.
    let handler_code = [&S1_TWO[..], &MSR_CONTROL, &[BX_LR]].concat();
    let code = [&S0_ONE[..], &[SVC], &S0_ONE, &[BKPT]].concat();
    let (m, pc) = halted(|| {
        built(&code, &[(SV_CALL, &handler_code)], |s| {
            s.fp.set_cpacr(PRIVILEGED);
            s.fp.set_fpccr(0);
            s.r[0] = NPRIV | FPCA;
        })
    });
    assert_eq!((pc, m.state().cfsr), (handler(HARD_FAULT), NOCP));
    assert_eq!(m.frame(MSP - 0x20)[6], CODE + 6);
    assert_eq!(s0_s1(&m), [ONE, TWO]);
}

/// The same from a thread unprivileged from the start, on the process stack, whose handler is privileged by its mode:
/// the entry's change of the mode, then the return's.
#[test]
fn an_unprivileged_thread_raises_nocp_behind_a_handler_that_ran_an_fp_instruction() {
    let handler_code = [&S1_TWO[..], &[BX_LR]].concat();
    let code = [&[SVC][..], &S0_ONE, &[BKPT]].concat();
    let (m, pc) = halted(|| {
        built(&code, &[(SV_CALL, &handler_code)], |s| {
            s.fp.set_cpacr(PRIVILEGED);
            (s.control, s.sp, s.other_sp) = (NPRIV | SPSEL, PSP, MSP);
        })
    });
    assert_eq!((pc, m.state().cfsr), (handler(HARD_FAULT), NOCP));
    assert_eq!(m.frame(PSP - 0x20)[6], CODE + 2);
    assert_eq!(s0_s1(&m), [0, TWO]);
}

/// The FPU's state after VMOV s0, #1.0 with CP10 on, the check to run again.
fn to_check_again() -> FpState {
    let mut fp = FpState::new(Fpu::FPV5_SINGLE);
    fp.set_cpacr(ON);
    let mut s = [0; 32];
    s[0] = ONE;
    fp.set_s(s);
    fp
}

/// [`to_check_again`] with the context reserved in the frame of an entry.
fn reserved() -> FpState {
    let mut fp = to_check_again();
    fp.set_fpccr(ASPEN_LSPEN | RESERVED);
    fp.set_fpcar(FP_FRAME + 0x20);
    fp
}

/// An entry makes the check run again: VMOV s0; SVC.
#[test]
fn an_entry_clears_the_check() {
    let code = [&S0_ONE[..], &[SVC, BKPT]].concat();
    let (m, pc) = halted(|| built(&code, &[], on));
    assert_eq!((pc, m.state().fp), (handler(SV_CALL), reserved()));
}

/// The entry of an exception whose vector faults too, which locks up: VMOV s0; SVC with VTOR where no memory is.
#[test]
fn an_entry_without_its_vector_clears_the_check() {
    let code = [&S0_ONE[..], &[SVC, BKPT]].concat();
    let mut m = built(&code, &[], on);
    m.state_mut().vtor = NOWHERE;
    assert_eq!(m.run(10_000), LOCKED_UP);
    assert_eq!((m.state().ipsr, m.state().fp), (HARD_FAULT, reserved()));
}

/// A return that locks up: VMOV s0; BX LR from `SVCall`, which isn't active, to Thread mode, where INVPC's `UsageFault`
/// escalates and can't preempt FAULTMASK's -1 [§E2.1.196 p.2011-2012 lines 17-60].
#[test]
fn a_return_that_locks_up_clears_the_check() {
    let code = [&S0_ONE[..], &[BX_LR]].concat();
    let mut m = built(&code, &[], |s| {
        on(s);
        (s.ipsr, s.active, s.faultmask) = (SV_CALL, 1 << HARD_FAULT, 1);
        s.lr = 0xFFFF_FFB8;
    });
    assert_eq!(m.run(10_000), LOCKED_UP);
    assert_eq!((m.state().ipsr, m.state().fp), (0, to_check_again()));
}

/// A reset clears CPACR and the check: the first FP instruction after it raises NOCP. The core keeps its FPU: with
/// CPACR set after another reset, the program runs to its end.
#[test]
fn a_reset_makes_the_next_fp_instruction_check_again() {
    let code = [&S0_ONE[..], &[BKPT]].concat();
    let mut m = built(&code, &[], on);
    assert_eq!(m.halt(), CODE + 4);
    let bus = m.core.bus().clone();
    m.core.arch_mut().reset(&bus, FLASH, true);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!((m.state().cfsr, s0_s1(&m)), (NOCP, [0, 0]));
    m.core.arch_mut().reset(&bus, FLASH, true);
    assert_eq!(m.state().fp, FpState::new(Fpu::FPV5_SINGLE));
    on(m.state_mut());
    assert_eq!(m.halt(), CODE + 4);
    assert_eq!(s0_s1(&m), [ONE, 0]);
}

/// An FP instruction whose condition fails makes no check, also none for the ones behind it: NOCP at the next, with
/// CP10 off, and at the conditional one where its condition holds, with ITSTATE, 0x08, in the frame's bits 15:10.
#[test]
fn a_conditional_fp_instruction_checks_for_itself_alone() {
    let code = |it| [&[CMP_EQUAL, it][..], &S0_ONE, &S1_TWO].concat();
    let m = raised(&[&code(IT_NE)], (8, NOCP), |_| {});
    assert_eq!(m.frame(MSP - 0x20)[7], 0x6000_0000 | T);
    let m = raised(&[&code(IT_EQ)], (4, NOCP), |_| {});
    assert_eq!(m.frame(MSP - 0x20)[7], 0x6000_0800 | T);
    for (it, s0) in [(IT_NE, 0), (IT_EQ, ONE)] {
        let m = completed(&[&code(it)], on);
        assert_eq!((s0_s1(&m), m.state().control), ([s0, TWO], FPCA));
    }
}

/// The flags cross the check: CMP; VMOV s0; IT EQ; VMOVEQ s1, whose condition is the CMP's.
#[test]
fn the_flags_before_the_check_hold_behind_it() {
    for (r1, s1) in [(0, TWO), (1, 0)] {
        // CMP r0, r1.
        let code: &[&[u16]] = &[&[0x4288], &S0_ONE, &[IT_EQ], &S1_TWO];
        let m = completed(code, |s| {
            on(s);
            s.r[1] = r1;
        });
        assert_eq!(s0_s1(&m), [ONE, s1], "{r1}");
    }
}

/// An access of an FP instruction that ends the run in the middle of it, the rest its cold copy's: VSTR d0 to FPCCR,
/// whose store asks the engine at the next boundary, and FPCAR, the copy's word; then an FP instruction in the next
/// block, and LDR r2, \[r1, #4\], FPCAR.
#[test]
fn a_cold_copy_of_an_fp_store_stores_the_rest() {
    let vstr_d0: [u16; 2] = [0xED81, 0x0B00];
    let m = completed(&[&S0_ONE, &vstr_d0, &S1_TWO, &[0x684A]], |s| {
        at(FPCCR, 0)(s);
        let mut words = [0; 32];
        words[1] = RAM + 0x100;
        s.fp.set_s(words);
    });
    assert_eq!((m.state().r[2], s0_s1(&m)), (RAM + 0x100, [ONE, TWO]));
}

// ---- the loads and stores ----

/// The word `k` a load finds, and S`k` of a store.
const fn loaded(k: u32) -> u32 {
    0xA000 + k
}
const fn held(k: u32) -> u32 {
    0xB000 + k
}

/// A machine of `code` with CP10 on, S`k` [`held`], the RAM's words from `from` on [`loaded`], and what `setup` sets.
fn with_words(code: &[u16], from: u32, setup: impl Fn(&mut Armv8mState)) -> (Machine, u32) {
    let code = [code, &[BKPT]].concat();
    halted(|| {
        let mut m = built(&code, &[], |s| {
            on(s);
            s.fp.set_s(core::array::from_fn(|k| {
                held(u32::try_from(k).expect("a register"))
            }));
            setup(s);
        });
        for k in (0..32).take_while(|k| from + 4 * k < RAM + RAM_SIZE) {
            m.set_word(from + 4 * k, loaded(k));
        }
        m
    })
}

/// S0 to S31, `first` of them [`loaded`], the others [`held`].
fn registers(first: u32) -> [u32; 32] {
    core::array::from_fn(|k| {
        let k = u32::try_from(k).expect("a register");
        if k < first { loaded(k) } else { held(k) }
    })
}

/// VPUSH and VPOP of 32 registers, and VLDMIA r1!: every word at its place, the base past them [§C2.4.362 p.1155].
#[test]
fn a_list_of_32_registers_moves_every_word() {
    // VPUSH {s0-s31}; VLDMIA r1!, {s0-s31}.
    let code = [0xED2D, 0x0A20, 0xECB1, 0x0A20];
    let (m, pc) = with_words(&code, RAM, |s| s.r[1] = RAM);
    let s = m.state();
    assert_eq!((pc, s.sp, s.r[1]), (CODE + 8, MSP - 0x80, RAM + 0x80));
    assert_eq!(s.fp.s(), registers(32));
    for k in 0..32 {
        assert_eq!(m.word(MSP - 0x80 + 4 * k), held(k), "word {k}");
    }
    // VPOP {s0-s31}.
    let (m, _) = with_words(&[0xECBD, 0x0A20], MSP - 0x80, |s| s.sp = MSP - 0x80);
    assert_eq!((m.state().sp, m.state().fp.s()), (MSP, registers(32)));
}

/// FLDMIAX r1!, {d0} and FSTMDBX r1!, {d0}, the deprecated forms of an odd `imm8`: two words, and three on the base
/// [§C2.4.63 p.639-640, §C2.4.64].
#[test]
fn the_deprecated_forms_move_two_words_a_register_and_the_base_by_one_more() {
    let (m, _) = with_words(&[0xECB1, 0x0B03], RAM, |s| s.r[1] = RAM);
    assert_eq!((m.state().r[1], m.state().fp.s()), (RAM + 12, registers(2)));
    let (m, _) = with_words(&[0xED21, 0x0B03], RAM, |s| s.r[1] = RAM + 12);
    assert_eq!(m.state().r[1], RAM);
    let words = [0, 4, 8].map(|at| m.word(RAM + at));
    assert_eq!(words, [held(0), held(1), loaded(2)]);
}

/// A fault in the middle, 2 words before the RAM's end: VLDMIA r1!, {s0-s3} keeps the registers it loaded, VSTMIA r1!,
/// {s0-s3} the words it stored, and both the base [§B3.27.2 p.129, p.131].
#[test]
fn a_fault_in_the_middle_keeps_what_was_moved_and_the_base() {
    let base = RAM + RAM_SIZE - 8;
    for (code, words, first) in [
        ([0xECB1, 0x0A04], [loaded(0), loaded(1)], 2),
        ([0xECA1, 0x0A04], [held(0), held(1)], 0),
    ] {
        let (m, pc) = with_words(&code, base, |s| s.r[1] = base);
        let s = m.state();
        assert_eq!(pc, handler(HARD_FAULT), "{code:04x?}");
        let cause = (PRECISERR | BFARVALID, RAM + RAM_SIZE);
        assert_eq!((s.cfsr, s.bfar), cause, "{code:04x?}");
        assert_eq!((s.r[1], s.fp.s()), (base, registers(first)), "{code:04x?}");
        assert_eq!([m.word(base), m.word(base + 4)], words, "{code:04x?}");
    }
}

/// An address that isn't a multiple of 4 raises UNALIGNED, no word moved: VLDR and VSTR of s0 and of d0, VLDMIA and
/// VSTMIA of r1; one that is a multiple of 4 but not of 8 is aligned for d0 [§C2.4.363 p.1158].
#[test]
fn an_address_that_is_no_multiple_of_4_raises_unaligned() {
    for code in [
        [0xED91, 0x0A00],
        [0xED81, 0x0A00],
        [0xED91, 0x0B00],
        [0xED81, 0x0B00],
        [0xECB1, 0x0A04],
        [0xECA1, 0x0A04],
    ] {
        let (m, pc) = with_words(&code, RAM, |s| s.r[1] = RAM + 2);
        let s = m.state();
        assert_eq!(
            (pc, s.cfsr),
            (handler(HARD_FAULT), UNALIGNED),
            "{code:04x?}"
        );
        assert_eq!((s.r[1], s.fp.s()), (RAM + 2, registers(0)), "{code:04x?}");
        assert_eq!(m.word(RAM), loaded(0), "{code:04x?}");
    }
    let (m, _) = with_words(&[0xED91, 0x0B00], RAM + 4, |s| s.r[1] = RAM + 4);
    assert_eq!(m.state().fp.s(), registers(2));
}

/// STKOF before any access where the value written to SP is below the limit: VPUSH {s0-s31} and VLDMDB sp!, {s0-s31},
/// from SP at the main stack's top, the entry's frame, with room for the context, at the limit [§C2.4.482, §C2.4.362
/// p.1155-1156]. The words below the frame and its reserved ones, from the 15th on, stay.
#[test]
fn a_list_below_the_limit_raises_stkof_with_no_access() {
    let limit = FP_FRAME;
    for code in [[0xED2D, 0x0A20], [0xED3D, 0x0A20]] {
        let (m, pc) = with_words(&code, MSP - 0x80, |s| s.limits.set_msplim(limit));
        let s = m.state();
        assert_eq!((pc, s.cfsr), (handler(HARD_FAULT), STKOF), "{code:04x?}");
        assert_eq!((s.sp, s.fp.s()), (limit, registers(0)), "{code:04x?}");
        assert_eq!(m.frame(limit)[6], CODE, "{code:04x?}");
        for k in (0..6).chain(14..32) {
            assert_eq!(m.word(MSP - 0x80 + 4 * k), loaded(k), "{code:04x?}");
        }
    }
}

/// SP 8 below a limit raised above it: VPOP {s0, s1} would leave SP at the limit, but checks SP before its loads, as
/// POP does; VSTMIA sp!, {s0, s1} checks the value it writes and completes. SP 0x10 below it, VSTMIA raises STKOF too.
#[test]
fn vpop_checks_sp_and_vstm_the_value_written() {
    let limited = |code: [u16; 2], sp| {
        with_words(&code, MSP - 0x10, move |s| {
            s.sp = sp;
            s.limits.set_msplim(MSP);
        })
    };
    let (vpop, vstm) = ([0xECBD, 0x0A02], [0xECAD, 0x0A02]);
    for (code, sp) in [(vpop, MSP - 8), (vstm, MSP - 0x10)] {
        let (m, pc) = limited(code, sp);
        let s = m.state();
        assert_eq!((pc, s.cfsr), (handler(HARD_FAULT), STKOF), "{code:04x?}");
        assert_eq!(s.fp.s(), registers(0), "{code:04x?}");
        assert_eq!(m.word(MSP - 0x10), loaded(0), "{code:04x?}");
    }
    let (m, pc) = limited(vstm, MSP - 8);
    assert_eq!((pc, m.state().sp), (CODE + 4, MSP));
    assert_eq!([m.word(MSP - 8), m.word(MSP - 4)], [held(0), held(1)]);
}

/// VLDMIA sp, {s0, s1}, which doesn't write SP, checks no limit: SP 8 below it, the load completes.
#[test]
fn a_list_at_sp_without_writeback_checks_no_limit() {
    let (m, pc) = with_words(&[0xEC9D, 0x0A02], MSP - 8, |s| {
        s.sp = MSP - 8;
        s.limits.set_msplim(MSP);
    });
    assert_eq!((pc, m.state().sp, m.state().cfsr), (CODE + 4, MSP - 8, 0));
    assert_eq!(m.state().fp.s(), registers(2));
}

/// 48 VLDMIA r1, {s0-s31}, a block of the cap by its count of instructions, whose accesses are more than a block holds:
/// they all run, each its cycle.
#[test]
fn forty_eight_loads_of_32_registers_run() {
    let code = [0xEC91, 0x0A20].repeat(48);
    let (m, pc) = with_words(&code, RAM, |s| s.r[1] = RAM);
    assert_eq!((pc, m.cycles), (CODE + 4 * 48, 48 + 3));
    assert_eq!(m.state().fp.s(), registers(32));
}
