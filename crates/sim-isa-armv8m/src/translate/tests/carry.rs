//! The carry kept across a flag-clobbering scope (specs/planned/lean-code/flags-in-registers.md): where C is the only flag
//! to keep that is only in CF and a scratch register is free, the scope saves it in that register's low byte before its
//! body and puts it back into CF after it; else it stores the flags as before. Each instruction's code is read between the
//! boundaries of its block; the encoder's `mov` (minimal-encodings.md) takes a REX prefix only where a register needs
//! one, and dynasm's dynamic registers give every other instruction one.

use core::mem::offset_of;

use dynasmrt::{DynasmApi as _, DynasmLabelApi as _, dynasm};
use sim::{BlockKey, BlockOut, HostReg, Translate as _};

use super::{CODE, RAX, RCX, RDX, Recorder, chip, holds, isa, layout, x64};
use crate::Armv8mState;

/// `B .` (T2, §C2.4.19), which ends each program.
const B_SELF: u16 = 0xE7FE;

/// ADDS r0, #1 (T2, §C2.4.5) and SUBS r0, #1 (T2, §C2.4.250), which write every flag, C normal and inverted in CF; CMP
/// r0, #0 (T1, §C2.4.40), which overwrites them.
const ADDS: u16 = 0x3001;
const SUBS: u16 = 0x3801;
const CMP: u16 = 0x2800;

/// ORR.W r3, r1, r2 (T2, §C2.4.135), which writes no flag: `mov r9d, edi ; or r9d, r8d`, no scratch register.
const ORR: [u16; 2] = [0xEA41, 0x0302];

/// ORR.W r3, r1, r8: R8 is loaded into rax, the first scratch register.
const ORR_R8: [u16; 2] = [0xEA41, 0x0308];

/// UDIV r3, r1, r2 (T1, §C2.4.260): its code holds rax, rcx, and rdx.
const UDIV: [u16; 2] = [0xFBB1, 0xF3F2];

/// ADCS r4, r0 (T1, §C2.4.2): `adc r10d, esi`.
const ADCS: u16 = 0x4144;

/// R0, R1, R2, R3, and R4 in the register map.
const R0: HostReg = HostReg::Rsi;
const R1: HostReg = HostReg::Rdi;
const R2: HostReg = HostReg::R8;
const R3: HostReg = HostReg::R9;
const R4: HostReg = HostReg::R10;

/// The code of each instruction of the block of `code`, that of the last one with the block's exits.
fn instructions(code: &[u16]) -> Vec<Vec<u8>> {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(0x1000, 0);
    let space = chip(bytes, Vec::new());
    let mut out = BlockOut::new(layout());
    let key = BlockKey {
        pc: CODE,
        word: 1 << 8,
    };
    isa()
        .translate(&mut Recorder::new(&space), key, &mut out)
        .expect("the block translates");
    let mut starts = vec![out.entry() as usize];
    starts.extend(out.boundaries().iter().map(|b| b.code as usize));
    let code: Vec<u8> = out.finish().expect("the block's code assembles").collect();
    starts.push(code.len());
    starts
        .windows(2)
        .map(|w| code[w[0]..w[1]].to_vec())
        .collect()
}

/// The displacement of C's state word.
fn c_word() -> i8 {
    i8::try_from(offset_of!(Armv8mState, c)).expect("C's offset fits 8 bits")
}

/// `setc BYTE [r14 + c]`: C, normal in CF, into its word.
fn store_c() -> Vec<u8> {
    let c = c_word();
    x64(|a| dynasm!(a ; .arch x64 ; setc BYTE [BYTE r14 + c]))
}

/// `cmp BYTE [r14 + c], 1`: C from its word into CF, inverted.
fn load_c() -> Vec<u8> {
    let c = c_word();
    x64(|a| dynasm!(a ; .arch x64 ; cmp BYTE [BYTE r14 + c], 1))
}

/// `setc` (or `setnc` if `inverted`) into the low byte of `s`, the scope's `body`, and `bt s, 0`.
fn saved(s: HostReg, inverted: bool, body: &[u8]) -> Vec<u8> {
    let save = if inverted {
        x64(|a| dynasm!(a ; .arch x64 ; setnc Rb(s.id())))
    } else {
        x64(|a| dynasm!(a ; .arch x64 ; setc Rb(s.id())))
    };
    let restore = x64(|a| dynasm!(a ; .arch x64 ; bt Rd(s.id()), 0));
    [save, body.to_vec(), restore].concat()
}

/// `mov r9d, edi ; or r9d, r8d`: ORR.W r3, r1, r2.
fn orr() -> Vec<u8> {
    x64(|a| {
        dynasm!(a ; .arch x64
            ; mov Rd(R3.id()), Rd(R1.id())
            ; or Rd(R3.id()), Rd(R2.id())
        );
    })
}

/// `adc r10d, esi`: ADCS r4, r0.
fn adc() -> Vec<u8> {
    x64(|a| dynasm!(a ; .arch x64 ; adc Rd(R4.id()), Rd(R0.id())))
}

/// ADDS; ORR.W; ADCS; CMP: the ORR saves C in al and puts it back into CF, stores no flag; the ADCS loads none.
#[test]
fn a_carry_across_a_logic_instruction_stays_in_a_scratch_byte() {
    let parts = instructions(&[ADDS, ORR[0], ORR[1], ADCS, CMP, B_SELF]);
    assert_eq!(parts[1], saved(RAX, false, &orr()));
    assert!(!holds(&parts[1], &store_c()), "{:02x?}", parts[1]);
    assert_eq!(parts[2], adc());
}

/// ADDS; ORR.W r3, r1, r8; ADCS: R8's load holds rax, the save takes cl.
#[test]
fn the_save_takes_a_scratch_register_the_scope_does_not_hold() {
    let parts = instructions(&[ADDS, ORR_R8[0], ORR_R8[1], ADCS, CMP, B_SELF]);
    let r8_word =
        i8::try_from(offset_of!(Armv8mState, r) + 4 * 8).expect("R8's offset fits 8 bits");
    let body = x64(|a| {
        dynasm!(a ; .arch x64
            ; mov Rd(RAX.id()), DWORD [BYTE r14 + r8_word]
            ; setc Rb(RCX.id())
            ; mov Rd(R3.id()), Rd(R1.id())
            ; or Rd(R3.id()), Rd(RAX.id())
            ; bt Rd(RCX.id()), 0
        );
    });
    assert_eq!(parts[1], body);
    assert_eq!(parts[2], adc());
}

/// SUBS; ORR.W; ADCS: CF holds NOT C, the save `setnc`; after it CF holds C, and ADCS takes it without `cmc`.
#[test]
fn an_inverted_carry_is_saved_as_c() {
    let parts = instructions(&[SUBS, ORR[0], ORR[1], ADCS, CMP, B_SELF]);
    assert_eq!(parts[1], saved(RAX, true, &orr()));
    assert_eq!(parts[2], adc());
}

/// ADDS; UDIV; ADCS: the divide holds every scratch register, C is stored before it as before and loaded by the ADCS.
#[test]
fn a_scope_with_no_free_scratch_register_stores_the_carry() {
    let parts = instructions(&[ADDS, UDIV[0], UDIV[1], ADCS, CMP, B_SELF]);
    assert!(holds(&parts[1], &store_c()), "{:02x?}", parts[1]);
    let cmc = x64(|a| dynasm!(a ; .arch x64 ; cmc));
    assert_eq!(parts[2], [load_c(), cmc, adc()].concat());
}

/// ADDS; ORR.W; B .: every flag lives at the block's end, so N, Z, and V are kept too: the ORR stores them all as before
/// and saves nothing.
#[test]
fn a_scope_that_keeps_another_flag_stores_them_all() {
    let parts = instructions(&[ADDS, ORR[0], ORR[1], B_SELF]);
    let stores = x64(|a| {
        let at = |offset: usize| i8::try_from(offset).expect("a flag's offset fits 8 bits");
        let (n, z, c, v) = (
            at(offset_of!(Armv8mState, n)),
            at(offset_of!(Armv8mState, z)),
            at(offset_of!(Armv8mState, c)),
            at(offset_of!(Armv8mState, v)),
        );
        dynasm!(a ; .arch x64
            ; sets BYTE [BYTE r14 + n]
            ; setz BYTE [BYTE r14 + z]
            ; setc BYTE [BYTE r14 + c]
            ; seto BYTE [BYTE r14 + v]
        );
    });
    assert_eq!(parts[1], [stores, orr()].concat());
}

/// ADDS; ADC.W r1, r1, r0 (T2), which writes no flag; ADCS r4, r0 reads the same C: the ADC.W's scope saves it in al
/// around its own `adc`, which takes it from CF.
#[test]
fn an_adc_that_sets_no_flag_saves_the_carry_it_reads() {
    let parts = instructions(&[ADDS, 0xEB41, 0x0100, ADCS, CMP, B_SELF]);
    let body = x64(|a| dynasm!(a ; .arch x64 ; adc Rd(R1.id()), Rd(R0.id())));
    assert_eq!(parts[1], saved(RAX, false, &body));
    assert_eq!(parts[2], adc());
}

/// ADDS; LSL.W r3, r1, r2 (T2, §C2.4.112), which writes no flag; ADCS: the shift's code takes eax for the value and ecx
/// for the amount and names both by number, so the save takes dl and puts it back with `bt edx, 0`.
#[test]
fn a_shift_by_a_register_saves_the_carry_in_dl() {
    let parts = instructions(&[ADDS, 0xFA01, 0xF302, ADCS, CMP, B_SELF]);
    let edx = RDX.id();
    let expected = x64(|a| {
        a.extend(&[super::mov(RAX, R1), super::mov(RCX, R2)].concat());
        dynasm!(a ; .arch x64
            ; movzx ecx, cl
            ; setc Rb(edx)
            ; cmp ecx, 32 ; jb >shift ; xor eax, eax ; jmp >done ; shift: ; shl eax, cl ; done:
            ; bt Rd(edx), 0
        );
        a.extend(&super::mov(R3, RAX));
    });
    assert_eq!(parts[1], expected, "{:02x?}", parts[1]);
    assert_eq!(parts[2], adc());
}
