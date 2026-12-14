//! The shortest encodings of the x86-64 forms the emitters write on registers known only at translation time.
//!
//! dynasm writes a general form for such a register: a REX prefix whether a register needs one or not, a SIB byte on
//! any base, and an 8-bit displacement of 0 where there is none. These forms take a REX prefix only where W or a
//! register r8 to r15 needs it; a SIB byte only for an index or an rsp or r12 base; and mod 00 unless the base is rbp
//! or r13, whose mod 00 means another address (Intel SDM vol. 2A §2.1, §2.2.1, tables 2-2 and 2-5). Their operands are
//! of 32 bits, and of 64 where a form takes a [`Size`].
//!
//! ```text
//!  [REX] opcode ModRM [SIB] [displacement] [immediate]
//! ```
//!
//! A form that changes the host flags takes `&mut impl AssembleFlags`, the scope of a flag setter or the flag-clobbering
//! one; the others `&mut impl Assemble`, as `x86!` does.
//!
//! The emitters' helpers call these forms where they write the forms the emitters use most; `x86!` and the other
//! assembly macros keep dynasm's forms. Why: the macros keep their interface, and the flag check keeps its reach. The
//! forms take no 8- or 16-bit operand, so neither the byte registers spl, bpl, sil, and dil nor the `66` prefix occur.

use super::block::__private::{Assemble, AssembleFlags};
use super::block::{HostReg, MapReg};

/// The size of an operation's operands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// 32 bits.
    Dword,
    /// 64 bits: REX.W.
    Qword,
}

/// A register a SIB byte may name as its index: any but rsp, whose number there means no index (Intel SDM vol. 2A,
/// table 2-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Index(HostReg);

impl Index {
    /// rax.
    pub const RAX: Self = Self(HostReg::Rax);
    /// rcx.
    pub const RCX: Self = Self(HostReg::Rcx);
    /// rdx.
    pub const RDX: Self = Self(HostReg::Rdx);

    /// The host register.
    #[must_use]
    pub const fn host(self) -> HostReg {
        self.0
    }
}

/// A register of the map is never rsp.
impl From<MapReg> for Index {
    fn from(reg: MapReg) -> Self {
        Self(reg.host())
    }
}

/// The factor of an index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Scale {
    /// 1.
    One = 0,
    /// 2.
    Two = 1,
    /// 4.
    Four = 2,
    /// 8.
    Eight = 3,
}

/// A memory operand: a base, an index times its scale, and a displacement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mem {
    base: HostReg,
    index: Option<(Index, Scale)>,
    disp: i32,
}

impl Mem {
    /// `[base + disp]`.
    #[must_use]
    pub const fn base(base: HostReg, disp: i32) -> Self {
        Self {
            base,
            index: None,
            disp,
        }
    }

    /// `[base + index * scale]`, no displacement: its encoding takes one of 0 only on an rbp or r13 base.
    #[must_use]
    pub const fn indexed(base: HostReg, index: Index, scale: Scale) -> Self {
        Self {
            base,
            index: Some((index, scale)),
            disp: 0,
        }
    }
}

/// A shift by an immediate, by the digit of its opcode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Shift {
    /// `shl`.
    Shl = 4,
    /// `shr`.
    Shr = 5,
    /// `sar`.
    Sar = 7,
}

/// An arithmetic or logic operation of a register and an immediate, by the digit of its opcode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Alu {
    /// `add`.
    Add = 0,
    /// `or`.
    Or = 1,
    /// `and`.
    And = 4,
    /// `sub`.
    Sub = 5,
    /// `xor`.
    Xor = 6,
    /// `cmp`.
    Cmp = 7,
}

/// What `ModRM`'s reg field holds: a register, or the digit that extends the opcode.
#[derive(Clone, Copy, Debug)]
enum Field {
    Reg(HostReg),
    Digit(u8),
}

/// What `ModRM`'s r/m field names: a register, or memory.
#[derive(Clone, Copy, Debug)]
enum Rm {
    Reg(HostReg),
    Mem(Mem),
}

/// The bit of `reg`'s number that a REX prefix carries.
const fn high(reg: HostReg) -> u8 {
    reg.id() >> 3
}

/// The low 3 bits of `reg`'s number, which `ModRM` and SIB carry.
const fn low(reg: HostReg) -> u8 {
    reg.id() & 7
}

/// An instruction's bytes, at most 15 (Intel SDM vol. 2A §2.1), gathered before one copy into the assembler.
#[derive(Clone, Copy, Debug)]
struct Bytes {
    bytes: [u8; 15],
    len: usize,
}

impl Bytes {
    #[inline]
    const fn new() -> Self {
        Self {
            bytes: [0; 15],
            len: 0,
        }
    }

    #[inline]
    const fn push(&mut self, byte: u8) {
        self.bytes[self.len] = byte;
        self.len += 1;
    }

    #[inline]
    fn extend(&mut self, bytes: &[u8]) {
        self.bytes[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
    }

    /// Writes the bytes into `a`.
    #[inline]
    fn write(&self, a: &mut impl Assemble) {
        a.assembler().extend(&self.bytes[..self.len]);
    }
}

/// An instruction: the REX prefix, the opcode, the `ModRM` byte with its SIB byte and displacement, then the immediate.
#[derive(Clone, Copy, Debug)]
struct Insn {
    size: Size,
    opcode: u8,
    field: Field,
    rm: Rm,
}

impl Insn {
    /// The REX prefix: W for 64 bits, R, X, and B for registers r8 to r15; none where none of them is set (Intel SDM
    /// vol. 2A §2.2.1).
    #[inline(always)]
    #[expect(
        clippy::inline_always,
        reason = "measured: folded into each form, the encoder costs less than dynasm's dynamic forms (callgrind, coremark's window 17.63 M instructions against the base's 17.65 M, 17.95 M with #[inline])"
    )]
    fn rex(&self) -> Option<u8> {
        let w = u8::from(matches!(self.size, Size::Qword)) << 3;
        let r = match self.field {
            Field::Reg(reg) => high(reg) << 2,
            Field::Digit(_) => 0,
        };
        let (x, b) = match self.rm {
            Rm::Reg(reg) => (0, high(reg)),
            Rm::Mem(mem) => (
                mem.index.map_or(0, |(index, _)| high(index.0) << 1),
                high(mem.base),
            ),
        };
        let bits = w | r | x | b;
        (bits != 0).then_some(0x40 | bits)
    }

    /// Writes the instruction into `a`, `imm` after it.
    #[inline(always)]
    #[expect(
        clippy::inline_always,
        reason = "measured: folded into each form, the encoder costs less than dynasm's dynamic forms (callgrind, coremark's window 17.63 M instructions against the base's 17.65 M, 17.95 M with #[inline])"
    )]
    fn write(&self, a: &mut impl Assemble, imm: &[u8]) {
        let mut out = Bytes::new();
        if let Some(rex) = self.rex() {
            out.push(rex);
        }
        out.push(self.opcode);
        let reg = match self.field {
            Field::Reg(reg) => low(reg),
            Field::Digit(digit) => digit,
        };
        match self.rm {
            Rm::Reg(rm) => out.push(0xC0 | reg << 3 | low(rm)),
            Rm::Mem(mem) => address(&mut out, reg, mem),
        }
        out.extend(imm);
        out.write(a);
    }
}

/// `ModRM` with `reg`, its SIB byte, and its displacement, of `mem`: a SIB byte only for an index or an rsp or r12 base,
/// whose number in r/m means one; mod 00 for no displacement but on an rbp or r13 base, whose number there means a
/// 32-bit displacement and no base, then mod 01 with an 8-bit displacement where it fits, else mod 10 and 32 bits
/// (Intel SDM vol. 2A, tables 2-2 and 2-5).
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "measured: folded into each form, the encoder costs less than dynasm's dynamic forms (callgrind, coremark's window 17.63 M instructions against the base's 17.65 M, 17.95 M with #[inline])"
)]
fn address(out: &mut Bytes, reg: u8, mem: Mem) {
    let base = low(mem.base);
    let mode = match i8::try_from(mem.disp) {
        Ok(0) if base != 5 => 0,
        Ok(_) => 1,
        Err(_) => 2,
    };
    match (mem.index, base) {
        (Some((index, scale)), _) => {
            out.push(mode << 6 | reg << 3 | 4);
            out.push((scale as u8) << 6 | low(index.0) << 3 | base);
        }
        (None, 4) => {
            out.push(mode << 6 | reg << 3 | 4);
            out.push(0x24);
        }
        (None, _) => out.push(mode << 6 | reg << 3 | base),
    }
    match mode {
        0 => {}
        1 => out.extend(&mem.disp.to_le_bytes()[..1]),
        _ => out.extend(&mem.disp.to_le_bytes()),
    }
}

/// `mov to, from`, 32 bits: 89 /r (Intel SDM vol. 2B, MOV).
#[inline]
pub fn mov(a: &mut impl Assemble, to: HostReg, from: HostReg) {
    Insn {
        size: Size::Dword,
        opcode: 0x89,
        field: Field::Reg(from),
        rm: Rm::Reg(to),
    }
    .write(a, &[]);
}

/// `mov to, mem` of `size`: 8B /r (Intel SDM vol. 2B, MOV).
#[inline]
pub fn load(a: &mut impl Assemble, size: Size, to: HostReg, mem: Mem) {
    Insn {
        size,
        opcode: 0x8B,
        field: Field::Reg(to),
        rm: Rm::Mem(mem),
    }
    .write(a, &[]);
}

/// `mov to, imm`, 32 bits, the upper half of `to` cleared: B8 +rd id, REX.B for r8 to r15 (Intel SDM vol. 2B, MOV).
#[inline]
pub fn mov_imm(a: &mut impl Assemble, to: HostReg, imm: i32) {
    let mut out = Bytes::new();
    if high(to) != 0 {
        out.push(0x41);
    }
    out.push(0xB8 | low(to));
    out.extend(&imm.to_le_bytes());
    out.write(a);
}

/// `lea to, mem`, 32 bits: 8D /r (Intel SDM vol. 2A, LEA).
#[inline]
pub fn lea(a: &mut impl Assemble, to: HostReg, mem: Mem) {
    Insn {
        size: Size::Dword,
        opcode: 0x8D,
        field: Field::Reg(to),
        rm: Rm::Mem(mem),
    }
    .write(a, &[]);
}

/// `shift r, n`, 32 bits: C1 /digit ib (Intel SDM vol. 2B, SAL/SAR/SHL/SHR).
#[inline]
pub fn shift(a: &mut impl AssembleFlags, shift: Shift, r: HostReg, n: u8) {
    Insn {
        size: Size::Dword,
        opcode: 0xC1,
        field: Field::Digit(shift as u8),
        rm: Rm::Reg(r),
    }
    .write(a, &[n]);
}

/// `op r, imm` of `size`: 83 /digit ib where the immediate fits 8 bits, which the processor sign-extends, else 81 /digit
/// id (Intel SDM vol. 2A, ADD, AND, CMP; vol. 2B, OR, SUB, XOR).
#[inline]
pub fn alu_imm(a: &mut impl AssembleFlags, op: Alu, size: Size, r: HostReg, imm: i32) {
    let insn = |opcode| Insn {
        size,
        opcode,
        field: Field::Digit(op as u8),
        rm: Rm::Reg(r),
    };
    let bytes = imm.to_le_bytes();
    match i8::try_from(imm) {
        Ok(_) => insn(0x83).write(a, &bytes[..1]),
        Err(_) => insn(0x81).write(a, &bytes),
    }
}
