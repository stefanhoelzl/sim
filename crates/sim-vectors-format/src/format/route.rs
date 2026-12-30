//! The route of an input's unmasked run on the board (specs/architecture/isa-vectors.md, "A run on the board"): a
//! BKPT its own, and a WFI its IT block doesn't skip the BKPT's, where it sleeps; to the debugger an open monitor, which the exception return
//! into the case clears, an access within 0x24 bytes under SP (0x6C in an FP case), where the step's frame lies, a case that sets `PRIMASK` or
//! `FAULTMASK` (MSR, CPSID), an MSR to MSP, PSP, `MSPLIM`, or `PSPLIM`, and a case with a limit other than 0, since the
//! `DebugMonitor` step's frame would be stacked against it; the `DebugMonitor` step the rest. The
//! encodings are told by their fixed bits alone, whatever their should-be bits hold [DDI0553 rB.z §C2.4.126 p.760,
//! §C2.4.43 p.606, §C2.4.491 p.1436].

use super::{Input, Insn};
use crate::{Mode, condition_passed, layout};

/// The mechanism of an input's unmasked run.
#[must_use]
pub fn route(input: &Input) -> Mode {
    if is_bkpt(input) || is_executed_wfi(input) {
        return Mode::Bkpt;
    }
    let limited = input.state.msplim != 0 || input.state.psplim != 0;
    if sets_a_mask_or_sp(input) || near_sp(input) || input.state.exclusive.is_some() || limited {
        Mode::Halting
    } else {
        Mode::Monitor
    }
}

/// Whether `input` may set `PRIMASK`, `FAULTMASK`, or a stack pointer or its limit: an MSR (register) to MSP, PSP,
/// `MSPLIM`, `PSPLIM`, `PRIMASK`, or `FAULTMASK`, or of their `_NS` forms, whatever its mask and its should-be bits
/// (`11110011100(0)` Rn, `10(0)0` mask `(0)(0)` `SYSm`), and a CPSID (`10110110011` im=1 `(0)(0)` I F).
fn sets_a_mask_or_sp(input: &Input) -> bool {
    match input.insn {
        Insn::Wide(hw1, hw2) => {
            hw1 & 0xFFE0 == 0xF380
                && hw2 & 0xD000 == 0x8000
                && matches!(hw2 & 0x7F, 0x08..=0x0B | 0x10 | 0x13)
        }
        Insn::Narrow(h) => h & 0xFFF0 == 0xB670,
    }
}

/// The bytes under SP that the frames of the launch and the collect take, with the word that aligns them: of an FP case
/// those of a frame with an FP context, 0x68 bytes.
#[must_use]
pub const fn frame_bytes(fp: bool) -> u32 {
    if fp { 0x6C } else { 0x24 }
}

/// Whether the access of `input` may reach the bytes under SP that a frame takes ([`frame_bytes`]), or at it.
///
/// SP its base, or a base register holding an address in the stack window. The collect's frame lies there, so its run
/// reads SP and those bytes (the careful path) on the debugger's step, and doesn't take the `DebugMonitor` step.
#[must_use]
pub fn near_sp(input: &Input) -> bool {
    let regs = &input.state.regs;
    let in_stack = |r: usize| (layout::STACK..layout::STACK_TOP).contains(&regs[r]);
    match input.insn {
        Insn::Wide(hw1, _) => {
            let (hw1, rn) = (u32::from(hw1), usize::from(hw1 & 0xF));
            let fp = input.state.fp.is_some() && matches!(hw1 >> 8, 0xEC | 0xED);
            (fp || matches!(hw1 >> 8, 0xE8 | 0xE9 | 0xF8 | 0xF9))
                && (rn == 13 || (rn != 15 && in_stack(rn)))
        }
        Insn::Narrow(h) => {
            let h = u32::from(h);
            let low = |s: u32| in_stack((h >> s & 7) as usize);
            h & 0xF000 == 0x9000
                || h & 0xFE00 == 0xB400
                || h & 0xFE00 == 0xBC00
                || (matches!(h & 0xF000, 0x5000 | 0x6000 | 0x7000 | 0x8000 | 0xC000) && low(3))
                || (h & 0xF000 == 0xC000 && low(8))
        }
    }
}

/// Whether `input` is a BKPT, which its IT block never skips [DDI0553 rB.z §C2.4.25 p.579].
#[must_use]
pub fn is_bkpt(input: &Input) -> bool {
    matches!(input.insn, Insn::Narrow(h) if h & 0xFF00 == 0xBE00)
}

/// Whether `input` is a WFI that executes: its IT block, if any, doesn't skip it. T2 whatever its should-be bits
/// (`111100111010(1)(1)(1)(1)` `10(0)0(0)000` `00000011`).
#[must_use]
pub fn is_executed_wfi(input: &Input) -> bool {
    let wfi = match input.insn {
        Insn::Narrow(h) => h == 0xBF30,
        Insn::Wide(hw1, hw2) => hw1 & 0xFFF0 == 0xF3A0 && hw2 & 0xD7FF == 0x8003,
    };
    wfi && condition_passed(input.state.xpsr)
}

#[cfg(test)]
mod tests;
