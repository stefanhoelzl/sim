//! Class C, system instructions and hints (rest-instructions.md, "Tests that decide done"): each MRS and MSR register
//! with and without privilege, in Thread and Handler mode; FAULTMASK at priority -1; the `BASEPRI_MAX` comparison;
//! CPS; each stop at the next instruction with its pc and ITSTATE; SVC; the hints and barriers as NOPs; NOCP.
//!
//! The privilege and register rules are today's (lower/system.rs): privileged in Handler mode or with CONTROL.nPRIV
//! 0 (`CurrentModeIsPrivileged` [DDI0553 rB.z §E2.1.67 p.1949]); SP is the process stack in Thread mode with
//! CONTROL.SPSEL 1, else the main one [DDI0553 rB.z §B3.8 p.78]; the execution priority is -1 or below in NMI and
//! `HardFault` (IPSR 2 and 3) [DDI0553 rB.z §B3.9 p.80]. This test's costs: a system instruction and a barrier 50,
//! a hint 31, a wait 50, the exception 40, IT 30, B 20 and its refill 100.

use sim::RunEnd;

use crate::{Armv8mSlot as S, Exception, ExecutionState, Resolution, Unpredictable};

use super::{B_SELF, CODE, core, first_block, isa_with};

/// The main and the process stack pointer of the modes.
const MSP: u32 = 0x2000_0800;
const PSP: u32 = 0x2000_0400;

/// Where a test runs: privileged Thread mode on the process stack, the same unprivileged, or Handler mode
/// (`SVCall`, 11) with CONTROL 0b11, privileged and on the main stack whatever CONTROL says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Privileged,
    Unprivileged,
    Handler,
}

const MODES: [Mode; 3] = [Mode::Privileged, Mode::Unprivileged, Mode::Handler];

/// The slots of `mode`: IPSR, CONTROL, and the two stack pointers.
fn mode(mode: Mode) -> [(S, u32); 4] {
    match mode {
        Mode::Privileged => [
            (S::Ipsr, 0),
            (S::Control, 0b10),
            (S::Sp, PSP),
            (S::OtherSp, MSP),
        ],
        Mode::Unprivileged => [
            (S::Ipsr, 0),
            (S::Control, 0b11),
            (S::Sp, PSP),
            (S::OtherSp, MSP),
        ],
        Mode::Handler => [
            (S::Ipsr, 11),
            (S::Control, 0b11),
            (S::Sp, MSP),
            (S::OtherSp, PSP),
        ],
    }
}

/// The special registers of a test: N 1, Z 0, C 1, V 0, Q 1, GE 0b1010; the limits, PRIMASK 1, BASEPRI 0x40,
/// FAULTMASK 1.
const SPECIAL: [(S, u32); 11] = [
    (S::N, 1),
    (S::Z, 0),
    (S::C, 1),
    (S::V, 0),
    (S::Q, 1),
    (S::Ge, 0b1010),
    (S::Msplim, 0x2000_0100),
    (S::Psplim, 0x2000_0200),
    (S::Primask, 1),
    (S::Basepri, 0x40),
    (S::Faultmask, 1),
];

/// `MRS r0, <SYSm>` [DDI0553 rB.z §C2.4.125 p.755].
const fn mrs(sysm: u16) -> [u16; 2] {
    [0xF3EF, 0x8000 | sysm]
}

/// APSR as MRS reads it: N, Z, C, V, Q in bits 31:27, GE in bits 19:16.
const APSR: u32 = 0xA80A_0000;

/// Each special register MRS reads, and r0 in each mode of [`MODES`] [DDI0553 rB.z §C2.4.125 p.756-758]: the APSR
/// at any privilege, IPSR only privileged, EPSR as 0; the stack pointers, the limits, and the masks only
/// privileged, `BASEPRI_MAX` as BASEPRI; CONTROL\[1:0\] at any privilege.
const READS: [(&str, u16, [u32; 3]); 16] = [
    ("APSR", 0, [APSR, APSR, APSR]),
    ("IAPSR", 1, [APSR, APSR, APSR | 0xB]),
    ("EAPSR", 2, [APSR, APSR, APSR]),
    ("XPSR", 3, [APSR, APSR, APSR | 0xB]),
    ("IPSR", 5, [0, 0, 0xB]),
    ("EPSR", 6, [0, 0, 0]),
    ("IEPSR", 7, [0, 0, 0xB]),
    ("MSP", 8, [MSP, 0, MSP]),
    ("PSP", 9, [PSP, 0, PSP]),
    ("MSPLIM", 10, [0x2000_0100, 0, 0x2000_0100]),
    ("PSPLIM", 11, [0x2000_0200, 0, 0x2000_0200]),
    ("PRIMASK", 16, [1, 0, 1]),
    ("BASEPRI", 17, [0x40, 0, 0x40]),
    ("BASEPRI_MAX", 18, [0x40, 0, 0x40]),
    ("FAULTMASK", 19, [1, 0, 1]),
    ("CONTROL", 20, [0b10, 0b11, 0b11]),
];

/// A core of `code` and `B .` in `mode` with the special registers of [`SPECIAL`] and `regs`.
fn core_in(code: &[u16], mode: Mode, regs: &[(S, u32)]) -> sim::Core<crate::Armv8m> {
    let mut program = code.to_vec();
    program.push(B_SELF);
    let mut all: Vec<(S, u32)> = SPECIAL.to_vec();
    all.extend(self::mode(mode));
    all.extend(regs);
    core(&program, &all)
}

#[test]
fn mrs_reads_each_special_register_by_privilege_and_mode() {
    for (name, sysm, values) in READS {
        for (mode, value) in MODES.into_iter().zip(values) {
            let insn = mrs(sysm);
            let mut core = core_in(&insn, mode, &[(S::R0, 0xDEAD_BEEF)]);
            assert_eq!(first_block(&mut core), RunEnd::BudgetSpent, "{name}");
            assert_eq!(core.state[S::R0], value, "{name} in {mode:?}");
            assert_eq!(core.budget.now().get(), 170, "{name}");
        }
    }
}

/// Without the DSP extension MRS reads GE as 0 [DDI0553 rB.z §C2.4.125 p.756, lines 21-22].
#[test]
fn mrs_reads_ge_only_with_the_dsp_extension() {
    let mut core = core_in(&mrs(0), Mode::Privileged, &[]);
    core.isa = isa_with(false, crate::unpredictable::undefined);
    first_block(&mut core);
    assert_eq!(core.state[S::R0], APSR & !0x000F_0000);
}

/// `MSR <SYSm>, r1` with mask `mask` [DDI0553 rB.z §C2.4.126 p.760].
const fn msr(mask: u16, sysm: u16) -> [u16; 2] {
    [0xF381, 0x8000 | mask << 10 | sysm]
}

/// The value an MSR test writes: bits 31:27 0b01010 (N 0, Z 1, C 0, V 1, Q 0), GE 0b0101, low byte 0xA5.
const VALUE: u32 = 0x5005_00A5;

/// The slots an MSR writes, by mode of [`MODES`]: each `(slot, value)` the run leaves different from the start.
type Writes = [&'static [(S, u32)]; 3];

const NZCVQ: &[(S, u32)] = &[(S::N, 0), (S::Z, 1), (S::C, 0), (S::V, 1), (S::Q, 0)];
const GE: &[(S, u32)] = &[(S::Ge, 0b0101)];
const NZCVQG: &[(S, u32)] = &[
    (S::N, 0),
    (S::Z, 1),
    (S::C, 0),
    (S::V, 1),
    (S::Q, 0),
    (S::Ge, 0b0101),
];

/// Each MSR: its name, mask, and `SYSm`, the slots it writes in each mode, and whether it stops the run at the next
/// instruction [DDI0553 rB.z §C2.4.126 p.762-763]. The APSR at any privilege, the rest only privileged; the stack
/// pointers `R[n][31:2]:'00'` into the active one or the other, the limits `R[n][31:3]:'000'`, BASEPRI its
/// implemented bits (four here, 0xF0); FAULTMASK above priority -1; CONTROL's nPRIV and SPSEL, a change of SPSEL in
/// Thread mode swapping the stack pointers, none in Handler mode. A write of PRIMASK, BASEPRI, `BASEPRI_MAX`, or
/// FAULTMASK can unmask an interrupt: the run stops at the next instruction, whatever the privilege.
const WRITES: [(&str, u16, u16, Writes, bool); 15] = [
    ("APSR_nzcvq", 0b10, 0, [NZCVQ, NZCVQ, NZCVQ], false),
    ("APSR_g", 0b01, 0, [GE, GE, GE], false),
    ("APSR_nzcvqg", 0b11, 0, [NZCVQG, NZCVQG, NZCVQG], false),
    ("IAPSR_nzcvq", 0b10, 1, [NZCVQ, NZCVQ, NZCVQ], false),
    ("XPSR_nzcvqg", 0b11, 3, [NZCVQG, NZCVQG, NZCVQG], false),
    ("IPSR", 0b10, 5, [&[], &[], &[]], false),
    ("EPSR", 0b10, 6, [&[], &[], &[]], false),
    (
        "MSP",
        0b10,
        8,
        [&[(S::OtherSp, 0x5005_00A4)], &[], &[(S::Sp, 0x5005_00A4)]],
        false,
    ),
    (
        "PSP",
        0b10,
        9,
        [&[(S::Sp, 0x5005_00A4)], &[], &[(S::OtherSp, 0x5005_00A4)]],
        false,
    ),
    (
        "MSPLIM",
        0b10,
        10,
        [
            &[(S::Msplim, 0x5005_00A0)],
            &[],
            &[(S::Msplim, 0x5005_00A0)],
        ],
        false,
    ),
    (
        "PSPLIM",
        0b10,
        11,
        [
            &[(S::Psplim, 0x5005_00A0)],
            &[],
            &[(S::Psplim, 0x5005_00A0)],
        ],
        false,
    ),
    (
        "PRIMASK",
        0b10,
        16,
        [&[(S::Primask, 1)], &[], &[(S::Primask, 1)]],
        true,
    ),
    (
        "BASEPRI",
        0b10,
        17,
        [&[(S::Basepri, 0xA0)], &[], &[(S::Basepri, 0xA0)]],
        true,
    ),
    (
        "FAULTMASK",
        0b10,
        19,
        [&[(S::Faultmask, 1)], &[], &[(S::Faultmask, 1)]],
        true,
    ),
    (
        "CONTROL",
        0b10,
        20,
        [
            &[(S::Control, 0b01), (S::Sp, MSP), (S::OtherSp, PSP)],
            &[],
            &[(S::Control, 0b01)],
        ],
        false,
    ),
];

/// The start of an MSR test: [`SPECIAL`] with PRIMASK and FAULTMASK clear, the mode, r1 [`VALUE`].
fn msr_start(mode: Mode) -> sim::CoreState<S> {
    let mut state = sim::CoreState::new();
    for (slot, value) in SPECIAL.into_iter().chain(self::mode(mode)) {
        state[slot] = value;
    }
    state[S::T] = 1;
    state[S::Primask] = 0;
    state[S::Faultmask] = 0;
    state[S::R1] = VALUE;
    state
}

#[test]
fn msr_writes_each_special_register_by_privilege_and_mode() {
    for (name, mask, sysm, writes, stops) in WRITES {
        for (mode, written) in MODES.into_iter().zip(writes) {
            let start = msr_start(mode);
            let regs: Vec<(S, u32)> = S::ALL.iter().map(|&s| (s, start[s])).collect();
            let insn = msr(mask, sysm);
            let mut core = core(&[insn[0], insn[1], B_SELF], &regs);
            let mut expected = start.clone();
            for &(slot, value) in written {
                expected[slot] = value;
            }
            let (end, pc, cycles) = if stops {
                (RunEnd::Sync, CODE + 4, 50)
            } else {
                (RunEnd::BudgetSpent, CODE + 4, 170)
            };
            assert_eq!(first_block(&mut core), end, "{name} in {mode:?}");
            for slot in S::ALL {
                assert_eq!(
                    core.state[slot], expected[slot],
                    "{name} in {mode:?}: {slot:?}"
                );
            }
            assert_eq!((core.state.pc(), core.budget.now().get()), (pc, cycles));
        }
    }
}

/// A table that executes MSR writing GE without the DSP extension, as the Cortex-M33's would; every other case
/// raises after the condition test.
const fn ge_executed(case: Unpredictable) -> Resolution {
    match case {
        Unpredictable::GeWithoutDsp => Resolution::Execute,
        _ => Resolution::UndefinedAfterCondition,
    }
}

/// Without the DSP extension an MSR writing GE is the case [`Unpredictable::GeWithoutDsp`] [DDI0553 rB.z §C2.4.126
/// p.762, lines 13-17], as the core's table resolves it: executed, `APSR_nzcvqg` writes the flags and Q and leaves
/// GE, system 50, B 20 and its refill 100; or UNDEFINSTR after the condition test (a table of every case so), the
/// exception's 40, nothing written.
#[test]
fn msr_writing_ge_without_the_dsp_extension_is_its_case() {
    let start = msr_start(Mode::Privileged);
    let regs: Vec<(S, u32)> = S::ALL.iter().map(|&s| (s, start[s])).collect();
    let insn = msr(0b11, 0);
    let mut core = core(&[insn[0], insn[1], B_SELF], &regs);
    core.isa = isa_with(false, ge_executed);
    assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
    assert_eq!(core.state[S::Ge], 0b1010);
    assert_eq!((core.state[S::Z], core.state[S::V]), (1, 1));
    assert_eq!(core.budget.now().get(), 170);
    let mut core = self::core(&[insn[0], insn[1], B_SELF], &regs);
    core.isa = isa_with(false, crate::unpredictable::undefined);
    assert_eq!(first_block(&mut core), RunEnd::Sync);
    assert_eq!(core.state[S::Exception], u32::from(Exception::UndefInstr));
    assert_eq!((core.state[S::Z], core.state[S::Ge]), (0, 0b1010));
    assert_eq!((core.state.pc(), core.budget.now().get()), (CODE, 40));
}

/// The executing table of the case raises the other cases: `CPSIE` of neither mask, an `Encoding`, without the DSP
/// extension too.
#[test]
fn the_table_that_executes_the_case_raises_the_others() {
    let mut core = core(&[0xB660, B_SELF], &[]);
    core.isa = isa_with(false, ge_executed);
    assert_eq!(first_block(&mut core), RunEnd::Sync);
    assert_eq!(core.state[S::Exception], u32::from(Exception::UndefInstr));
}

/// With the DSP extension, MSR writing GE is no case: the strictest table executes it.
#[test]
fn msr_writing_ge_with_the_dsp_extension_writes_it() {
    let start = msr_start(Mode::Privileged);
    let regs: Vec<(S, u32)> = S::ALL.iter().map(|&s| (s, start[s])).collect();
    let insn = msr(0b01, 0);
    let mut core = core(&[insn[0], insn[1], B_SELF], &regs);
    assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
    assert_eq!(core.state[S::Ge], 0b0101);
}

/// `MSR BASEPRI_MAX, r1` [DDI0553 rB.z §C2.4.126 p.763, lines 91-97]: BASEPRI takes a nonzero value below it, or any
/// nonzero value while it is 0, its implemented bits (0xF0); a value whose implemented bits are 0 clears it.
/// Otherwise it stays. A stop at the next instruction either way.
#[test]
fn basepri_max_writes_only_a_higher_priority() {
    for (basepri, value, result) in [
        (0x40, 0x20, 0x20),
        (0x40, 0x60, 0x40),
        (0x40, 0x40, 0x40),
        (0x40, 0x00, 0x40),
        (0x40, 0x3F, 0x30),
        (0x40, 0x0F, 0x00),
        (0x00, 0x80, 0x80),
        (0x00, 0x00, 0x00),
        (0x40, 0x1_0020, 0x20),
    ] {
        let mut regs = mode(Mode::Privileged).to_vec();
        regs.extend([(S::Basepri, basepri), (S::R1, value)]);
        let insn = msr(0b10, 18);
        let mut core = core(&[insn[0], insn[1], B_SELF], &regs);
        assert_eq!(first_block(&mut core), RunEnd::Sync);
        assert_eq!(
            core.state[S::Basepri],
            result,
            "{basepri:#x} and {value:#x}"
        );
        assert_eq!((core.state.pc(), core.budget.now().get()), (CODE + 4, 50));
    }
}

/// FAULTMASK is set only above priority -1, cleared at any: `MSR FAULTMASK, r1` [DDI0553 rB.z §C2.4.126 p.763,
/// lines 100-104] and `CPSID f` [DDI0553 rB.z §C2.4.43 p.607] in NMI (2) and `HardFault` (3) leave it clear, in
/// `SVCall` (11) and Thread mode set it; `MSR` of 0 and `CPSIE f` clear it in each. CPSID is no stop, CPSIE is.
#[test]
fn faultmask_is_set_only_above_priority_minus_1() {
    let set_msr = msr(0b10, 19);
    for (ipsr, settable) in [(2, false), (3, false), (11, true), (0, true)] {
        for (code, value, start, sets) in [
            (&set_msr[..], 1, 0, settable),
            (&[0xB671], 1, 0, settable),
            (&set_msr[..], 0, 1, false),
            (&[0xB661], 0, 1, false),
        ] {
            let regs = [(S::Ipsr, ipsr), (S::R1, value), (S::Faultmask, start)];
            let mut program = code.to_vec();
            program.push(B_SELF);
            let mut core = core(&program, &regs);
            first_block(&mut core);
            let expected = u32::from(sets);
            assert_eq!(
                core.state[S::Faultmask],
                expected,
                "{code:04x?} at IPSR {ipsr} from {start}"
            );
        }
    }
}

/// `CPSIE i` [DDI0553 rB.z §C2.4.43 p.606] clears PRIMASK and stops the run at the next instruction (it can unmask an
/// interrupt); `CPSID i` sets it and goes on; unprivileged, each changes nothing; with neither I nor F (`0xB660`,
/// CONSTRAINED UNPREDICTABLE [DDI0553 rB.z §C2.4.43 p.606]) UNDEFINSTR after the condition test, as the TRM names
/// no behavior and an UNDEFINED encoding raises.
#[test]
fn cps_sets_and_clears_the_masks_and_cpsie_stops() {
    for (insn, control, start, primask, end, cycles) in [
        (0xB662, 0, 1, 0, RunEnd::Sync, 50),
        (0xB672, 0, 0, 1, RunEnd::BudgetSpent, 170),
        (0xB662, 1, 1, 1, RunEnd::Sync, 50),
        (0xB672, 1, 0, 0, RunEnd::BudgetSpent, 170),
    ] {
        let regs = [(S::Control, control), (S::Primask, start)];
        let mut core = core(&[insn, B_SELF], &regs);
        assert_eq!(first_block(&mut core), end, "{insn:04x}");
        assert_eq!(
            core.state[S::Primask],
            primask,
            "{insn:04x} nPRIV {control}"
        );
        assert_eq!(
            (core.state.pc(), core.budget.now().get()),
            (CODE + 2, cycles)
        );
    }
    let mut core = core(&[0xB660, B_SELF], &[]);
    assert_eq!(first_block(&mut core), RunEnd::Sync);
    assert_eq!(core.state[S::Exception], u32::from(Exception::UndefInstr));
    assert_eq!((core.state.pc(), core.budget.now().get()), (CODE, 40));
}

/// A table that raises CPS in an IT block whatever the condition, as the Cortex-M33 does [100230 r1p0-08 §C.7
/// p.124]; every other case after the condition test.
const fn cps_first(case: Unpredictable) -> Resolution {
    match case {
        Unpredictable::CpsInItBlock => Resolution::UndefinedFirst,
        _ => Resolution::UndefinedAfterCondition,
    }
}

/// `IT EQ` [DDI0553 rB.z §C2.4.66 p.644] with Z clear, then `CPSID i`: UNDEFINSTR at the CPS though its condition
/// fails, ITSTATE as before it (0x08); IT 30, the raise 40. The same table raises CPS of neither mask, an
/// `Encoding`, after its condition test: in the IT block whose condition fails a NOP of the raise's cycles.
#[test]
fn cps_in_an_it_block_raises_whatever_its_condition() {
    let mut core = core(&[0xBF08, 0xB672, B_SELF], &[(S::Z, 0)]);
    core.isa = isa_with(true, cps_first);
    assert_eq!(first_block(&mut core), RunEnd::Sync);
    assert_eq!(core.state[S::Exception], u32::from(Exception::UndefInstr));
    assert_eq!((core.state.pc(), core.state[S::ItState]), (CODE + 2, 0x08));
    assert_eq!((core.state[S::Primask], core.budget.now().get()), (0, 70));
    let mut core = self::core(&[0xBF08, 0xB660, B_SELF], &[(S::Z, 0)]);
    core.isa = isa_with(true, cps_first);
    assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
    assert_eq!(core.state[S::Exception], u32::from(Exception::None));
}

/// The instructions that stop the run at the next instruction, as the first of `ITT EQ` (ITSTATE 0x04 after the IT,
/// 0x08 after the instruction) with Z set: `MSR PRIMASK, r1`, `MSR BASEPRI, r1`, `MSR BASEPRI_MAX, r1`, `MSR
/// FAULTMASK, r1` (system 50); `SEV` (hint 31), `WFE`, `WFI` (wait 50), in both lengths [DDI0553 rB.z §C2.4.179
/// p.843, §C2.4.490 p.1435, §C2.4.491 p.1436]; `SVC #5` (the exception 40) [DDI0553 rB.z §C2.4.242 p.947]. Each
/// leaves the pc at the next instruction, ITSTATE advanced past it, IT 30 and its own cycles charged; SVC raises
/// `SVCall` there, the others nothing. SEV sets the event register; WFE with it clear sleeps; WFI sleeps
/// [DDI0553 rB.z §B2.1 p.63-64].
#[test]
fn each_stop_is_at_the_next_instruction_with_itstate_advanced() {
    let svc = u32::from(Exception::Svc);
    let sleeping = u32::from(ExecutionState::Sleeping);
    for (code, cycles, (slot, value)) in [
        (&msr(0b10, 16)[..], 50, (S::Primask, 1)),
        (&msr(0b10, 17)[..], 50, (S::Basepri, 0xA0)),
        (&msr(0b10, 18)[..], 50, (S::Basepri, 0xA0)),
        (&msr(0b10, 19)[..], 50, (S::Faultmask, 1)),
        (&[0xBF40], 31, (S::Event, 1)),
        (&[0xF3AF, 0x8004], 31, (S::Event, 1)),
        (&[0xBF20], 50, (S::ExecutionState, sleeping)),
        (&[0xF3AF, 0x8002], 50, (S::ExecutionState, sleeping)),
        (&[0xBF30], 50, (S::ExecutionState, sleeping)),
        (&[0xF3AF, 0x8003], 50, (S::ExecutionState, sleeping)),
        (&[0xDF05], 40, (S::Exception, svc)),
    ] {
        let mut program = vec![0xBF04];
        program.extend(code);
        program.extend([0x4600, B_SELF]);
        let regs = [(S::Z, 1), (S::R1, VALUE)];
        let mut core = core(&program, &regs);
        assert_eq!(first_block(&mut core), RunEnd::Sync, "{code:04x?}");
        let next = CODE + 2 + 2 * u32::try_from(code.len()).unwrap();
        assert_eq!(core.state.pc(), next, "{code:04x?}");
        assert_eq!(core.state[S::ItState], 0x08, "{code:04x?}");
        assert_eq!(core.state[slot], value, "{code:04x?}");
        assert_eq!(core.budget.now().get(), 30 + cycles, "{code:04x?}");
    }
}

/// A stop whose condition fails is a NOP of its class, no stop: `IT EQ` with Z clear, then `SVC #5`: the run goes on at
/// `B .`, the next block, a stop ending its block either way; IT 30, SVC 40.
#[test]
fn a_stop_whose_condition_fails_goes_on() {
    let mut core = core(&[0xBF08, 0xDF05, B_SELF], &[(S::Z, 0)]);
    assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
    assert_eq!(core.state[S::Exception], u32::from(Exception::None));
    assert_eq!((core.state.pc(), core.budget.now().get()), (CODE + 4, 70));
}

/// `WFE` with the event register set clears it and goes on running [DDI0553 rB.z §B2.1 p.63-64], still a stop.
#[test]
fn wfe_with_an_event_clears_it_and_runs() {
    for insn in [&[0xBF20][..], &[0xF3AF, 0x8002]] {
        let mut program = insn.to_vec();
        program.push(B_SELF);
        let mut core = core(&program, &[(S::Event, 1)]);
        assert_eq!(first_block(&mut core), RunEnd::Sync);
        assert_eq!(core.state[S::Event], 0);
        let running = u32::from(ExecutionState::Running);
        assert_eq!(core.state[S::ExecutionState], running);
    }
}

/// The hints and barriers that do nothing in a single-core model: `YIELD` [DDI0553 rB.z §C2.4.493 p.1440] and
/// `CSDB` [DDI0553 rB.z §C2.4.44 p.608], hints, 31; `DMB`, `DSB`, `ISB`, `SSBB`, `PSSBB` [DDI0553 rB.z §C2.4.58 p.632,
/// §C2.4.59 p.633, §C2.4.65 p.643, §C2.4.212 p.890, §C2.4.146 p.797], barriers, 50; the reserved hints of both
/// lengths [DDI0553 rB.z §C2.2.9.4 p.486, §C2.3.4.1 p.511], 31; NOP for comparison. Each changes no slot.
#[test]
fn the_hints_and_barriers_are_nops_of_their_class() {
    for (code, cycles) in [
        (&[0xBF10][..], 31),
        (&[0xF3AF, 0x8001], 31),
        (&[0xF3AF, 0x8014], 31),
        (&[0xF3BF, 0x8F5F], 50),
        (&[0xF3BF, 0x8F4F], 50),
        (&[0xF3BF, 0x8F6F], 50),
        (&[0xF3BF, 0x8F40], 50),
        (&[0xF3BF, 0x8F44], 50),
        (&[0xBF50], 31),
        (&[0xBFF0], 31),
        (&[0xF3AF, 0x8005], 31),
        (&[0xF3AF, 0x80E0], 31),
        (&[0xBF00], 31),
    ] {
        let mut program = code.to_vec();
        program.push(B_SELF);
        let mut core = core(&program, &[(S::Exclusive, 1)]);
        let before = core.state.clone();
        assert_eq!(first_block(&mut core), RunEnd::BudgetSpent, "{code:04x?}");
        let next = CODE + 2 * u32::try_from(code.len()).unwrap();
        assert_eq!(core.state.pc(), next, "{code:04x?}");
        assert_eq!(core.state.words(), before.words(), "{code:04x?}");
        assert_eq!(core.budget.now().get(), cycles + 120, "{code:04x?}");
    }
}

/// A coprocessor instruction raises NOCP at its address after the condition test, no coprocessor being present
/// [DDI0553 rB.z §C2.3.1 p.489]: `CDP p0, #0, c0, c0, c0` [DDI0553 rB.z §C2.4.32 p.589], `VADD.F32 s0, s0, s0` (CP10),
/// and `MCR p1, #0, r0, c0, c0, #0`; the exception's 40. In an IT block whose condition fails it is a NOP of that
/// class, its block ending at `B .`: IT 30, 40.
#[test]
fn a_coprocessor_instruction_raises_nocp() {
    for insn in [[0xEE00, 0x0000], [0xEE30, 0x0A00], [0xEE00, 0x0110]] {
        let mut core = core(&[insn[0], insn[1], B_SELF], &[]);
        assert_eq!(first_block(&mut core), RunEnd::Sync, "{insn:04x?}");
        assert_eq!(core.state[S::Exception], u32::from(Exception::NoCp));
        assert_eq!((core.state.pc(), core.budget.now().get()), (CODE, 40));
    }
    let mut core = core(&[0xBF08, 0xEE00, 0x0000, B_SELF], &[(S::Z, 0)]);
    assert_eq!(first_block(&mut core), RunEnd::BudgetSpent);
    assert_eq!(core.state[S::Exception], u32::from(Exception::None));
    assert_eq!((core.state.pc(), core.budget.now().get()), (CODE + 6, 70));
}
