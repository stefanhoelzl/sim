//! The flag words (N, Z, C, V, Q, GE) read and written as bytes alone (specs/planned/vectors-and-speed/byte-flags.md):
//! the code of each form, every access of the code of every encoding's samples, and the one module that names their
//! offsets. The expected code is written with the offsets of the state's fields, taken here from the state itself.

use core::mem::offset_of;
use core::num::NonZeroUsize;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;

use dynasmrt::{DynasmApi as _, dynasm};
use sim::memory::{Code, Fault, Width};

use super::{
    Access, AddressSpaceBuilder, BlockKey, BlockOut, CODE, Colds, Flags, HostReg, RAX, RCX,
    Translate, X64, emit_at, emitter_in, holds, instances, isa, layout, x64,
};
use crate::__private::with_block_cap;
use crate::translate::decode;
use crate::{Armv8m, Armv8mState};

/// The displacements of the flag words from the state register.
const N: i32 = BlockOut::field(offset_of!(Armv8mState, n));
const Z: i32 = BlockOut::field(offset_of!(Armv8mState, z));
const C: i32 = BlockOut::field(offset_of!(Armv8mState, c));
const V: i32 = BlockOut::field(offset_of!(Armv8mState, v));
const Q: i32 = BlockOut::field(offset_of!(Armv8mState, q));
const GE: i32 = BlockOut::field(offset_of!(Armv8mState, ge));
const ALL: [i32; 6] = [N, Z, C, V, Q, GE];

/// The code of the instruction `hw1:hw2` (`hw2` 0 for a 16-bit one) at a block's start with ITSTATE `itstate`, every flag
/// live after it.
fn code_at(hw1: u16, hw2: u16, itstate: u8) -> Vec<u8> {
    let Ok(instance) = decode(hw1, hw2) else {
        panic!("{hw1:04x} {hw2:04x} decodes");
    };
    emit_at(&instance, Flags::ALL, itstate, layout()).1
}

fn code(hw1: u16, hw2: u16) -> Vec<u8> {
    code_at(hw1, hw2, 0)
}

/// `movzx d, BYTE [at]`.
fn movzx(a: &mut X64, d: HostReg, at: i32) {
    dynasm!(a ; .arch x64 ; movzx Rd(d.id()), BYTE [r14 + at]);
}

/// `mov BYTE [at], value`.
fn mov_constant(at: i32, value: i8) -> Vec<u8> {
    x64(|a| dynasm!(a ; .arch x64 ; mov BYTE [r14 + at], value))
}

/// `mov BYTE [at], s`.
fn mov_low(a: &mut X64, at: i32, s: HostReg) {
    dynasm!(a ; .arch x64 ; mov BYTE [r14 + at], Rb(s.id()));
}

fn count(code: &[u8], needle: &[u8]) -> usize {
    code.windows(needle.len()).filter(|w| *w == needle).count()
}

fn assert_starts(code: &[u8], head: &[u8], what: &str) {
    assert_eq!(code.get(..head.len()), Some(head), "{what}: {code:02x?}");
}

/// The code of each test, in the order of the conditions' pairs, and whether ZF set after it says that the first
/// condition of the pair holds.
fn tests() -> [(Vec<u8>, bool); 7] {
    let flag = |at: i32| x64(|a| dynasm!(a ; .arch x64 ; cmp BYTE [r14 + at], 0));
    let hi = x64(|a| {
        movzx(a, RAX, C);
        movzx(a, RCX, Z);
        dynasm!(a ; .arch x64 ; xor ecx, 1 ; and eax, ecx);
    });
    let ge = x64(|a| {
        movzx(a, RAX, N);
        dynasm!(a ; .arch x64 ; xor al, BYTE [r14 + V]);
    });
    let gt = x64(|a| {
        movzx(a, RAX, N);
        dynasm!(a ; .arch x64 ; xor al, BYTE [r14 + V] ; or al, BYTE [r14 + Z]);
    });
    [
        (flag(Z), false),
        (flag(C), false),
        (flag(N), false),
        (flag(V), false),
        (hi, false),
        (ge, true),
        (gt, true),
    ]
}

/// `MOVEQ r0, #1` (T1, §C2.4.119) and the same with the other conditions, the last of an IT block, the flags in their
/// words: the test reads each flag's byte, then jumps past the move.
#[test]
fn a_condition_reads_bytes() {
    let tests = tests();
    for (cond, (test, zero_holds)) in (0..14_u8).map(|c| (c, &tests[usize::from(c / 2)])) {
        // `jz` is 0F 84, `jnz` 0F 85: past the body where the condition fails.
        let fails_on_zero = *zero_holds == (cond % 2 == 1);
        let jump = [0x0F, if fails_on_zero { 0x84 } else { 0x85 }];
        let head = [&test[..], &jump].concat();
        let code = code_at(0x2001, 0, cond << 4 | 8);
        assert_starts(&code, &head, &format!("condition {cond}"));
    }
}

/// `ADCS r0, r1` (T1, §C2.4.2) takes C into CF, `SBCS r0, r1` (T1, §C2.4.174) NOT C, which the compare gives.
#[test]
fn a_carry_in_compares_a_byte() {
    let compare = x64(|a| dynasm!(a ; .arch x64 ; cmp BYTE [r14 + C], 1));
    let complement = x64(|a| dynasm!(a ; .arch x64 ; cmc));
    let adc = code(0x4148, 0);
    assert_starts(&adc, &[&compare[..], &complement].concat(), "ADCS");
    let sbc = code(0x4188, 0);
    assert_starts(&sbc, &compare, "SBCS");
    assert_ne!(sbc[compare.len()], complement[0], "{sbc:02x?}");
}

#[test]
fn a_carry_value_is_a_byte_zero_extended() {
    let (mut out, mut cold) = (BlockOut::new(layout()), Colds::new());
    let mut x = emitter_in(&mut out, &mut cold);
    x.carry();
    let code: Vec<u8> = x.into_out().finish().unwrap().collect();
    assert_starts(&code, &x64(|a| movzx(a, RAX, C)), "carry");
}

/// `MOVS r0, #0` and `MOVS r0, #1` (T1, §C2.4.119) and `MOVS.W r0, #0x80000000` (T2), whose carry is 1: the block's end
/// stores the constant flags.
#[test]
fn a_constant_flag_is_a_byte() {
    for (hw1, hw2, stores) in [
        (0x2000, 0, &[(N, 0), (Z, 1)][..]),
        (0x2001, 0, &[(N, 0), (Z, 0)]),
        (0xF05F, 0x4000, &[(N, 1), (Z, 0), (C, 1)]),
    ] {
        let expected: Vec<u8> = stores
            .iter()
            .flat_map(|&(at, value)| mov_constant(at, value))
            .collect();
        let code = code(hw1, hw2);
        assert!(holds(&code, &expected), "{hw1:04x} {hw2:04x}: {code:02x?}");
    }
}

/// `LSLS r0, r1, #1` (T2, §C2.4.111): bit 31 of r1 into C's byte; N and Z by the block's end.
#[test]
fn a_flag_of_the_host_is_stored_as_a_byte() {
    let code = code(0x0048, 0);
    let carry = x64(|a| dynasm!(a ; .arch x64 ; setc BYTE [r14 + C]));
    let result = x64(|a| dynasm!(a ; .arch x64 ; sets BYTE [r14 + N] ; setz BYTE [r14 + Z]));
    assert!(holds(&code, &carry) && holds(&code, &result), "{code:02x?}");
}

/// `MRS r0, APSR` (T1, §C2.4.125) with the DSP extension.
#[test]
fn mrs_reads_bytes() {
    let words = [(N, 31), (Z, 30), (C, 29), (V, 28), (Q, 27), (GE, 16)];
    let (rax, rcx) = (RAX.id(), RCX.id());
    let head = x64(|a| {
        dynasm!(a ; .arch x64 ; mov Rd(rax), 0);
        for (at, bit) in words {
            movzx(a, RCX, at);
            dynasm!(a ; .arch x64 ; shl Rd(rcx), bit ; or Rd(rax), Rd(rcx));
        }
    });
    assert_starts(&code(0xF3EF, 0x8000), &head, "MRS");
}

/// `MSR APSR_nzcvqg, r0` (T1, §C2.4.126) with the DSP extension.
#[test]
fn msr_writes_bytes() {
    let code = code(0xF380, 0x8C00);
    let (rax, rcx) = (RAX.id(), RCX.id());
    let ge = x64(|a| {
        dynasm!(a ; .arch x64 ; and Rd(rcx), 0xF);
        mov_low(a, GE, RCX);
    });
    assert!(holds(&code, &ge), "{code:02x?}");
    let flags = x64(|a| {
        for (at, bit) in [(N, 31), (Z, 30), (C, 29), (V, 28), (Q, 27)] {
            dynasm!(a
                ; .arch x64
                ; mov Rd(rcx), Rd(rax) ; shr Rd(rcx), bit ; and Rd(rcx), 1
            );
            mov_low(a, at, RCX);
        }
    });
    assert!(holds(&code, &flags), "{code:02x?}");
}

/// `SEL r0, r1, r2` (T1, §C2.4.178) reads GE's byte, `SADD8 r0, r1, r2` (T1, §C2.4.172) writes it.
#[test]
fn ge_is_a_byte() {
    let sel = x64(|a| movzx(a, RCX, GE));
    assert_starts(&code(0xFAA1, 0xF082), &sel, "SEL");
    let code = code(0xFA81, 0xF002);
    let sadd8 = x64(|a| {
        dynasm!(a ; .arch x64 ; and Rd(RAX.id()), 0xF);
        mov_low(a, GE, RAX);
    });
    assert!(holds(&code, &sadd8), "{code:02x?}");
}

/// Each instruction that sets Q, at each of its saturations.
#[test]
fn the_sticky_q_is_a_byte() {
    for (name, hw1, hw2, times) in [
        ("QADD r0, r1, r2 (T1, §C2.4.149)", 0xFA82, 0xF081, 1),
        ("QDADD r0, r1, r2 (T1, §C2.4.153)", 0xFA82, 0xF091, 2),
        ("SSAT r0, #8, r1 (T1, §C2.4.209)", 0xF301, 0x0007, 1),
        ("SSAT16 r0, #8, r1 (T1, §C2.4.210)", 0xF321, 0x0007, 2),
        ("SMLABB r0, r1, r2, r3 (T1, §C2.4.187)", 0xFB11, 0x3002, 1),
        ("SMLAWB r0, r1, r2, r3 (T1, §C2.4.192)", 0xFB31, 0x3002, 1),
        ("SMUAD r0, r1, r2 (T1, §C2.4.198)", 0xFB21, 0xF002, 1),
        ("SMLAD r0, r1, r2, r3 (T1, §C2.4.188)", 0xFB21, 0x3002, 1),
    ] {
        let code = code(hw1, hw2);
        let found = count(&code, &mov_constant(Q, 1));
        assert_eq!(found, times, "{name}: {code:02x?}");
    }
}

/// The accesses in `code` of the bytes of the flag words: each its displacement, and whether it is of one byte.
///
/// The emitters' displacements are of 32 bits, so an access of `[r14 + at]` is a `ModRM` byte of mod 2 and rm 6, its
/// prefix with B set, and `at`; the opcode, one byte or 0F and one, is between the two. An access through rsi (R0) differs
/// by a REX prefix with B clear alone. Any other code before the `ModRM` byte, as a VEX prefix, counts as a wide access.
fn accesses(code: &[u8]) -> Vec<(i32, bool)> {
    // Two bytes in front, for the code's head: an opcode needs none before it.
    let code = [&[0x90; 2], code].concat();
    let rex_b = |byte: u8| byte & 0xF1 == 0x41;
    let rex_rsi = |byte: u8| byte & 0xF1 == 0x40;
    (3..code.len().saturating_sub(4))
        .filter(|&i| code[i] & 0xC7 == 0x86)
        .filter_map(|i| {
            let at = i32::from_le_bytes([code[i + 1], code[i + 2], code[i + 3], code[i + 4]]);
            let byte = match (code[i - 3], code[i - 2], code[i - 1]) {
                // setcc, movzx r32 of r/m8.
                (rex, 0x0F, op) if rex_b(rex) => matches!(op, 0x90..=0x9F | 0xB6),
                // cmp r/m8 and imm8; mov r/m8 and imm8; mov r/m8, r8; mov, xor, or of r8 and r/m8.
                (_, rex, op) if rex_b(rex) => {
                    matches!(op, 0x80 | 0xC6 | 0x88 | 0x8A | 0x32 | 0x0A)
                }
                (rex, 0x0F, _) | (_, rex, _) if rex_rsi(rex) => return None,
                _ => false,
            };
            (N..GE + 4).contains(&at).then_some((at, byte))
        })
        .collect()
}

/// Every access of a flag word by the code of one in 8 of the samples of each encoding, outside an IT block and under a
/// condition, another for each sample, every flag live after it, is of its byte alone; each word is accessed.
#[test]
fn no_code_accesses_a_flag_word_but_by_its_byte() {
    let mut seen = BTreeSet::new();
    let conditions = (0..14_u8).cycle().map(|cond| cond << 4 | 8);
    for ((name, instance), last) in instances().into_iter().step_by(8).zip(conditions) {
        for itstate in [0, last] {
            let (_, code) = emit_at(&instance, Flags::ALL, itstate, layout());
            let found = accesses(&code);
            let wide = found.iter().find(|(at, byte)| !byte || !ALL.contains(at));
            assert_eq!(wide, None, "{name} at ITSTATE {itstate:#04x}: {code:02x?}");
            seen.extend(found.into_iter().map(|(at, _)| at));
        }
    }
    assert_eq!(seen, ALL.into());
}

/// The fields of the `offset_of!` in the Rust file `source`.
fn offsets_taken(source: &str) -> impl Iterator<Item = &str> {
    source.split("offset_of!").skip(1).filter_map(|rest| {
        let arguments = rest.trim_start().strip_prefix('(')?.split(')').next()?;
        arguments.rsplit(',').next().map(str::trim)
    })
}

/// The Rust files below `dir`, each its name and its text, but those of a directory of tests.
fn sources(dir: &Path, into: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if path.is_dir() {
            if name != "tests" {
                sources(&path, into);
            }
        } else {
            into.push((name.to_owned(), std::fs::read_to_string(&path).unwrap()));
        }
    }
}

/// The offset of each flag word is taken once, in the module of the flag words: no other code can access one.
#[test]
fn one_module_takes_the_offsets_of_the_flag_words() {
    let mut files = Vec::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    sources(&root, &mut files);
    let mut taken: Vec<(&str, &str)> = files
        .iter()
        .flat_map(|(name, text)| offsets_taken(text).map(move |field| (name.as_str(), field)))
        .filter(|(_, field)| ["n", "z", "c", "v", "q", "ge"].contains(field))
        .collect();
    taken.sort_unstable();
    let expected = ["c", "ge", "n", "q", "v", "z"].map(|field| ("flag_word.rs", field));
    assert_eq!(taken, expected);
}

/// A code memory that records the addresses of its fetches.
struct Recorder<C> {
    code: C,
    fetched: RefCell<Vec<u32>>,
}

impl<C: Code> Code for Recorder<C> {
    fn fetch(&self, addr: u32, width: Width) -> Result<u32, Fault> {
        self.fetched.borrow_mut().push(addr);
        self.code.fetch(addr, width)
    }
}

/// `ADDS r0, #1` (T2, §C2.4.5), `ADD.W r0, r0, #1` (T3), `ADDS r0, #1`, `CMP r0, #0` (T1, §C2.4.40), `B .` (T2,
/// §C2.4.19), and the offset after each.
const PROGRAM: [u16; 6] = [0x3001, 0xF100, 0x0001, 0x3001, 0x2800, 0xE7FE];
const ENDS: [u32; 5] = [2, 6, 8, 10, 12];

/// The ISA with blocks of at most `cap` instructions.
fn capped(cap: usize) -> Armv8m {
    with_block_cap(isa(), NonZeroUsize::new(cap).unwrap()).unwrap()
}

/// The code of the block of `PROGRAM`, or of its first `count` instructions, and the bytes its translation fetched.
fn fetched(isa: &Armv8m, count: Option<usize>) -> (Vec<u8>, u32) {
    let bytes = PROGRAM.iter().flat_map(|h| h.to_le_bytes()).collect();
    let mut builder = AddressSpaceBuilder::new();
    builder.region(CODE, Access::ReadOnly, bytes).unwrap();
    let recorder = Recorder {
        code: builder.build(),
        fetched: RefCell::default(),
    };
    let key = BlockKey {
        pc: CODE,
        word: 1 << 8,
    };
    let mut out = BlockOut::new(layout());
    match count.and_then(NonZeroUsize::new) {
        None => isa.translate(&recorder, key, &mut out),
        Some(count) => isa.translate_first(&recorder, key, count, &mut out),
    }
    .unwrap();
    let addresses = recorder.fetched.into_inner();
    let end = addresses.last().unwrap() + 2 - CODE;
    let halfwords: Vec<u32> = (0..end).step_by(2).map(|at| CODE + at).collect();
    assert_eq!(addresses, halfwords);
    (out.finish().unwrap().collect(), end)
}

/// The block of a stop fetches no instruction past its count, and is the block of that cap.
#[test]
fn the_block_of_a_stop_is_formed_as_far_as_it_is_cut() {
    for (count, end) in (1..).zip(ENDS.into_iter().chain([12])) {
        let (code, fetched_end) = fetched(&isa(), Some(count));
        assert_eq!(fetched_end, end, "{count}");
        assert_eq!(code, fetched(&capped(count), None).0, "{count}");
    }
}

/// The block of a stop is no longer than the cap.
#[test]
fn the_block_of_a_stop_keeps_to_the_cap() {
    for (cap, end) in (1..).zip(ENDS) {
        let block = fetched(&capped(cap), None);
        assert_eq!(block.1, end, "{cap}");
        assert_eq!(fetched(&capped(cap), Some(6)), block, "{cap}");
    }
}
