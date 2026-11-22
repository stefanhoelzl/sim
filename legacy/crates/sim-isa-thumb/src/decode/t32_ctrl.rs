//! Branches and miscellaneous control (DDI0553 rB.z §C2.3.4 p.510-513). `w` = hw1:hw2.

use super::{bad, bit, field, low8, reg, sext, unless};
use crate::instr::{Barrier, Hint, Instr};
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
            cond: None,
            offset: long_offset(w),
        },
        // BLX (immediate) needs Arm state; the loop/branch-future space is Armv8.1-M.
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

/// `MSR`, `MRS`, hints, miscellaneous system, exception generation (op1 = hw1\[9:6\] = 111x).
fn misc(w: u32) -> Instr {
    let (rn, rd, sysm) = (reg(w, 16), reg(w, 8), low8(w));
    match (bit(w, 26), field(w, 22, 20)) {
        (false, 0b000 | 0b001) => unless(
            bad(rn) || field(w, 11, 10) == 0,
            Instr::Msr {
                rn,
                sysm,
                mask: low8(field(w, 11, 10)),
            },
        ),
        (false, 0b010) if field(w, 10, 8) == 0 => Instr::Hint(hint(field(w, 7, 0))),
        (false, 0b011) => system(field(w, 7, 4)),
        (false, 0b110 | 0b111) => unless(bad(rd), Instr::Mrs { rd, sysm }),
        // UDF T2 (o1 = o2 = 1) and every other encoding of this space.
        _ => Instr::Undefined,
    }
}

/// The 32-bit hints (C2.3.4.1); reserved hints behave as NOP with the Main Extension.
const fn hint(op: u32) -> Hint {
    match op {
        2 => Hint::Wfe,
        3 => Hint::Wfi,
        4 => Hint::Sev,
        _ => Hint::Nop,
    }
}

/// Miscellaneous system (C2.3.4.2).
const fn system(opc: u32) -> Instr {
    match opc {
        0b0010 => Instr::Clrex,
        0b0100 | 0b0101 => Instr::Barrier(Barrier::Data),
        0b0110 => Instr::Barrier(Barrier::Instruction),
        _ => Instr::Undefined,
    }
}
