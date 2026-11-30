//! The x86 sequences the emitters share: when an instance sets the flags, an addition, and the shifts of a register
//! (`Shift` and `Shift_C` [DDI0553 rB.z §E2.1.377 p.2073, §E2.1.378 p.2073]). An instruction that writes no Arm flag
//! uses forms that leave the host flags alone (`lea`, `mov`, and BMI2's `shlx`, `shrx`, `sarx`, `rorx`, `pext`).

use sim::desc::{Reg, RegNotPc, x86};

use super::{SRType, SetFlags};
use crate::translate::{Carry, Emitter, FlagKind, FlagScope, Flags, Rd, Writes};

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

/// `Shift_C(R[m], kind, UInt(R[s]<7:0>), APSR.C)` in rax [DDI0553 rB.z §E2.1.379 p.2073, §C2.4.121 p.747], N, Z,
/// and C written as a logic instruction's if `flags`; the first thing an emitter writes, every scratch register
/// free (the value in rax, the amount in cl, the carry in in edx). An amount of 0 keeps the value and the carry; LSL
/// and LSR by 32 take the last bit out, by more give 0 and a carry of 0; ASR by 32 or more gives the sign; ROR
/// rotates by the amount mod 32, its carry bit 31 of the result. x86 masks a count to five bits and leaves its flags
/// alone at a count of 0: the code tests the amount itself, in the flag-clobbering scope where no flag is read.
pub(crate) fn shifted_by_register(
    x: &mut Emitter,
    m: Reg,
    kind: SRType,
    s: Reg,
    flags: bool,
) -> Rd {
    let (value, amount) = (x.scratch(), x.scratch());
    x.read_into(m, value);
    x.read_into(s, amount);
    x86!(x; movzx ecx, cl);
    if flags {
        let carry = x.scratch();
        x.carry_into(carry);
        let logic = FlagKind::Logic {
            carry: Carry::FromHost,
        };
        x.set_flags(logic, |f| shift_with_flags(f, kind));
        x.free(carry);
    } else {
        x.clobbers_flags(|f| shift_without_flags(f, kind));
    }
    x.free(amount);
    value
}

/// The flag-setting shift of eax by cl, the carry in in edx (0 or 1).
fn shift_with_flags(f: &mut FlagScope<'_, '_>, kind: SRType) {
    // Amount 0: N and Z of the value, C the carry in (`jrcxz` tests it in rcx, `test` cleared CF).
    x86!(f
        ; test ecx, ecx
        ; jnz >shift
        ; mov ecx, edx
        ; test eax, eax
        ; jrcxz >done
        ; stc
        ; jmp >done
        ; shift:
    );
    match kind {
        SRType::Lsl => x86!(f
            ; cmp ecx, 32 ; jae >big ; shl eax, cl ; jmp >done
            ; big: ; jne >over ; shl eax, 31 ; shl eax, 1 ; jmp >done
            ; over: ; xor eax, eax
        ),
        SRType::Lsr => x86!(f
            ; cmp ecx, 32 ; jae >big ; shr eax, cl ; jmp >done
            ; big: ; jne >over ; shr eax, 16 ; shr eax, 16 ; jmp >done
            ; over: ; xor eax, eax
        ),
        SRType::Asr => x86!(f
            ; cmp ecx, 32 ; jae >big ; sar eax, cl ; jmp >done
            ; big: ; sar eax, 16 ; sar eax, 16
        ),
        // The carry is bit 31 of the result, which `test` leaves in SF.
        _ => x86!(f ; and ecx, 31 ; ror eax, cl ; test eax, eax ; jns >done ; stc),
    }
    x86!(f; done:);
}

/// The shift of eax by cl, the flags not read: 0 for LSL and LSR by 32 or more, the sign for ASR.
fn shift_without_flags(f: &mut FlagScope<'_, '_>, kind: SRType) {
    match kind {
        SRType::Lsl => {
            x86!(f ; cmp ecx, 32 ; jb >shift ; xor eax, eax ; jmp >done ; shift: ; shl eax, cl ; done:);
        }
        SRType::Lsr => {
            x86!(f ; cmp ecx, 32 ; jb >shift ; xor eax, eax ; jmp >done ; shift: ; shr eax, cl ; done:);
        }
        SRType::Asr => x86!(f ; cmp ecx, 31 ; jbe >shift ; mov ecx, 31 ; shift: ; sar eax, cl),
        _ => x86!(f; ror eax, cl),
    }
}
