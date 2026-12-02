//! Less code for the same work (specs/planned/lean-code/less-code.md): the flags stored only where they are read, the
//! native shifts and multiplications, and the short encodings, each instruction's code read between the boundaries of its
//! block. The expected code is written from the instructions each one is to be; where it is written as bytes, dynasm's
//! dynamic registers give every instruction a REX prefix (40 where no register needs it) and every base a SIB byte.

use core::mem::offset_of;

use dynasmrt::{DynasmApi as _, dynasm};
use sim::{BlockKey, BlockOut, HostReg, Translate as _};

use super::{
    Access, AddressSpaceBuilder, CODE, Colds, Emitter, Flags, RAX, RDX, X64, emitter_in, isa,
    layout, x64,
};
use crate::Armv8mState;
use crate::it::Cond;
use crate::translate::flags::Keep;
use crate::translate::{FlagKind, Rd};

/// `B .` (T2, §C2.4.19), which ends each program, and NOP (T1, §C2.4.128), which writes no code.
const B_SELF: u16 = 0xE7FE;
const NOP: u16 = 0xBF00;

/// ADDS r0, #1 (T2, §C2.4.5), which writes every flag, and CMP r0, #0 (T1, §C2.4.40), which overwrites them.
const ADDS: u16 = 0x3001;
const CMP: u16 = 0x2800;

/// R0 to R5 in the register map.
const R0: HostReg = HostReg::Rsi;
const R1: HostReg = HostReg::Rdi;
const R2: HostReg = HostReg::R8;
const R3: HostReg = HostReg::R9;
const R4: HostReg = HostReg::R10;
const R5: HostReg = HostReg::R11;

/// The displacement of the state's field at byte `offset`, of 8 bits.
fn at(offset: usize) -> i8 {
    i8::try_from(offset).unwrap()
}

/// What the block of `code` has between its boundaries: the code of each instruction, that of the last one with the
/// block's exits; and the span of each boundary.
fn instructions(code: &[u16]) -> (Vec<Vec<u8>>, Vec<u32>) {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(0x1000, 0);
    let mut builder = AddressSpaceBuilder::new();
    builder.region(CODE, Access::ReadOnly, bytes).unwrap();
    let space = builder.build();
    let mut out = BlockOut::new(layout());
    let key = BlockKey {
        pc: CODE,
        word: 1 << 8,
    };
    isa().translate(&space, key, &mut out).unwrap();
    let spans = out.boundaries().iter().map(|b| b.span).collect();
    let mut starts = vec![out.entry() as usize];
    starts.extend(out.boundaries().iter().map(|b| b.code as usize));
    let code: Vec<u8> = out.finish().unwrap().collect();
    starts.push(code.len());
    let parts = starts.windows(2).map(|w| code[w[0]..w[1]].to_vec());
    (parts.collect(), spans)
}

/// The code of instruction `k` of the block of `code`.
fn instruction(code: &[u16], k: usize) -> Vec<u8> {
    instructions(code).0.swap_remove(k)
}

/// The code of the first instruction of the block of `code`, whose flags live on at the block's end.
fn alone(code: &[u16]) -> Vec<u8> {
    instruction(&[code, &[NOP, B_SELF]].concat(), 0)
}

/// The stores of the host flags N, Z, C, and V that `flags` names, C normal in CF.
fn stores(flags: [bool; 4]) -> Vec<u8> {
    let n = at(offset_of!(Armv8mState, n));
    let z = at(offset_of!(Armv8mState, z));
    let c = at(offset_of!(Armv8mState, c));
    let v = at(offset_of!(Armv8mState, v));
    x64(|a| {
        if flags[0] {
            dynasm!(a ; .arch x64 ; sets BYTE [BYTE r14 + n]);
        }
        if flags[1] {
            dynasm!(a ; .arch x64 ; setz BYTE [BYTE r14 + z]);
        }
        if flags[2] {
            dynasm!(a ; .arch x64 ; setc BYTE [BYTE r14 + c]);
        }
        if flags[3] {
            dynasm!(a ; .arch x64 ; seto BYTE [BYTE r14 + v]);
        }
    })
}

fn mov(a: &mut X64, d: HostReg, s: HostReg) {
    dynasm!(a ; .arch x64 ; mov Rd(d.id()), Rd(s.id()));
}

/// `adc d, s`.
fn adc(d: HostReg, s: HostReg) -> Vec<u8> {
    x64(|a| dynasm!(a ; .arch x64 ; adc Rd(d.id()), Rd(s.id())))
}

/// `test d, d`.
fn test(a: &mut X64, d: HostReg) {
    dynasm!(a ; .arch x64 ; test Rd(d.id()), Rd(d.id()));
}

// ---- flags only where they are read ----

/// ADDS r0, #1; ADCS r1, r0 (T1, §C2.4.2); CMP: the carry stays in CF, no flag is stored: `add; adc`.
#[test]
fn a_carry_chain_whose_flags_die_stores_none() {
    let (parts, spans) = instructions(&[ADDS, 0x4141, CMP, B_SELF]);
    // `add esi, 1`: 83 /0 ib.
    assert_eq!(parts[0], [0x40, 0x83, 0xC6, 0x01]);
    assert_eq!(parts[1], adc(R1, R0));
    assert_eq!(spans, [0, 1, 0]);
}

/// SUBS r0, #1 (T2); SBCS r1, r0 (T1, §C2.4.174); CMP: NOT C in CF: `sub; sbb`.
#[test]
fn a_borrow_chain_whose_flags_die_stores_none() {
    let (parts, _) = instructions(&[0x3801, 0x4181, CMP, B_SELF]);
    // `sub esi, 1`: 83 /5 ib.
    assert_eq!(parts[0], [0x40, 0x83, 0xEE, 0x01]);
    let sbb = x64(|a| dynasm!(a ; .arch x64 ; sbb Rd(R1.id()), Rd(R0.id())));
    assert_eq!(parts[1], sbb);
}

/// ADDS r0, #1; ADC.W r1, r1, r0 (T2, §C2.4.2), which writes no flag; ADCS r2, r0 reads the same C: it is saved in al
/// around the `adc` that takes it from CF (flags-in-registers.md), and no flag is stored.
#[test]
fn a_carry_read_again_is_saved_around_an_adc_that_changes_it() {
    let part = instruction(&[ADDS, 0xEB41, 0x0100, 0x4142, B_SELF], 1);
    let save = x64(|a| dynasm!(a ; .arch x64 ; setc Rb(RAX.id())));
    let restore = x64(|a| dynasm!(a ; .arch x64 ; bt Rd(RAX.id()), 0));
    let expected = [save, adc(R1, R0), restore].concat();
    assert_eq!(part, expected);
}

/// SUBS r0, #1; ADC.W r1, r1, r0; CMP: `cmc` makes C of the borrow.
#[test]
fn a_borrow_taken_as_a_carry_is_complemented() {
    let part = instruction(&[0x3801, 0xEB41, 0x0100, CMP, B_SELF], 1);
    let cmc = x64(|a| dynasm!(a ; .arch x64 ; cmc));
    assert_eq!(part, [cmc, adc(R1, R0)].concat());
}

/// IT CS; ADCCS r1, r0 (T1), which writes no flag in an IT block: every flag is stored before it, since the path that
/// skips it joins with them.
#[test]
fn an_adc_in_an_it_block_stores_every_flag() {
    let part = instruction(&[ADDS, 0xBF28, 0x4141, CMP, B_SELF], 2);
    let body = [stores([true; 4]), adc(R1, R0)].concat();
    assert!(super::holds(&part, &body), "{part:02x?}");
}

/// ADDS r0, #1; CLZ r3, r0 (T1, §C2.4.37), whose `lzcnt` changes the host flags; and what reads a flag behind it: ADCS r1,
/// r0 its carry alone, which the scope saves in cl (flags-in-registers.md); IT EQ before MOVEQ r2, #1, BEQ, and LDR r1,
/// [r2] every flag, as each may leave the block; LSLS r1, r1, #1 (T2) none, but V lives on at the block's end.
#[test]
fn a_clobber_stores_the_flags_read_behind_it() {
    // `mov eax, esi`, the stores, then `lzcnt eax, eax ; mov r9d, eax`.
    let clz = alone(&[0xFAB0, 0xF380]);
    let copy = x64(|a| mov(a, RAX, R0));
    let rest = clz.strip_prefix(&copy[..]).unwrap();
    let saved = x64(|a| {
        let (eax, ecx) = (RAX.id(), super::RCX.id());
        dynasm!(a ; .arch x64
            ; mov Rd(eax), Rd(R0.id())
            ; setc Rb(ecx)
            ; lzcnt Rd(eax), Rd(eax)
            ; bt Rd(ecx), 0
            ; mov Rd(R3.id()), Rd(eax)
        );
    });
    assert_eq!(
        instruction(&[ADDS, 0xFAB0, 0xF380, 0x4141, B_SELF], 1),
        saved
    );
    for (behind, stored) in [
        (&[0xBF08, 0x2201, B_SELF][..], [true; 4]),
        (&[0xD0FF], [true; 4]),
        (&[0x6811, B_SELF], [true; 4]),
        (&[0x0049, B_SELF], [false, false, false, true]),
    ] {
        let code = [&[ADDS, 0xFAB0, 0xF380], behind].concat();
        let part = instruction(&code, 1);
        let expected = [&copy[..], &stores(stored), rest].concat();
        assert_eq!(part, expected, "{behind:x?}");
    }
}

/// ADDS r0, #1; TST r0, r1 (T1, §C2.4.257), which keeps C and V: the one of them that is read behind it is stored first.
/// LSLS r2, r1, #1 keeps V; ADCS r2, r1 reads C and overwrites V.
#[test]
fn a_partial_setter_stores_the_flags_it_keeps_that_are_read() {
    let tst = x64(|a| dynasm!(a ; .arch x64 ; test Rd(R0.id()), Rd(R1.id())));
    for (behind, stored) in [
        (0x004A, [false, false, false, true]),
        (0x414A, [false, false, true, false]),
    ] {
        let part = instruction(&[ADDS, 0x4208, behind, B_SELF], 1);
        assert_eq!(part, [stores(stored), tst.clone()].concat());
    }
}

/// ADDS r0, #1; MOVS r1, #0 (T1, §C2.4.119); CLZ r3, r0; ADCS r2, r0; B .: the `lzcnt` drops V, which ADCS overwrites:
/// the boundary behind it holds no state, and a run stops there from the one before it.
#[test]
fn a_boundary_behind_a_dropped_flag_is_a_span_from_the_last_one() {
    let (_, spans) = instructions(&[ADDS, 0x2100, 0xFAB0, 0xF380, 0x4142, B_SELF]);
    assert_eq!(spans, [0, 0, 1, 0]);
}

/// TST.W r0, r1, LSL #3 (T2) and MOVS.W r2, r1, ROR #5 (T3, §C2.4.120), whose carry LSLS r3, r1, #1 overwrites unread: no
/// `bt` and `setc`; with the carry live at the block's end, `bt` of its bit and its store.
#[test]
fn a_dead_carry_of_a_shifted_register_takes_no_code() {
    let tst = x64(|a| {
        mov(a, RAX, R1);
        let n = 3_i8;
        dynasm!(a ; .arch x64 ; shl Rd(RAX.id()), n ; test Rd(R0.id()), Rd(RAX.id()));
    });
    let part = instruction(&[0xEA10, 0x0FC1, 0x004B, B_SELF], 0);
    assert_eq!(part, tst);
    let rotated = x64(|a| {
        let n = 5_i8;
        dynasm!(a ; .arch x64 ; rorx Rd(RAX.id()), Rd(R1.id()), n);
    });
    let moved = x64(|a| {
        mov(a, R2, RAX);
        test(a, R2);
    });
    let dead = instruction(&[0xEA5F, 0x1271, 0x004B, B_SELF], 0);
    assert_eq!(dead, [rotated.clone(), moved.clone()].concat());
    let bit = x64(|a| {
        let k = 4_i8;
        dynasm!(a ; .arch x64 ; bt Rd(R1.id()), k);
    });
    let carry = stores([false, false, true, false]);
    let live = alone(&[0xEA5F, 0x1271]);
    assert_eq!(live, [rotated, bit, carry, moved].concat());
}

/// Runs `read` where an addition's flags are dropped (the invariant `dropped-flag-unread`).
fn with_dropped_flags(read: impl FnOnce(&mut Emitter<'_>)) {
    let (mut out, mut cold) = (BlockOut::new(layout()), Colds::new());
    let mut x = emitter_in(&mut out, &mut cold);
    x.set_flags(FlagKind::Add, |_| ());
    x.keep = Keep {
        during: Flags::NONE,
        after: Flags::NONE,
    };
    x.clobbers_flags(|_| ());
    assert!(x.dropped());
    read(&mut x);
}

#[test]
#[should_panic(expected = "a flag that is read isn't dropped")]
fn a_store_of_a_dropped_flag_fails() {
    with_dropped_flags(|x| x.branch(CODE));
}

#[test]
#[should_panic(expected = "a flag that is read isn't dropped")]
fn a_read_of_a_dropped_carry_fails() {
    with_dropped_flags(|x| {
        x.carry();
    });
}

#[test]
#[should_panic(expected = "a flag that is read isn't dropped")]
fn a_dropped_carry_into_the_host_flags_fails() {
    with_dropped_flags(|x| x.clobbers_flags_with_carry(false, |_| ()));
}

#[test]
#[should_panic(expected = "a flag that is read isn't dropped")]
fn a_condition_of_a_dropped_flag_fails() {
    with_dropped_flags(|x| x.if_condition(Cond::new(0), |_| ()));
}

#[test]
#[should_panic(expected = "a flag that is read isn't dropped")]
fn a_join_with_a_dropped_flag_fails() {
    with_dropped_flags(|x| x.if_zero(Rd(R0), true, |_| ()));
}

// ---- shifts ----

/// LSLS, LSRS, and ASRS r0, r1, #n (T2, §C2.4.111, §C2.4.113, §C2.4.13) by 1 and 31: x86's own shift of a copy, whatever
/// lives behind it: C (ADCS r2, r3), every flag (the block's end), C and V (MOVS r2, #1), V (LSLS r2, r3, #1).
#[test]
fn a_flag_setting_shift_by_an_immediate_is_one_shift_of_a_copy() {
    for n in [1_u16, 31] {
        let amount = i8::try_from(n).unwrap();
        let shifts = [
            x64(|a| dynasm!(a ; .arch x64 ; shl Rd(R0.id()), amount)),
            x64(|a| dynasm!(a ; .arch x64 ; shr Rd(R0.id()), amount)),
            x64(|a| dynasm!(a ; .arch x64 ; sar Rd(R0.id()), amount)),
        ];
        let copy = x64(|a| mov(a, R0, R1));
        for (kind, shift) in (0..3_u16).zip(shifts) {
            let code = kind << 11 | n << 6 | 0x0008;
            for behind in [0x415A, NOP, 0x2201, 0x005A] {
                let part = instruction(&[code, behind, B_SELF], 0);
                let expected = [copy.clone(), shift.clone()].concat();
                assert_eq!(part, expected, "{code:04x} {behind:04x}");
            }
        }
    }
}

// ---- free flags ----

/// ADD.W r0, r1, r2, LSL #3 (T3, §C2.4.5) and its LSR and ASR: `shl`, `shr`, `sar` where no flag lives in EFLAGS alone,
/// also behind a setter whose flags die (LSLS r3, r1, #1 before another, V living in its word); BMI2's where one lives
/// there (ADDS r0, #1 before the block's end).
#[test]
fn a_shifted_operand_is_native_where_the_host_flags_are_free() {
    let n = 3_i8;
    let native = [
        x64(|a| dynasm!(a ; .arch x64 ; shl Rd(RAX.id()), n)),
        x64(|a| dynasm!(a ; .arch x64 ; shr Rd(RAX.id()), n)),
        x64(|a| dynasm!(a ; .arch x64 ; sar Rd(RAX.id()), n)),
    ];
    let (to, from, count) = (RAX.id(), R2.id(), 3);
    let bmi2 = [
        x64(|a| dynasm!(a ; .arch x64 ; shlx Rd(to), Rd(from), Rd(to))),
        x64(|a| dynasm!(a ; .arch x64 ; shrx Rd(to), Rd(from), Rd(to))),
        x64(|a| dynasm!(a ; .arch x64 ; sarx Rd(to), Rd(from), Rd(to))),
    ];
    let copy = x64(|a| mov(a, RAX, R2));
    let amount = x64(|a| dynasm!(a ; .arch x64 ; mov Rd(to), count));
    let add = x64(|a| dynasm!(a ; .arch x64 ; lea Rd(R0.id()), [Rq(R1.id()) + Rq(to)]));
    for (kind, (native, bmi2)) in (0..3_u16).zip(native.into_iter().zip(bmi2)) {
        let [hw1, hw2] = [0xEB01, 0x00C2 | kind << 4];
        let free = [copy.clone(), native, add.clone()].concat();
        assert_eq!(alone(&[hw1, hw2]), free, "{kind}");
        let dead = [0x004B, hw1, hw2, 0x004B, B_SELF];
        assert_eq!(instruction(&dead, 1), free, "{kind} behind dead flags");
        let part = instruction(&[ADDS, hw1, hw2, B_SELF], 1);
        assert_eq!(part, [amount.clone(), bmi2, add.clone()].concat(), "{kind}");
    }
}

/// LSR and ASR by 32 and ROR of an operand stay as they are: ADD.W r0, r1, r2 with each shift.
#[test]
fn a_shift_by_32_and_a_rotate_of_an_operand_stay() {
    let lsr = x64(|a| {
        let zero = 0;
        dynasm!(a ; .arch x64 ; mov Rd(RAX.id()), zero);
    });
    let asr = x64(|a| {
        let (to, n) = (RAX.id(), 31);
        dynasm!(a ; .arch x64 ; mov Rd(to), n ; sarx Rd(to), Rd(R2.id()), Rd(to));
    });
    let ror = x64(|a| {
        let n = 3_i8;
        dynasm!(a ; .arch x64 ; rorx Rd(RAX.id()), Rd(R2.id()), n);
    });
    for (hw2, expected) in [(0x0012, lsr), (0x0022, asr), (0x00F2, ror)] {
        let part = alone(&[0xEB01, hw2]);
        assert_eq!(part.get(..expected.len()), Some(&expected[..]), "{hw2:04x}");
    }
}

/// The product of R3 and R4 by `mulx`, its low word in `lo`.
fn mulx(lo: HostReg) -> Vec<u8> {
    x64(|a| {
        mov(a, RDX, R3);
        dynasm!(a ; .arch x64 ; mulx edx, Rd(lo.id()), Rd(R4.id()));
    })
}

/// The product of R3 and R4 by `imul`.
fn imul(lo: HostReg) -> Vec<u8> {
    x64(|a| {
        mov(a, lo, R3);
        dynasm!(a ; .arch x64 ; imul Rd(lo.id()), Rd(R4.id()));
    })
}

/// MLA and MLS r2, r3, r4, r5 (T1, §C2.4.117, §C2.4.118) and MUL.W r2, r3, r4 (T2, §C2.4.127): `imul` where no flag
/// lives in EFLAGS alone, `mulx` where one does (ADDS r0, #1 before the block's end).
#[test]
fn a_low_product_is_imul_where_the_host_flags_are_free() {
    let (lo, a5) = (RAX.id(), R5.id());
    let mla = x64(|a| {
        dynasm!(a ; .arch x64 ; lea Rd(lo), [Rq(lo) + Rq(a5)]);
        mov(a, R2, RAX);
    });
    let mls = x64(|a| {
        dynasm!(a ; .arch x64 ; not Rd(lo) ; lea Rd(lo), [Rq(lo) + Rq(a5) + 1]);
        mov(a, R2, RAX);
    });
    for (hw2, lo, rest) in [
        (0x5204, RAX, mla),
        (0x5214, RAX, mls),
        (0xF204, R2, Vec::new()),
    ] {
        let free = [imul(lo), rest.clone()].concat();
        assert_eq!(alone(&[0xFB03, hw2]), free, "{hw2:04x}");
        let dead = [0x004B, 0xFB03, hw2, 0x004B, B_SELF];
        assert_eq!(instruction(&dead, 1), free, "{hw2:04x} behind dead flags");
        let live = [mulx(lo), rest].concat();
        let part = instruction(&[ADDS, 0xFB03, hw2, B_SELF], 1);
        assert_eq!(part, live, "{hw2:04x} behind live flags");
    }
}

/// MULS r0, r1, r0 (T1), whose second operand is its destination, and MUL.W r0, r0, r1, whose first is: no copy. MULS
/// sets N and Z by `test`, and keeps C and V: behind ADDS r0, #1 it stores them, after `mulx`.
#[test]
fn a_product_into_an_operand_s_register_takes_no_copy() {
    let product = x64(|a| dynasm!(a ; .arch x64 ; imul Rd(R0.id()), Rd(R1.id())));
    let flags = x64(|a| test(a, R0));
    assert_eq!(alone(&[0x4348]), [product.clone(), flags.clone()].concat());
    assert_eq!(instruction(&[0x4348, CMP, B_SELF], 0), product);
    assert_eq!(alone(&[0xFB00, 0xF001]), product);
    let mulx = x64(|a| {
        mov(a, RDX, R1);
        dynasm!(a ; .arch x64 ; mulx edx, Rd(R0.id()), Rd(R0.id()));
    });
    let live = instruction(&[ADDS, 0x4348, NOP, B_SELF], 1);
    let kept = stores([false, false, true, true]);
    assert_eq!(live, [mulx, kept, flags].concat());
}

// ---- short encodings ----

/// `op r/m32, imm8` is `83 /digit ib`, sign-extended, `op r/m32, imm32` `81 /digit id`: ADD 0, OR 1, AND 4, SUB 5, XOR 6
/// (Intel SDM 325383, vol. 2, each instruction's opcode table); an immediate that fits takes the short one. ANDS.W,
/// BICS.W, ORRS.W, ORNS.W, EORS.W, ADDS.W, and SUBS.W of r1, which is edi (7), and a modified immediate, the result in r1.
#[test]
fn an_immediate_that_fits_takes_8_bits() {
    // BIC and ORN of 0x7F take the immediate NOT 0x7F, which is -128.
    for (hw1, hw2, digit, short) in [
        (0xF011, 0x017F, 4, 0x7F),
        (0xF031, 0x017F, 4, 0x80),
        (0xF051, 0x017F, 1, 0x7F),
        (0xF071, 0x017F, 1, 0x80),
        (0xF091, 0x017F, 6, 0x7F),
        (0xF111, 0x017F, 0, 0x7F),
        (0xF1B1, 0x017F, 5, 0x7F),
    ] {
        let modrm = 0xC0 | digit << 3 | 7;
        assert_eq!(alone(&[hw1, hw2]), [0x40, 0x83, modrm, short], "{hw1:04x}");
        // The same of 0x80, which doesn't fit, or of NOT 0x80.
        let [low, fill] = if short == 0x80 {
            [0x7F, 0xFF]
        } else {
            [0x80, 0]
        };
        let long = [0x40, 0x81, modrm, low, fill, fill, fill];
        assert_eq!(alone(&[hw1, hw2 + 1]), long, "{hw1:04x}");
    }
}

/// `cmp r32, imm8` is 83 /7 ib, `cmp r32, imm32` 81 /7 id (Intel SDM vol. 2, CMP); the short one has a REX prefix (41, REX.B) for r8 to r15 alone (Intel SDM vol. 2, §2.2.1.2): CMP r2, #5 of r8d, CMP
/// r6, #5 of ebx (3), and CMP.W r8, #5, which is in its state word, 32 bytes into the state, and loaded into eax (0).
#[test]
fn a_compare_has_a_prefix_only_where_its_register_needs_one() {
    assert_eq!(alone(&[0x2A05]), [0x41, 0x83, 0xF8, 0x05]);
    assert_eq!(alone(&[0x2E05]), [0x83, 0xFB, 0x05]);
    assert_eq!(alone(&[0x2E7F]), [0x83, 0xFB, 0x7F]);
    assert_eq!(alone(&[0x2E80]), [0x40, 0x81, 0xFB, 0x80, 0, 0, 0]);
    // CMP.W r2, #0xFF00FF00 (T2).
    let long = [0x41, 0x81, 0xF8, 0x00, 0xFF, 0x00, 0xFF];
    assert_eq!(alone(&[0xF1B2, 0x2FFF]), long);
    // `mov eax, [r14 + 32]`: REX.B, 8B /r, ModRM of mod 1 (disp8) and rm 6.
    let r8 = [0x41, 0x8B, 0x46, 0x20, 0x83, 0xF8, 0x05];
    assert_eq!(alone(&[0xF1B8, 0x0F05]), r8);
}

/// `lea r32, [r64 + disp8]` is 8D /r of mod 1, `disp32` of mod 2 (Intel SDM vol. 2, table 2-2): ADD.W and SUB.W r0, r1, #n
/// (T3), which set no flag, from rdi (a SIB byte, 27: base 7 and no index) into esi (reg 6).
#[test]
fn a_displacement_of_lea_that_fits_takes_8_bits() {
    for (code, expected) in [
        ([0xF101, 0x007F], &[0x40, 0x8D, 0x74, 0x27, 0x7F][..]),
        ([0xF101, 0x0080], &[0x40, 0x8D, 0xB4, 0x27, 0x80, 0, 0, 0]),
        ([0xF1A1, 0x0080], &[0x40, 0x8D, 0x74, 0x27, 0x80]),
        (
            [0xF1A1, 0x0081],
            &[0x40, 0x8D, 0xB4, 0x27, 0x7F, 0xFF, 0xFF, 0xFF],
        ),
    ] {
        assert_eq!(alone(&code), expected, "{code:04x?}");
    }
}

/// R8 to R12 are loaded and stored by an 8-bit displacement: MOV r0, r12 and MOV r12, r0 (T1, §C2.4.120), R12 at byte 48 of
/// the state: 8B /r and 89 /r of mod 1 and rm 6 (r14, REX.B), through eax (0).
#[test]
fn a_register_of_the_state_takes_an_8_bit_displacement() {
    assert_eq!(alone(&[0x4660])[..4], [0x41, 0x8B, 0x46, 48]);
    let store = alone(&[0x4684]);
    assert!(store.ends_with(&[0x41, 0x89, 0x46, 48]), "{store:02x?}");
}
