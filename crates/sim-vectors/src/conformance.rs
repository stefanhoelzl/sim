//! The cases every instruction oracle must reproduce: the adapters' own test, against the real oracles.
//!
//! Worked out by hand from DDI0553 rB.z, they check the adapter, not the instructions: flags, a memory write and its
//! zeroing before the next step, the monitor, ITSTATE, each special register set by the prelude and read back, the
//! process stack, a dropped privilege and its return before the next step, the event register the prelude sets, faults
//! followed by a normal step, and an interworking branch to an even address. The encodings were checked with the pinned `arm-none-eabi-as`.

use crate::format::{Block, Exception, Exclusive, Final, Insn, Outcome, SPSEL, State, XPSR_T};
use crate::oracle::{Oracle, layout};

/// One case.
#[derive(Clone, Debug)]
pub struct Case {
    /// What it checks.
    pub name: &'static str,
    /// The state before.
    pub initial: State,
    /// The instruction.
    pub insn: Insn,
    /// The outcome it must have.
    pub expect: Outcome,
}

const PC: u32 = layout::CODE + 0x1000;
const MSP: u32 = layout::STACK_TOP - 0x100;
const PSP: u32 = layout::STACK_TOP - 0x400;
const DATA: u32 = layout::DATA + 0x100;
const EXCL: u32 = layout::DATA + 0x200;
/// The first word after the code window, which no oracle maps.
const UNMAPPED: u32 = layout::CODE + layout::CODE_SIZE;
/// APSR.N, APSR.Z, APSR.V.
const N: u32 = 1 << 31;
const Z: u32 = 1 << 30;
const V: u32 = 1 << 28;

/// A privileged state on the main stack with the registers `regs` set, the rest 0.
fn state(regs: &[(usize, u32)], mem: Vec<Block>, exclusive: Option<Exclusive>) -> State {
    let mut r = [0; 16];
    r[13] = MSP;
    r[15] = PC;
    for &(i, v) in regs {
        r[i] = v;
    }
    State {
        regs: r,
        xpsr: XPSR_T,
        msp: MSP,
        psp: PSP,
        primask: 0,
        faultmask: 0,
        basepri: 0,
        control: 0,
        mem,
        exclusive,
    }
}

/// The completion of a 16-bit instruction from `initial` that changes the registers `changes` and writes `writes`,
/// with `xpsr` after it and its special registers as before.
fn done(initial: &State, changes: &[(usize, u32)], xpsr: u32, writes: Vec<Block>) -> Outcome {
    Outcome::Final(Box::new(fin(initial, changes, xpsr, writes)))
}

/// The final state of [`done`].
fn fin(initial: &State, changes: &[(usize, u32)], xpsr: u32, writes: Vec<Block>) -> Final {
    let mut regs = initial.regs;
    regs[15] += 2;
    for &(i, v) in changes {
        regs[i] = v;
    }
    Final {
        regs,
        xpsr,
        msp: initial.msp,
        psp: initial.psp,
        primask: initial.primask,
        faultmask: initial.faultmask,
        basepri: initial.basepri,
        control: initial.control,
        writes,
    }
}

/// The completion with the final state `fin` as `f` changes it.
fn with(mut fin: Final, f: impl FnOnce(&mut Final)) -> Outcome {
    f(&mut fin);
    Outcome::Final(Box::new(fin))
}

fn word(addr: u32, data: &[u8]) -> Vec<Block> {
    vec![Block {
        addr,
        data: data.to_vec(),
    }]
}

fn case(
    name: &'static str,
    initial: State,
    insn: Insn,
    expect: impl FnOnce(&State) -> Outcome,
) -> Case {
    let expect = expect(&initial);
    Case {
        name,
        initial,
        insn,
        expect,
    }
}

/// The cases, in the order they run: the zeroing case and the privilege's return need their predecessors.
#[must_use]
pub fn cases() -> Vec<Case> {
    let mut all = memory_cases();
    all.extend(special_cases());
    all.extend(control_cases());
    all.extend(event_cases());
    all.extend(fault_cases());
    all
}

/// The event register the prelude's SEV sets [DDI0553 rB.z §C2.4.179, `SendEvent()`].
fn event_cases() -> Vec<Case> {
    vec![
        // WFE with the event register set clears it and completes [DDI0553 rB.z §B2.1.1, RHDXV; §C2.4.490].
        case(
            "WFE completes after the prelude's SEV",
            state(&[], vec![], None),
            Insn::Narrow(0xBF20),
            |i| done(i, &[], XPSR_T, vec![]),
        ),
    ]
}

/// Flags, a memory write, its zeroing, the monitor, and ITSTATE.
fn memory_cases() -> Vec<Case> {
    let strex = Insn::Wide(0xE842, 0x1000);
    let mut it = state(&[(0, 5)], vec![], None);
    it.xpsr = Z | XPSR_T | 0b10 << 10; // ITSTATE 0000_1000: EQ, the block's last instruction
    vec![
        // ADDS r0, r1, r2 [DDI0553 rB.z §C2.4.7]: 0x7FFFFFFF + 1 sets N and V.
        case(
            "ADDS sets N and V",
            state(&[(1, 0x7FFF_FFFF), (2, 1)], vec![], None),
            Insn::Narrow(0x1888),
            |i| done(i, &[(0, 0x8000_0000)], N | V | XPSR_T, vec![]),
        ),
        // STR r1, [r2].
        case(
            "STR writes a word",
            state(&[(1, 0xAABB_CCDD), (2, DATA)], word(DATA, &[0x11; 4]), None),
            Insn::Narrow(0x6011),
            |i| done(i, &[], XPSR_T, word(DATA, &[0xDD, 0xCC, 0xBB, 0xAA])),
        ),
        // LDR r0, [r2]: the word the previous case wrote is zero again.
        case(
            "LDR reads zeroed memory",
            state(&[(0, 9), (2, DATA)], vec![], None),
            Insn::Narrow(0x6810),
            |i| done(i, &[(0, 0)], XPSR_T, vec![]),
        ),
        // STREX r0, r1, [r2] [DDI0553 rB.z §C2.4.230]: with the monitor set it stores and gives 0.
        case(
            "STREX stores with the monitor set",
            state(
                &[(0, 0xFF), (1, 0x1234_5678), (2, EXCL)],
                word(EXCL, &[0; 4]),
                Some(Exclusive {
                    addr: EXCL,
                    size: 4,
                }),
            ),
            strex,
            |i| {
                with(
                    fin(i, &[(0, 0)], XPSR_T, word(EXCL, &[0x78, 0x56, 0x34, 0x12])),
                    |f| f.regs[15] = PC + 4,
                )
            },
        ),
        case(
            "STREX fails with the monitor open",
            state(&[(0, 0xFF), (1, 1), (2, EXCL)], word(EXCL, &[0; 4]), None),
            strex,
            |i| with(fin(i, &[(0, 1)], XPSR_T, vec![]), |f| f.regs[15] = PC + 4),
        ),
        // ADD r0, #1 as the last instruction of an IT EQ block, Z set: it adds without flags and ends the block.
        case(
            "ITSTATE is set and advances",
            it,
            Insn::Narrow(0x3001),
            |i| done(i, &[(0, 6)], Z | XPSR_T, vec![]),
        ),
    ]
}

/// Each special register set by the prelude, read by MRS [DDI0553 rB.z §C2.4.125].
fn special_cases() -> Vec<Case> {
    let mrs = |sysm: u16| Insn::Wide(0xF3EF, 0x8000 | sysm);
    let mut primask = state(&[], vec![], None);
    primask.primask = 1;
    let mut basepri = state(&[], vec![], None);
    basepri.basepri = 0x40;
    let mut faultmask = state(&[], vec![], None);
    faultmask.faultmask = 1;
    let mut control = state(&[], vec![], None);
    control.control = SPSEL | 1;
    control.regs[13] = PSP;
    let at = |fin: Final| with(fin, |f| f.regs[15] = PC + 4);
    vec![
        case("MRS reads PRIMASK", primask, mrs(0x10), |i| {
            at(fin(i, &[(0, 1)], XPSR_T, vec![]))
        }),
        case("MRS reads BASEPRI", basepri, mrs(0x11), |i| {
            at(fin(i, &[(0, 0x40)], XPSR_T, vec![]))
        }),
        case("MRS reads FAULTMASK", faultmask, mrs(0x13), |i| {
            at(fin(i, &[(0, 1)], XPSR_T, vec![]))
        }),
        case("MRS reads CONTROL", control, mrs(0x14), |i| {
            at(fin(i, &[(0, 3)], XPSR_T, vec![]))
        }),
        case("MRS reads MSP", state(&[], vec![], None), mrs(0x08), |i| {
            at(fin(i, &[(0, MSP)], XPSR_T, vec![]))
        }),
    ]
}

/// The process stack and the privilege.
fn control_cases() -> Vec<Case> {
    let msr_primask = Insn::Wide(0xF380, 0x8810);
    let mut process = state(&[(0, 0xCAFE_F00D)], word(PSP - 4, &[0; 4]), None);
    process.control = SPSEL;
    process.regs[13] = PSP;
    let mut unprivileged = state(&[(0, 1)], vec![], None);
    unprivileged.control = 1;
    vec![
        // PUSH {r0} on the process stack [DDI0553 rB.z §C2.4.223].
        case(
            "PUSH uses the process stack",
            process,
            Insn::Narrow(0xB401),
            |i| {
                with(
                    fin(
                        i,
                        &[(13, PSP - 4)],
                        XPSR_T,
                        word(PSP - 4, &[0x0D, 0xF0, 0xFE, 0xCA]),
                    ),
                    |f| f.psp = PSP - 4,
                )
            },
        ),
        // CPSID i [DDI0553 rB.z §C2.4.43].
        case(
            "CPSID sets PRIMASK",
            state(&[], vec![], None),
            Insn::Narrow(0xB672),
            |i| with(fin(i, &[], XPSR_T, vec![]), |f| f.primask = 1),
        ),
        // MSR PRIMASK, r0 unprivileged is ignored [DDI0553 rB.z §C2.4.126].
        case(
            "MSR is ignored unprivileged",
            unprivileged,
            msr_primask,
            |i| with(fin(i, &[], XPSR_T, vec![]), |f| f.regs[15] = PC + 4),
        ),
        case(
            "the next step is privileged again",
            state(&[(0, 1)], vec![], None),
            msr_primask,
            |i| {
                with(fin(i, &[], XPSR_T, vec![]), |f| {
                    f.regs[15] = PC + 4;
                    f.primask = 1;
                })
            },
        ),
    ]
}

/// Faults, each followed by a normal step, and an interworking branch.
fn fault_cases() -> Vec<Case> {
    vec![
        case(
            "UDF raises UNDEFINSTR",
            state(&[], vec![], None),
            Insn::Narrow(0xDE00),
            |_| Outcome::Exception(Exception::UndefInstr),
        ),
        case(
            "SVC raises SVCall",
            state(&[], vec![], None),
            Insn::Narrow(0xDF00),
            |_| Outcome::Exception(Exception::Svc),
        ),
        // LDR r0, [r1] from an address with no memory: a precise BusFault on a data access [DDI0553 rB.z §B3.12,
        // IKJPM]. Nothing is mapped right after the code window: the AN521's SRAM ends there (qemu-11.1.2
        // hw/arm/armsse.c:534-542), and Unicorn maps the windows alone.
        case(
            "LDR from unmapped memory raises BusFault",
            state(&[(1, UNMAPPED)], vec![], None),
            Insn::Narrow(0x6808),
            |_| Outcome::Exception(Exception::BusFault),
        ),
        // LDR r0, [r1] from the word after the stack window: the same BusFault. The STM32U585's SRAM4 ends there,
        // Unicorn maps nothing there, and QEMU's SSRAM1 faults there: its memory protection controller passes only
        // the windows and answers a blocked access with a bus error (hw/misc/tz-mpc.c:385).
        case(
            "LDR past the stack window raises BusFault",
            state(&[(1, layout::STACK_TOP)], vec![], None),
            Insn::Narrow(0x6808),
            |_| Outcome::Exception(Exception::BusFault),
        ),
        // BX r1 to an even address clears EPSR.T [DDI0553 rB.z §C2.4.29, BXWritePC].
        case(
            "BX to an even address clears T",
            state(&[(1, PC + 0x100)], vec![], None),
            Insn::Narrow(0x4708),
            |i| done(i, &[(15, PC + 0x100)], 0, vec![]),
        ),
    ]
}

/// The names of the cases `oracle` gets wrong, each with what it gave.
#[must_use]
pub fn failures(oracle: &mut dyn Oracle) -> Vec<String> {
    cases()
        .into_iter()
        .filter_map(|case| match oracle.step(&case.initial, case.insn) {
            Ok(got) if got == case.expect => None,
            got => Some(format!("{}: {got:?}", case.name)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toy::Toy;

    #[test]
    fn an_oracle_that_gets_a_case_wrong_is_named_with_what_it_gave() {
        // The toy completes every instruction with its registers unchanged: ADDS sets no flag there.
        let failures = failures(&mut Toy::new("toy"));
        assert!(failures[0].starts_with("ADDS sets N and V: Ok(Final("));
        assert!(
            failures
                .iter()
                .any(|f| f.starts_with("UDF raises UNDEFINSTR"))
        );
    }

    #[test]
    fn an_oracle_that_raises_on_every_case_fails_those_of_every_group() {
        let mut toy = Toy::new("toy");
        toy.raises = Some(Exception::Other("x".into()));
        let failures = failures(&mut toy);
        for case in [
            "ADDS sets N and V",
            "MRS reads FAULTMASK",
            "PUSH uses the process stack",
            "WFE completes after the prelude's SEV",
            "SVC raises SVCall",
        ] {
            assert!(failures.iter().any(|f| f.starts_with(case)), "{case}");
        }
    }
}
