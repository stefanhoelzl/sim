//! Branches and miscellaneous control [DDI0553 rB.z §C2.3.4 p.510-513]. `w` is hw1:hw2.

use super::{bad, bit, field, low8, reg, sext, unless};
use crate::instr::{Hint, Instr, Special};
use crate::it::Cond;

pub(super) fn branch_misc(w: u32) -> Instr {
    match (bit(w, 14), bit(w, 12)) {
        (false, false) if field(w, 25, 23) != 0b111 => Instr::B {
            cond: Cond::new(field(w, 25, 22)),
            offset: sext(
                u32::from(bit(w, 26)) << 20
                    | u32::from(bit(w, 11)) << 19
                    | u32::from(bit(w, 13)) << 18
                    | field(w, 21, 16) << 12
                    | field(w, 10, 0) << 1,
                21,
            ),
        },
        (false, false) => misc(w),
        (false, true) => Instr::B {
            cond: Cond::AL,
            offset: long_offset(w),
        },
        // BLX (immediate) needs Arm state; the loop and branch-future space is Armv8.1-M.
        (true, false) => Instr::Undefined,
        (true, true) => Instr::Bl {
            offset: long_offset(w),
        },
    }
}

/// `S:I1:I2:imm10:imm11:'0'` with `I = NOT(J XOR S)` (B T4, BL).
fn long_offset(w: u32) -> i32 {
    let s = u32::from(bit(w, 26));
    let i1 = !(u32::from(bit(w, 13)) ^ s) & 1;
    let i2 = !(u32::from(bit(w, 11)) ^ s) & 1;
    sext(
        s << 24 | i1 << 23 | i2 << 22 | field(w, 25, 16) << 12 | field(w, 10, 0) << 1,
        25,
    )
}

/// MSR, MRS, the hints, miscellaneous system, exception generation (op1 = hw1\[9:6\] = 111x).
fn misc(w: u32) -> Instr {
    let rd = reg(w, 8);
    match (bit(w, 26), field(w, 22, 20)) {
        (false, 0b000 | 0b001) => msr(w),
        (false, 0b010) if field(w, 10, 8) == 0 => Instr::Hint(hint(field(w, 7, 0))),
        (false, 0b011) => system(field(w, 7, 4)),
        (false, 0b110 | 0b111) => match special(low8(w)) {
            Some(reg) if !bad(rd) => Instr::Mrs { rd, reg },
            _ => Instr::Undefined,
        },
        // UDF T2 (o1 = o2 = 1) and every other encoding of the space.
        _ => Instr::Undefined,
    }
}

/// MSR: mask 00, or a mask other than 10 with `SYSm` outside 0 to 3, is UNPREDICTABLE
/// [DDI0553 rB.z §C2.4.126 p.760].
fn msr(w: u32) -> Instr {
    let (rn, sysm, mask) = (reg(w, 16), low8(w), low8(field(w, 11, 10)));
    let mask_bad = mask == 0 || (mask != 0b10 && sysm > 3);
    match special(sysm) {
        Some(reg) => unless(bad(rn) || mask_bad, Instr::Msr { rn, reg, mask }),
        None => Instr::Undefined,
    }
}

/// The special register of `SYSm` [DDI0553 rB.z §C2.4.125 p.755-756]; `None` for the UNPREDICTABLE values, the
/// _NS registers without the Security Extension, and the PAC keys without PACBTI.
const fn special(sysm: u8) -> Option<Special> {
    Some(match sysm {
        0..=3 | 5..=7 => Special::Xpsr(sysm),
        8 => Special::Msp,
        9 => Special::Psp,
        10 => Special::Msplim,
        11 => Special::Psplim,
        16 => Special::Primask,
        17 => Special::Basepri,
        18 => Special::BasepriMax,
        19 => Special::Faultmask,
        20 => Special::Control,
        _ => return None,
    })
}

/// The 32-bit hints [DDI0553 rB.z §C2.3.4.1 p.511]; the reserved ones behave as NOP with the Main Extension.
const fn hint(op: u32) -> Hint {
    match op {
        2 => Hint::Wfe,
        3 => Hint::Wfi,
        4 => Hint::Sev,
        _ => Hint::Nop,
    }
}

/// Miscellaneous system [DDI0553 rB.z §C2.3.4.2 p.512]: CLREX, DSB (SSBB, PSSBB), DMB, ISB.
const fn system(opc: u32) -> Instr {
    match opc {
        0b0010 => Instr::Clrex,
        0b0100..=0b0110 => Instr::Barrier,
        _ => Instr::Undefined,
    }
}
