//! The encoder of the shortest forms on registers known only at translation time (`sim::__private::enc`): each form
//! and register class against bytes from the Intel SDM (325462-093): in vol. 2A, the instruction format (figure 2-1,
//! p.2-1), the REX prefix (§2.2.1, p.2-8: only for W and r8 to r15), `ModRM` (§2.1.5, table 2-2, p.2-6), and SIB
//! (table 2-3, p.2-7; table 2-5, p.2-10: index 100 is none, a base of 101 with mod 00 none). `ModRM` is mod (2 bits),
//! reg (3), r/m (3); SIB scale (2), index (3), base (3); REX 0100WRXB.

use sim::__private::enc::{self, Alu, Index, Mem, Scale, Shift, Size};
use sim::__private::{Assemble, AssembleFlags, Assembler};
use sim::{HostReg, MapReg};

use HostReg::{R8, R9, R10, R11, R12, R13, R15, Rax, Rbp, Rbx, Rcx, Rdi, Rdx, Rsi, Rsp};

/// A scope that may write any form.
struct Scope(Assembler);

impl Assemble for Scope {
    fn assembler(&mut self) -> &mut Assembler {
        &mut self.0
    }
}

impl AssembleFlags for Scope {}

/// The bytes `write` writes.
fn bytes(write: impl FnOnce(&mut Scope)) -> Vec<u8> {
    let mut scope = Scope(Assembler::new(0));
    write(&mut scope);
    scope.0.finalize().expect("the instructions assemble")
}

/// `mov r32, r32` is 89 /r, `ModRM` 11 from to: no REX between the low eight; REX.R for a source r8 to r15, REX.B for
/// a destination (MOV, vol. 2B p.4-28).
#[test]
fn a_move_between_registers_takes_a_rex_only_for_r8_to_r15() {
    for (to, from, expected) in [
        (Rdi, Rcx, &[0x89, 0xCF][..]),
        (Rax, Rbx, &[0x89, 0xD8]),
        (R8, Rcx, &[0x41, 0x89, 0xC8]),
        (Rcx, R9, &[0x44, 0x89, 0xC9]),
        (R10, R11, &[0x45, 0x89, 0xDA]),
    ] {
        let code = bytes(|a| enc::mov(a, to, from));
        assert_eq!(code, expected, "mov {to:?}, {from:?}");
    }
}

/// `mov r32, imm32` is B8 +rd id, REX.B for r8 to r15 (MOV, vol. 2B p.4-28).
#[test]
fn a_move_of_a_constant_takes_a_rex_only_for_r8_to_r15() {
    for (to, imm, expected) in [
        (Rdi, 5, &[0xBF, 5, 0, 0, 0][..]),
        (Rax, 0x0800_0104, &[0xB8, 0x04, 0x01, 0x00, 0x08]),
        (R9, -1, &[0x41, 0xB9, 0xFF, 0xFF, 0xFF, 0xFF]),
    ] {
        let code = bytes(|a| enc::mov_imm(a, to, imm));
        assert_eq!(code, expected, "mov {to:?}, {imm}");
    }
}

/// `lea r32, m` is 8D /r (LEA, vol. 2A p.3-547). Without a displacement mod 00, but on rbp and r13, whose mod 00 is
/// a 32-bit displacement without a base: mod 01 and a displacement of 0 there. A displacement that fits 8 bits mod 01,
/// else mod 10 and 32 bits. No SIB but on rsp and r12, whose r/m 100 is a SIB: their SIB is 24, no index (table 2-5).
#[test]
fn an_address_of_a_base_takes_a_sib_only_on_rsp_and_r12_and_a_zero_only_on_rbp_and_r13() {
    for (base, disp, expected) in [
        (Rdi, 0, &[0x8D, 0x07][..]),
        (Rdi, 4, &[0x8D, 0x47, 0x04]),
        (Rdi, -128, &[0x8D, 0x47, 0x80]),
        (Rdi, 128, &[0x8D, 0x87, 0x80, 0, 0, 0]),
        (Rbx, -129, &[0x8D, 0x83, 0x7F, 0xFF, 0xFF, 0xFF]),
        (Rbp, 0, &[0x8D, 0x45, 0x00]),
        (R13, 0, &[0x41, 0x8D, 0x45, 0x00]),
        (Rsp, 0, &[0x8D, 0x04, 0x24]),
        (R12, 0, &[0x41, 0x8D, 0x04, 0x24]),
        (Rsp, 8, &[0x8D, 0x44, 0x24, 0x08]),
        (R12, 4, &[0x41, 0x8D, 0x44, 0x24, 0x04]),
        (R8, 4, &[0x41, 0x8D, 0x40, 0x04]),
        (Rsi, 0x1000, &[0x8D, 0x86, 0x00, 0x10, 0, 0]),
    ] {
        let code = bytes(|a| enc::lea(a, Rax, Mem::base(base, disp)));
        assert_eq!(code, expected, "lea eax, [{base:?} + {disp}]");
    }
    let code = bytes(|a| enc::lea(a, R8, Mem::base(Rbx, 0x1000)));
    assert_eq!(code, [0x44, 0x8D, 0x83, 0x00, 0x10, 0, 0]);
}

/// An index is a SIB, r/m 100: scale 00 01 10 11 for 1 2 4 8, REX.X for r8 to r15, so r12 is an index (its low bits
/// 100 with X); on rbp and r13 mod 01 and a displacement of 0 (table 2-5).
#[test]
fn an_address_with_an_index_takes_a_displacement_only_on_rbp_and_r13() {
    let r9 = Index::from(MapReg::R9);
    let r12 = Index::from(MapReg::R12);
    for (base, index, scale, expected) in [
        (Rdi, Index::RCX, Scale::One, &[0x8D, 0x04, 0x0F][..]),
        (Rdi, Index::RCX, Scale::Two, &[0x8D, 0x04, 0x4F]),
        (Rdi, Index::RCX, Scale::Four, &[0x8D, 0x04, 0x8F]),
        (Rdi, Index::RCX, Scale::Eight, &[0x8D, 0x04, 0xCF]),
        (Rbp, Index::RCX, Scale::One, &[0x8D, 0x44, 0x0D, 0x00]),
        (R13, Index::RCX, Scale::Two, &[0x41, 0x8D, 0x44, 0x4D, 0x00]),
        (Rsp, Index::RCX, Scale::One, &[0x8D, 0x04, 0x0C]),
        (R12, r9, Scale::Eight, &[0x43, 0x8D, 0x04, 0xCC]),
        (Rdi, r12, Scale::One, &[0x42, 0x8D, 0x04, 0x27]),
        (Rax, Index::RDX, Scale::One, &[0x8D, 0x04, 0x10]),
    ] {
        let code = bytes(|a| enc::lea(a, Rax, Mem::indexed(base, index, scale)));
        assert_eq!(
            code, expected,
            "lea eax, [{base:?} + {index:?} * {scale:?}]"
        );
    }
}

/// `mov r, m` is 8B /r, with the address as `lea`'s, REX.W for 64 bits, and REX.R as `mov r, r`'s (MOV, vol. 2B
/// p.4-28).
#[test]
fn a_load_takes_the_size_s_prefixes_and_the_shortest_address() {
    for (size, to, mem, expected) in [
        (Size::Dword, Rax, Mem::base(Rdi, 0), &[0x8B, 0x07][..]),
        (Size::Dword, Rcx, Mem::base(Rsp, 0), &[0x8B, 0x0C, 0x24]),
        (
            Size::Dword,
            Rcx,
            Mem::base(Rsp, 8),
            &[0x8B, 0x4C, 0x24, 0x08],
        ),
        (
            Size::Dword,
            R8,
            Mem::base(Rsp, -4),
            &[0x44, 0x8B, 0x44, 0x24, 0xFC],
        ),
        (
            Size::Dword,
            Rax,
            Mem::base(R13, 0),
            &[0x41, 0x8B, 0x45, 0x00],
        ),
        (
            Size::Qword,
            Rdx,
            Mem::base(Rsp, 0),
            &[0x48, 0x8B, 0x14, 0x24],
        ),
        (
            Size::Qword,
            Rdx,
            Mem::base(Rsp, 0x48),
            &[0x48, 0x8B, 0x54, 0x24, 0x48],
        ),
        (
            Size::Qword,
            Rax,
            Mem::base(Rsp, 0x88),
            &[0x48, 0x8B, 0x84, 0x24, 0x88, 0, 0, 0],
        ),
    ] {
        let code = bytes(|a| enc::load(a, size, to, mem));
        assert_eq!(code, expected, "{size:?} {to:?}, {mem:?}");
    }
}

/// `shl`, `shr`, and `sar r/m32, imm8` are C1 /4, /5, /7 ib, REX.B for r8 to r15 (SAL/SAR/SHL/SHR, vol. 2B p.4-603).
#[test]
fn a_shift_by_a_constant_takes_a_rex_only_for_r8_to_r15() {
    for (shift, r, n, expected) in [
        (Shift::Shl, Rax, 3, &[0xC1, 0xE0, 0x03][..]),
        (Shift::Shr, Rdi, 31, &[0xC1, 0xEF, 0x1F]),
        (Shift::Sar, R9, 1, &[0x41, 0xC1, 0xF9, 0x01]),
        (Shift::Shl, Rsi, 16, &[0xC1, 0xE6, 0x10]),
    ] {
        let code = bytes(|a| enc::shift(a, shift, r, n));
        assert_eq!(code, expected, "{shift:?} {r:?}, {n}");
    }
}

/// `op r/m, imm8` is 83 /digit ib, which the processor sign-extends, for -128 to 127, else `op r/m, imm32` 81 /digit
/// id: `add` /0, `or` /1, `and` /4, `sub` /5, `xor` /6, `cmp` /7; REX.W for 64 bits, REX.B for r8 to r15 (ADD,
/// vol. 2A p.3-14; AND p.3-60; CMP p.3-161; OR, vol. 2B p.4-163; SUB p.4-685; XOR, vol. 2D p.6-40).
#[test]
fn an_operation_with_a_constant_takes_8_bits_where_it_fits() {
    for (op, size, r, imm, expected) in [
        (Alu::Add, Size::Dword, Rsi, 1, &[0x83, 0xC6, 0x01][..]),
        (Alu::Sub, Size::Dword, Rsi, 1, &[0x83, 0xEE, 0x01]),
        (Alu::Cmp, Size::Dword, Rcx, -1, &[0x83, 0xF9, 0xFF]),
        (Alu::Cmp, Size::Dword, Rdi, -128, &[0x83, 0xFF, 0x80]),
        (Alu::Cmp, Size::Dword, Rdi, 127, &[0x83, 0xFF, 0x7F]),
        (
            Alu::Cmp,
            Size::Dword,
            Rdi,
            -129,
            &[0x81, 0xFF, 0x7F, 0xFF, 0xFF, 0xFF],
        ),
        (Alu::And, Size::Dword, R8, 0x7F, &[0x41, 0x83, 0xE0, 0x7F]),
        (
            Alu::Xor,
            Size::Dword,
            Rax,
            0x80,
            &[0x81, 0xF0, 0x80, 0, 0, 0],
        ),
        (
            Alu::Or,
            Size::Dword,
            Rdi,
            0x100,
            &[0x81, 0xCF, 0x00, 0x01, 0, 0],
        ),
        (Alu::Sub, Size::Qword, R15, 127, &[0x49, 0x83, 0xEF, 0x7F]),
        (
            Alu::Add,
            Size::Qword,
            R15,
            128,
            &[0x49, 0x81, 0xC7, 0x80, 0, 0, 0],
        ),
        (Alu::Add, Size::Qword, Rax, 1, &[0x48, 0x83, 0xC0, 0x01]),
    ] {
        let code = bytes(|a| enc::alu_imm(a, op, size, r, imm));
        assert_eq!(code, expected, "{op:?} {size:?} {r:?}, {imm}");
    }
}

/// Every register of the map is an index, and the scratch registers are; an index names its register.
#[test]
fn the_map_s_registers_and_the_scratch_registers_are_indexes() {
    for reg in [
        MapReg::RBX,
        MapReg::RBP,
        MapReg::RSI,
        MapReg::RDI,
        MapReg::R8,
        MapReg::R9,
        MapReg::R10,
        MapReg::R11,
        MapReg::R12,
        MapReg::R13,
    ] {
        assert_eq!(Index::from(reg).host(), reg.host());
    }
    let scratch = [Index::RAX, Index::RCX, Index::RDX].map(Index::host);
    assert_eq!(scratch, [Rax, Rcx, Rdx]);
}
