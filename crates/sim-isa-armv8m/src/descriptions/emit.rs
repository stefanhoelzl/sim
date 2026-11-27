//! The x86 sequences the emitters share: when an instance sets the flags, an addition, and the shifts of a register
//! (`Shift` and `Shift_C` [DDI0553 rB.z §E2.1.377 p.2073, §E2.1.378 p.2073]). An instruction that writes no Arm flag
//! uses forms that leave the host flags alone (`lea`, `mov`, and BMI2's `shlx`, `shrx`, `sarx`, `rorx`, `pext`).

use sim::desc::{Reg, RegNotPc, x86};

use super::{SRType, SetFlags};
use crate::translate::{Carry, Emitter, FlagKind, Flags, Rd, Writes};

/// Whether an instance of `setflags` sets the flags at the emitter's instruction.
pub(crate) const fn applies(x: &Emitter, setflags: SetFlags) -> bool {
    match setflags {
        SetFlags::Never => false,
        SetFlags::Always => true,
        SetFlags::OutsideItBlock => !x.in_it_block(),
    }
}

/// Whether an instance of `setflags` writes flags here that a later instruction reads: else it writes none.
pub(crate) fn sets_flags(x: &Emitter, setflags: SetFlags) -> bool {
    applies(x, setflags) && x.flags_read() != Flags::NONE
}

/// The effects' write of `flags` by an instance of `setflags`.
pub(crate) const fn writes(flags: Flags, setflags: SetFlags) -> (Flags, Writes) {
    match setflags {
        SetFlags::Never => (Flags::NONE, Writes::Never),
        SetFlags::Always => (flags, Writes::Always),
        SetFlags::OutsideItBlock => (flags, Writes::OutsideItBlock),
    }
}

/// The flags a shift reads: C for RRX.
pub(crate) fn rrx_reads(t: SRType) -> Flags {
    if t == SRType::Rrx {
        Flags::C
    } else {
        Flags::NONE
    }
}

/// A shift amount as an 8-bit immediate.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a shift amount is at most 32"
)]
pub(crate) const fn imm8(amount: u32) -> i8 {
    amount as i8
}

/// The second operand of an addition.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Operand {
    /// A constant.
    Imm(u32),
    /// A register.
    Reg(Rd),
}

/// `dest = first + operand`, the flags of the addition written if `flags`.
pub(crate) fn add(x: &mut Emitter, dest: RegNotPc, first: Rd, operand: Operand, flags: bool) {
    let sum = x.target(dest);
    let (to, from) = (sum.id(), first.id());
    if !flags {
        match operand {
            Operand::Imm(imm) => x86!(x; lea Rd(to), [Rq(from) + imm.cast_signed()]),
            Operand::Reg(other) => x86!(x; lea Rd(to), [Rq(from) + Rq(other.id())]),
        }
        return x.write(dest, sum);
    }
    // An addend already in the sum's register stays there: the addition commutes.
    let (start, operand) = match operand {
        Operand::Reg(other) if other == sum => (other, Operand::Reg(first)),
        _ => (first, operand),
    };
    if start != sum {
        x86!(x; mov Rd(to), Rd(start.id()));
    }
    match operand {
        Operand::Imm(imm) => {
            x.set_flags(FlagKind::Add, |f| x86!(f; add Rd(to), imm.cast_signed()));
        }
        Operand::Reg(other) => {
            x.set_flags(FlagKind::Add, |f| x86!(f; add Rd(to), Rd(other.id())));
        }
    }
    x.write(dest, sum);
}

/// `Shift(R[source], kind, amount, APSR.C)`: the register itself for LSL 0, else a scratch register; the flags
/// untouched.
pub(crate) fn shifted(x: &mut Emitter, source: Reg, kind: SRType, amount: u32) -> Rd {
    let value = x.reg(source);
    let shifted = match (kind, amount) {
        (SRType::Lsl, 0) => return value,
        (SRType::Rrx, _) => rrx(x, value),
        (SRType::Ror, _) => {
            let out = x.scratch();
            x86!(x; rorx Rd(out.id()), Rd(value.id()), imm8(amount));
            out
        }
        (SRType::Lsr, 32) => {
            let out = x.scratch();
            x86!(x; mov Rd(out.id()), 0);
            out
        }
        (SRType::Lsl | SRType::Lsr | SRType::Asr, _) => {
            let out = x.scratch();
            let (to, from) = (out.id(), value.id());
            // The count register is the result's: shlx, shrx, and sarx read it first.
            x86!(x; mov Rd(to), amount.min(31).cast_signed());
            match kind {
                SRType::Lsl => x86!(x; shlx Rd(to), Rd(from), Rd(to)),
                SRType::Lsr => x86!(x; shrx Rd(to), Rd(from), Rd(to)),
                _ => x86!(x; sarx Rd(to), Rd(from), Rd(to)),
            }
            out
        }
    };
    x.free(value);
    shifted
}

/// `RRX(value, APSR.C)`: C into bit 31, `value` shifted right by 1.
fn rrx(x: &mut Emitter, value: Rd) -> Rd {
    let carry = x.carry();
    let out = x.scratch();
    let (to, high) = (out.id(), carry.id());
    x86!(x
        ; rorx Rd(high), Rd(high), 1
        ; mov Rd(to), 1
        ; shrx Rd(to), Rd(value.id()), Rd(to)
        ; lea Rd(to), [Rq(to) + Rq(high)]
    );
    x.free(carry);
    out
}

/// `Shift_C(R[source], kind, amount, APSR.C)` into a scratch register, N, Z, and the carry written as a logic
/// instruction's.
pub(crate) fn shifted_flags(x: &mut Emitter, source: Reg, kind: SRType, amount: u32) -> Rd {
    if kind == SRType::Rrx {
        return rrx_flags(x, source);
    }
    let value = x.reg(source);
    let out = x.scratch();
    let to = out.id();
    if kind == SRType::Ror {
        x86!(x; rorx Rd(to), Rd(value.id()), imm8(amount));
        // C is bit 31 of the result, which `test` leaves in SF.
        let logic = FlagKind::Logic {
            carry: Carry::FromHost,
        };
        x.set_flags(
            logic,
            |f| x86!(f ; test Rd(to), Rd(to) ; jns >done ; stc ; done:),
        );
    } else {
        x86!(x; mov Rd(to), Rd(value.id()));
        shift_flags(x, out, kind, amount);
    }
    x.free(value);
    out
}

/// The flag setter of an LSL, LSR, or ASR of `value` by `amount`; LSL 0 keeps C.
fn shift_flags(x: &mut Emitter, value: Rd, kind: SRType, amount: u32) {
    let (r, by) = (value.id(), imm8(amount));
    let logic = |carry| FlagKind::Logic { carry };
    match (kind, amount) {
        (SRType::Lsl, 0) => x.set_flags(logic(Carry::Unchanged), |f| x86!(f; test Rd(r), Rd(r))),
        (SRType::Lsl, _) => x.set_flags(logic(Carry::FromHost), |f| x86!(f; shl Rd(r), by)),
        // By 32: two shifts by 16, the last bit out bit 31.
        (SRType::Lsr, 32) => x.set_flags(logic(Carry::FromHost), |f| {
            x86!(f; shr Rd(r), 16 ; shr Rd(r), 16);
        }),
        (SRType::Lsr, _) => x.set_flags(logic(Carry::FromHost), |f| x86!(f; shr Rd(r), by)),
        (_, 32) => x.set_flags(logic(Carry::FromHost), |f| {
            x86!(f; sar Rd(r), 16 ; sar Rd(r), 16);
        }),
        (_, _) => x.set_flags(logic(Carry::FromHost), |f| x86!(f; sar Rd(r), by)),
    }
}

/// `RRX_C(R[source], APSR.C)` in rax, N, Z, and C written: the carry out is bit 0 of R[source], which `jrcxz` tests
/// in rcx without touching the flags `test` set.
fn rrx_flags(x: &mut Emitter, source: Reg) -> Rd {
    let (result, out, value) = (x.scratch(), x.scratch(), x.scratch());
    x.read_into(source, value);
    x.carry_into(result);
    let (res, cout, val) = (result.id(), out.id(), value.id());
    x86!(x
        ; rorx Rd(res), Rd(res), 1
        ; mov Rd(cout), 1
        ; shrx Rd(cout), Rd(val), Rd(cout)
        ; lea Rd(res), [Rq(res) + Rq(cout)]
        ; mov Rd(cout), 1
        ; pext Rd(cout), Rd(val), Rd(cout)
    );
    let logic = FlagKind::Logic {
        carry: Carry::FromHost,
    };
    x.set_flags(
        logic,
        |f| x86!(f ; test Rd(res), Rd(res) ; jrcxz >done ; stc ; done:),
    );
    x.free(out);
    x.free(value);
    result
}
