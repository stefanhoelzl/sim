//! The x86 sequences the emitters share: when an instance sets the flags, an addition, and the shifts of a register
//! (`Shift` and `Shift_C` [DDI0553 rB.z §E2.1.377 p.2073, §E2.1.378 p.2073]). An instruction that writes no Arm flag
//! uses forms that leave the host flags alone (`lea`, `mov`, and BMI2's `shlx`, `shrx`, `sarx`, `rorx`, `pext`), or x86's
//! own shifts and `imul` where no flag to keep is only in them.

use sim::__private::enc::{self, Alu, Scale, Shift};
use sim::desc::{Reg, RegNotPc, x86};

use super::{SRType, SetFlags};
use crate::translate::{
    Carry, Emitter, FlagKind, FlagScope, Flags, Rd, Writes, lea_index, mov, mov_imm,
};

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

/// `dest = first + operand`, the flags of the addition written if `flags`. A sum into SP is checked against its stack's
/// limit before the flags are (`RSPCheck` [DDI0553 rB.z §E2.1.356 p.2067]).
pub(crate) fn add(x: &mut Emitter, dest: RegNotPc, first: Rd, operand: Operand, flags: bool) {
    if flags && dest.number() == 13 {
        let probe = x.scratch();
        lea_sum(x, probe, first, operand);
        x.sp_limit(probe);
        x.free(probe);
    }
    let sum = x.target(dest);
    if !flags {
        lea_sum(x, sum, first, operand);
        return rsp_write(x, dest, sum);
    }
    // An addend already in the sum's register stays there: the addition commutes.
    let (start, operand) = match operand {
        Operand::Reg(other) if other == sum => (other, Operand::Reg(first)),
        _ => (first, operand),
    };
    if start != sum {
        mov(x, sum, start);
    }
    match operand {
        Operand::Imm(imm) => {
            x.set_flags(FlagKind::Add, |f| {
                f.op_imm(Alu::Add, sum, imm.cast_signed());
            });
        }
        Operand::Reg(other) => {
            let to = sum.id();
            x.set_flags(FlagKind::Add, |f| x86!(f; add Rd(to), Rd(other.id())));
        }
    }
    x.write(dest, sum);
}

/// `RSPCheck[d] = value` [DDI0553 rB.z §E2.1.356 p.2067] of an instruction that sets no flag: a write of SP checks its
/// stack's limit first.
pub(crate) fn rsp_write(x: &mut Emitter, d: RegNotPc, value: Rd) {
    if d.number() == 13 {
        x.sp_limit(value);
    }
    x.write(d, value);
}

/// `to = first + operand` by `lea`, the flags kept.
fn lea_sum(x: &mut Emitter, to: Rd, first: Rd, operand: Operand) {
    match operand {
        Operand::Imm(imm) => x.lea(to, first, imm.cast_signed()),
        Operand::Reg(other) => lea_index(x, to, first, other, Scale::One),
    }
}

/// `Shift(R[source], kind, amount, APSR.C)`: the register itself for LSL 0, else a scratch register; every flag to keep
/// kept.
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
            mov_imm(x, out, 0);
            out
        }
        (SRType::Lsl | SRType::Lsr | SRType::Asr, 1..32) if x.host_flags_free() => {
            let out = x.scratch();
            mov(x, out, value);
            x.clobbers_flags(|f| shift_by(f, kind, out, imm8(amount)));
            out
        }
        (SRType::Lsl | SRType::Lsr | SRType::Asr, _) => {
            let out = x.scratch();
            let (to, from) = (out.id(), value.id());
            // The count register is the result's: shlx, shrx, and sarx read it first.
            mov_imm(x, out, amount.min(31).cast_signed());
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

/// `t = t` shifted by `n`, 1 to 31: LSL, LSR, or ASR (`kind`) by x86's own shift.
pub(crate) fn shift_by(f: &mut FlagScope<'_, '_>, kind: SRType, t: Rd, n: i8) {
    let shift = match kind {
        SRType::Lsl => Shift::Shl,
        SRType::Lsr => Shift::Shr,
        _ => Shift::Sar,
    };
    enc::shift(f, shift, t.host(), n.cast_unsigned());
}

/// `to = R[n] * R[m]`, the low word, every flag to keep kept: `imul` where the host flags are free, else `mulx` of edx,
/// which must be free.
pub(crate) fn product(x: &mut Emitter, to: Rd, n: RegNotPc, m: RegNotPc) {
    if !x.host_flags_free() {
        let dx = x.rdx();
        x.read_into(n.into(), dx);
        let m = x.reg(m.into());
        x86!(x; mulx edx, Rd(to.id()), Rd(m.id()));
        x.free(dx);
        return x.free(m);
    }
    // A factor already in the product's register stays there: the product commutes.
    let (n, m) = (x.reg(n.into()), x.reg(m.into()));
    let (start, factor) = if m == to { (m, n) } else { (n, m) };
    if start != to {
        mov(x, to, start);
    }
    x.clobbers_flags(|f| x86!(f; imul Rd(to.id()), Rd(factor.id())));
    x.free(n);
    x.free(m);
}

/// `RRX(value, APSR.C)`: C into bit 31, `value` shifted right by 1.
fn rrx(x: &mut Emitter, value: Rd) -> Rd {
    let carry = x.carry();
    let out = x.scratch();
    let (to, high) = (out.id(), carry.id());
    x86!(x; rorx Rd(high), Rd(high), 1);
    mov_imm(x, out, 1);
    x86!(x; shrx Rd(to), Rd(value.id()), Rd(to));
    lea_index(x, out, out, carry, Scale::One);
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
