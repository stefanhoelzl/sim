//! MRS, MSR, CPS, the hints, IT, and the instructions that raise an exception or halt (armv8m-isa.md, "System
//! instructions" and "Halting, waiting, exceptions").

use sim::ir::Value;

use super::ops::Ops;
use super::{B, End, privileged, slot};
use crate::instr::{Hint, Reg, Special};
use crate::slots::{Armv8mSlot as S, Exception, ExecutionState};

/// 1 if the process stack is the active one: Thread mode with CONTROL.SPSEL 1 [DDI0553 rB.z §B3.8 p.78].
fn process_active<'t>(ir: &mut B<'_, 't>) -> Value<'t> {
    let ipsr = ir.get(S::Ipsr);
    let thread = ir.eqi(ipsr, 0);
    let control = ir.get(S::Control);
    let spsel = ir.bit(control, 1);
    ir.and(thread, spsel)
}

/// `value` if privileged, else 0.
fn if_privileged<'t>(ir: &mut B<'_, 't>, value: Value<'t>) -> Value<'t> {
    let privileged = privileged(ir);
    let zero = ir.k(0);
    ir.select(privileged, value, zero)
}

/// The APSR as MRS reads it: N, Z, C, V, Q in bits 31:27, GE in bits 19:16.
fn apsr<'t>(ir: &mut B<'_, 't>) -> Value<'t> {
    let mut value = ir.get(S::Ge);
    value = ir.shli(value, 16);
    for (flag, bit) in [(S::N, 31), (S::Z, 30), (S::C, 29), (S::V, 28), (S::Q, 27)] {
        let f = ir.get(flag);
        let f = ir.shli(f, bit);
        value = ir.or(value, f);
    }
    value
}

/// MRS [DDI0553 rB.z §C2.4.125 p.756-757]: EPSR reads as 0; IPSR, the stack pointers, the limits, and the masks
/// only privileged; CONTROL bits 1:0 at any privilege.
pub(super) fn mrs<'t>(ir: &mut B<'_, 't>, rd: Reg, reg: Special) -> End<'t> {
    let value = match reg {
        Special::Xpsr(sysm) => {
            let ipsr = if sysm & 1 == 1 {
                let ipsr = ir.get(S::Ipsr);
                if_privileged(ir, ipsr)
            } else {
                ir.k(0)
            };
            if sysm & 4 == 0 {
                let apsr = apsr(ir);
                ir.or(apsr, ipsr)
            } else {
                ipsr
            }
        }
        Special::Control => {
            let control = ir.get(S::Control);
            ir.andi(control, 3)
        }
        _ => {
            let value = privileged_register(ir, reg);
            if_privileged(ir, value)
        }
    };
    ir.set(slot(rd), value);
    End::Next
}

/// The value of a special register that only privileged code reads.
fn privileged_register<'t>(ir: &mut B<'_, 't>, reg: Special) -> Value<'t> {
    match reg {
        Special::Msp | Special::Psp => {
            let process = process_active(ir);
            let (sp, other) = (ir.get(S::Sp), ir.get(S::OtherSp));
            if reg == Special::Msp {
                ir.select(process, other, sp)
            } else {
                ir.select(process, sp, other)
            }
        }
        Special::Msplim => ir.get(S::Msplim),
        Special::Psplim => ir.get(S::Psplim),
        Special::Primask => ir.get(S::Primask),
        Special::Faultmask => ir.get(S::Faultmask),
        _ => ir.get(S::Basepri),
    }
}

/// Writes `value` into `slot` if `cond`, else leaves it.
fn set_if<'t>(ir: &mut B<'_, 't>, cond: Value<'t>, slot: S, value: Value<'t>) {
    let old = ir.get(slot);
    let new = ir.select(cond, value, old);
    ir.set(slot, new);
}

/// 1 if the execution priority is above -1. Until the exception model gives the real execution priority, it is
/// taken from IPSR: NMI (-2) and `HardFault` (-1) [DDI0553 rB.z §B3.9 p.80] run at a negative priority.
fn priority_not_negative<'t>(ir: &mut B<'_, 't>) -> Value<'t> {
    let ipsr = ir.get(S::Ipsr);
    let nmi = ir.eqi(ipsr, 2);
    let hard_fault = ir.eqi(ipsr, 3);
    let negative = ir.or(nmi, hard_fault);
    ir.not1(negative)
}

/// MSR [DDI0553 rB.z §C2.4.126 p.761-764]. A write of PRIMASK, BASEPRI, or FAULTMASK can unmask an interrupt, so
/// it ends in a sync. So does `BASEPRI_MAX`: it compares the written byte but keeps only the implemented
/// bits, so a byte below them unmasks.
pub(super) fn msr<'t>(
    ir: &mut B<'_, 't>,
    rn: Reg,
    reg: Special,
    mask: u8,
    basepri_mask: u32,
) -> End<'t> {
    let value = ir.get(slot(rn));
    match reg {
        Special::Xpsr(sysm) => {
            if sysm & 4 == 0 {
                write_apsr(ir, value, mask);
            }
            End::Next
        }
        Special::Msp | Special::Psp => {
            write_stack_pointer(ir, value, reg == Special::Psp);
            End::Next
        }
        Special::Control => {
            write_control(ir, value);
            End::Next
        }
        Special::BasepriMax => {
            write_basepri_max(ir, value, basepri_mask);
            End::Sync
        }
        _ => {
            write_privileged(ir, reg, value, basepri_mask);
            if matches!(reg, Special::Msplim | Special::Psplim) {
                End::Next
            } else {
                End::Sync
            }
        }
    }
}

/// MSR of the APSR: mask bit 1 writes N, Z, C, V, Q; bit 0 GE [DDI0553 rB.z §C2.4.126 p.762 lines 10-19].
fn write_apsr<'t>(ir: &mut B<'_, 't>, value: Value<'t>, mask: u8) {
    if mask & 1 == 1 {
        let ge = ir.field(value, 16, 4, false);
        ir.set(S::Ge, ge);
    }
    if mask & 2 == 2 {
        for (flag, bit) in [(S::N, 31), (S::Z, 30), (S::C, 29), (S::V, 28), (S::Q, 27)] {
            let f = ir.bit(value, bit);
            ir.set(flag, f);
        }
    }
}

/// MSR of MSP or PSP: `R[n][31:2]:'00'`, privileged only, into `Sp` if it is the active stack, else `OtherSp`.
fn write_stack_pointer<'t>(ir: &mut B<'_, 't>, value: Value<'t>, process: bool) {
    let value = ir.andi(value, !3);
    let privileged = privileged(ir);
    let process_active = process_active(ir);
    let active = if process {
        process_active
    } else {
        ir.not1(process_active)
    };
    let to_sp = ir.and(privileged, active);
    let inactive = ir.not1(active);
    let to_other = ir.and(privileged, inactive);
    set_if(ir, to_sp, S::Sp, value);
    set_if(ir, to_other, S::OtherSp, value);
}

/// MSR of CONTROL: privileged, nPRIV and SPSEL; a change of SPSEL in Thread mode swaps the stack pointers. The
/// write takes effect at once, a permitted outcome before the ISB the architecture asks for
/// [DDI0553 rB.z §B3.4 p.73].
fn write_control<'t>(ir: &mut B<'_, 't>, value: Value<'t>) {
    let privileged = privileged(ir);
    let new = ir.andi(value, 3);
    let old = ir.get(S::Control);
    let changed = ir.xor(old, new);
    let spsel_changed = ir.bit(changed, 1);
    let ipsr = ir.get(S::Ipsr);
    let thread = ir.eqi(ipsr, 0);
    let swap = ir.and(privileged, thread);
    let swap = ir.and(swap, spsel_changed);
    let (sp, other) = (ir.get(S::Sp), ir.get(S::OtherSp));
    let new_sp = ir.select(swap, other, sp);
    let new_other = ir.select(swap, sp, other);
    ir.set(S::Sp, new_sp);
    ir.set(S::OtherSp, new_other);
    set_if(ir, privileged, S::Control, new);
}

/// MSR of `BASEPRI_MAX`: a nonzero value of a higher priority than BASEPRI's, or any nonzero value when BASEPRI is
/// 0 [DDI0553 rB.z §C2.4.126 p.763 lines 92-97].
fn write_basepri_max<'t>(ir: &mut B<'_, 't>, value: Value<'t>, basepri_mask: u32) {
    let value = ir.andi(value, 0xFF);
    let old = ir.get(S::Basepri);
    let higher = ir.ltu(value, old);
    let unset = ir.eqi(old, 0);
    let raises = ir.or(higher, unset);
    let zero = ir.eqi(value, 0);
    let nonzero = ir.not1(zero);
    let privileged = privileged(ir);
    let write = ir.and(raises, nonzero);
    let write = ir.and(write, privileged);
    let kept = ir.andi(value, basepri_mask);
    set_if(ir, write, S::Basepri, kept);
}

/// MSR of the limits and the masks, privileged only.
fn write_privileged<'t>(ir: &mut B<'_, 't>, reg: Special, value: Value<'t>, basepri_mask: u32) {
    let privileged = privileged(ir);
    let (slot, new, cond) = match reg {
        Special::Msplim => (S::Msplim, ir.andi(value, !7), privileged),
        Special::Psplim => (S::Psplim, ir.andi(value, !7), privileged),
        Special::Primask => (S::Primask, ir.andi(value, 1), privileged),
        Special::Faultmask => {
            // Set only above priority -1; a clear always [DDI0553 rB.z §C2.4.126 p.763 lines 100-104].
            let bit = ir.andi(value, 1);
            let clear = ir.eqi(bit, 0);
            let above = priority_not_negative(ir);
            let allowed = ir.or(clear, above);
            (S::Faultmask, bit, ir.and(privileged, allowed))
        }
        _ => (S::Basepri, ir.andi(value, basepri_mask), privileged),
    };
    set_if(ir, cond, slot, new);
}

/// CPSIE, CPSID [DDI0553 rB.z §C2.4.43 p.607]: privileged only; CPSID f only above priority -1. CPSIE can unmask an
/// interrupt: it ends in a sync.
pub(super) fn cps<'t>(
    ir: &mut B<'_, 't>,
    disable: bool,
    primask: bool,
    faultmask: bool,
) -> End<'t> {
    let privileged = privileged(ir);
    let value = ir.k(u32::from(disable));
    if primask {
        set_if(ir, privileged, S::Primask, value);
    }
    if faultmask {
        let cond = if disable {
            let above = priority_not_negative(ir);
            ir.and(privileged, above)
        } else {
            privileged
        };
        set_if(ir, cond, S::Faultmask, value);
    }
    if disable { End::Next } else { End::Sync }
}

fn set_const(ir: &mut B<'_, '_>, slot: S, value: u32) {
    let value = ir.k(value);
    ir.set(slot, value);
}

/// The hints: WFI sleeps; WFE sleeps with the event register clear, else clears it [DDI0553 rB.z §B2.1 p.63-64];
/// SEV sets it. Each of them ends in a sync at the next instruction.
pub(super) fn hint<'t>(ir: &mut B<'_, 't>, hint: Hint) -> End<'t> {
    match hint {
        Hint::Nop => return End::Next,
        Hint::Sev => set_const(ir, S::Event, 1),
        Hint::Wfi => set_const(ir, S::ExecutionState, ExecutionState::Sleeping.into()),
        Hint::Wfe => {
            let event = ir.get(S::Event);
            let clear = ir.eqi(event, 0);
            let sleeping = ir.k(ExecutionState::Sleeping.into());
            let running = ir.k(ExecutionState::Running.into());
            let state = ir.select(clear, sleeping, running);
            ir.set(S::ExecutionState, state);
            set_const(ir, S::Event, 0);
        }
    }
    End::Sync
}

/// IT: ITSTATE is firstcond:mask [DDI0553 rB.z §C2.4.66 p.645].
pub(super) fn it<'t>(ir: &mut B<'_, 't>, state: u8) -> End<'t> {
    set_const(ir, S::ItState, state.into());
    End::Next
}

/// SVC: the exception at the next instruction, ITSTATE advanced [DDI0553 rB.z §C1.3.7 p.465].
pub(super) fn svc<'t>(ir: &mut B<'_, 't>) -> End<'t> {
    set_const(ir, S::Exception, Exception::Svc.into());
    End::Sync
}

/// BKPT, unconditional, at its own address [DDI0553 rB.z §B3.18 p.105]: with halting debug enabled it halts
/// [DDI0553 rB.z §B13.4.4 p.334]; without, it can neither halt nor raise `DebugMonitor` (no SCS, `DEMCR.MON_EN` 0 from
/// reset) and escalates to `HardFault`, DEBUGEVT [DDI0553 rB.z §B13.4.1 p.322 RDVCR].
pub(super) fn bkpt<'t>(ir: &mut B<'_, 't>) -> End<'t> {
    let enabled = ir.get(S::HaltingDebug);
    let halts = ir.andi(enabled, 1);
    let halted = ir.k(ExecutionState::Halted.into());
    set_if(ir, halts, S::ExecutionState, halted);
    let escalates = ir.not1(halts);
    let debug_event = ir.k(Exception::DebugEvent.into());
    set_if(ir, escalates, S::Exception, debug_event);
    End::Raise
}

/// An exception the instruction raises at its own address: UNDEFINSTR, NOCP, INVSTATE.
pub(super) fn raise<'t>(ir: &mut B<'_, 't>, exception: Exception) -> End<'t> {
    set_const(ir, S::Exception, exception.into());
    End::Raise
}
