//! The rules, one per encoding of the decode tables, in the tables' order, each from its instruction's section of
//! DDI0553 rB.z §C2.4 (its encoding diagram, "Decode for this encoding", and the UNPREDICTABLE lines of its operation)
//! for a PE without the Security Extension and the FPU. Register letters: `d` `n` `m` `t` `T` (`Rt2`) `a` (`Ra`) `l`
//! (`RdLo`) `h` (`RdHi`) `s` (`Rs`); `c` a condition; `y` a shift type with its amount `i` (`DecodeImmShift`); `i` a
//! modified immediate where the section calls `T32ExpandImm`; `r` a register list.

use super::{
    Corner, Fields, Kind, LIST, MOD, Monitor, PLAIN, Reads, Roles, Rule, Ruling, SHIFT, Sets,
    always, bad, count, every_case, is, pc, r, sp,
};
use crate::cases::condition_passed;
use crate::format::{Exception, State};
use crate::plan::values::{
    BITS, BOUNDED, DIVISION, HALVES, IMMEDIATE, LANES, RELATIVE, SATURATING, STATUS,
};

/// BKPT with halting debug and `DebugMonitor` off escalates to a `HardFault` with HFSR.DEBUGEVT, which format 3
/// records as raised: `bkpt`. Unicorn gives it; QEMU raises a FORCED `HardFault`.
const BKPT: Ruling = Ruling {
    sets: Sets::Raises(&Exception::Bkpt),
    reason: "DDI0553 rB.z §B13.4.1 RDVCR: with halting debug and DebugMonitor off, BKPT escalates to a HardFault \
             with HFSR.DEBUGEVT",
    when: every_case,
};

/// A store with the pc as its base, of the words the rules let stand: no UNPREDICTABLE Rt or Rm, no writeback.
const PC_BASE: Ruling = Ruling {
    sets: Sets::Raises(&Exception::UndefInstr),
    reason: "DDI0553 rB.z §C2.4.224-236: \"if Rn == '1111' then UNDEFINED\"",
    when: |f, s| pc(f, "n") && condition_passed(s.xpsr),
};

/// An access whose address must be a multiple of 4 and isn't: the alignment check comes before the access, and before
/// a store-exclusive's check of the monitor.
const UNALIGNED: Ruling = Ruling {
    sets: Sets::Raises(&Exception::Unaligned),
    reason: "DDI0553 rB.z §B7.6 p.228 RCWNS, §E2.1.294 p.2041, §E2.1.125 p.1976: the alignment check comes before the \
             access, and before a store-exclusive's check of the monitor",
    when: |f, s| !base_is_multiple(f, s, 4) && condition_passed(s.xpsr),
};

/// [`UNALIGNED`] of a halfword.
const UNALIGNED_HALFWORD: Ruling = Ruling {
    when: |f, s| !base_is_multiple(f, s, 2) && condition_passed(s.xpsr),
    ..UNALIGNED
};

/// [`UNALIGNED`] of the dual loads and stores, but of their words that are the exclusives' space.
const UNALIGNED_DUAL: Ruling = Ruling {
    when: |f, s| !not_dual(f) && (UNALIGNED.when)(f, s),
    ..UNALIGNED
};

/// A dual load or store's word of P 0 and W 0 whose sz, bits 5:4 of the second halfword, is 11: the exclusives' and
/// the acquires' space has no instruction of sz 11, so the word is UNDEFINED.
const DUAL_UNDEFINED: Ruling = Ruling {
    sets: Sets::Raises(&Exception::UndefInstr),
    reason: "DDI0553 rB.z §C2.3.2.2.2-3 p.506-507: the load/store exclusive and load-acquire/store-release group has \
             no instruction of sz 11",
    when: |f, s| not_dual(f) && f.get('i') >> 4 & 3 == 3 && condition_passed(s.xpsr),
};

/// YIELD, executed or skipped, only moves the pc on. QEMU 11's single step of it runs the next instruction too; Unicorn's
/// doesn't.
const NO_OPERATION: Ruling = Ruling {
    sets: Sets::Completes,
    reason: "DDI0553 rB.z §C2.4.493 p.1440: \"This is a NOP-compatible hint\"",
    when: every_case,
};

/// PLD and PLDW, executed or skipped, only move the pc on: their operation is `if is_pldw then
/// Hint_PreloadDataForWrite(address); else Hint_PreloadData(address);`, which writes no register, flag, or pc, and "The
/// effect of a PLD or PLDW is IMPLEMENTATION DEFINED" is the memory system's. QEMU 11 jumps to 0 on PLDW; Unicorn doesn't.
const PRELOAD: Ruling = Ruling {
    sets: Sets::Completes,
    reason: "DDI0553 rB.z §C2.4.140 p.789, §C2.4.141 p.790: \"if is_pldw then Hint_PreloadDataForWrite(address); else \
             Hint_PreloadData(address);\"",
    when: every_case,
};

/// A PLDW with Rn 15: PLD (literal)'s encoding with its bit 21, a (0), set.
fn pldw_literal(f: Fields) -> bool {
    is(f, 'W', 1) && pc(f, "n")
}

/// SMLAD's and SMLADX's products of 2^30 each, whose sum doesn't fit 32 bits but does with an Ra of -2^31: no Q [DDI0553 rB.z
/// §C2.4.188 p.854].
const CANCELLED: Corner = [('n', 0x8000_8000), ('m', 0x8000_8000), ('a', 0x8000_0000)];

/// SMLAD and SMLADX set Q where the sum of both products and Ra doesn't fit 32 bits, not where a part of it doesn't. QEMU
/// 11 does, Unicorn (QEMU 5) adds the products in 32 bits.
const SMLAD_Q: Ruling = Ruling {
    sets: Sets::Q(|f, s| {
        let [n, mut m, a] = ['n', 'm', 'a'].map(|c| s.regs[f.get(c) as usize]);
        if f.get('M') == 1 {
            m = m.rotate_right(16);
        }
        let product = |at: u32| {
            let half = |v: u32| i64::from((v >> at) & 0xFFFF) << 48 >> 48;
            half(n) * half(m)
        };
        let signed = i64::from(a) << 32 >> 32;
        let sum = product(0) + product(16) + signed;
        s.xpsr >> 27 & 1 == 1 || i32::try_from(sum).is_err()
    }),
    reason: "DDI0553 rB.z §C2.4.188 p.854: \"result = product1 + product2 + SInt(R[a])\", \"if result != \
             SInt(result[31:0])\" then APSR.Q is 1",
    when: |_, s| condition_passed(s.xpsr),
};

/// Whether the base `n` is a multiple of `size`, and so the address: the offsets are multiples of it.
fn base_is_multiple(f: Fields, s: &State, size: u32) -> bool {
    s.regs[f.get('n') as usize].is_multiple_of(size)
}

/// A load or store: the base `n` in the data window.
const LOAD: Roles = Roles {
    base: Some('n'),
    ..PLAIN
};

/// A load or store with an index register `m`.
const INDEXED: Roles = Roles {
    base: Some('n'),
    index: Some('m'),
    ..PLAIN
};

/// A branch to the register `m`.
const TARGET: Roles = Roles {
    target: Some('m'),
    ..PLAIN
};

/// A write of SP from the register `m`: a multiple of 4.
const TO_SP: Roles = Roles {
    aligned: Some('m'),
    ..PLAIN
};

/// A store-exclusive of `size` bytes, its offset in words in `imm`.
const fn exclusive(size: u8, imm: Option<char>) -> Roles {
    Roles {
        base: Some('n'),
        monitor: Monitor::Store { size, imm },
        ..PLAIN
    }
}

/// A load-exclusive or CLREX: the monitor set anywhere or open.
const ANYWHERE: Roles = Roles {
    base: Some('n'),
    monitor: Monitor::Anywhere,
    ..PLAIN
};

/// The rotation of the extends, 2 bits.
const ROTATE: &[(char, Kind)] = &[('o', Kind::Values(&[0, 1, 2, 3]))];

/// IT's `firstcond`: each of 0 to 14, AL included (a block of AL has one instruction); 15 is UNPREDICTABLE
/// [DDI0553 rB.z §C2.4.66].
const FIRSTCOND: &[u32] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14];

/// The valid `SYSm` of MRS and MSR without the Security Extension and the PACBTI extension [DDI0553 rB.z §C2.4.125]:
/// the xPSR views, MSP, PSP, MSPLIM, PSPLIM, PRIMASK, BASEPRI, `BASEPRI_MAX`, FAULTMASK, CONTROL.
const SYSM: &[u32] = &[0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18, 19, 20];

/// The value MSR writes, without the bits the oracles keep and this ISA hasn't, as the cases' special registers are:
/// CONTROL's (`SYSm` 20) FPCA and SFPA, bits 2 and 3, the FPU's and the Security Extension's; the low 4 bits of BASEPRI
/// and `BASEPRI_MAX` (17 and 18), of which this ISA has 4 priority bits and the oracles 8 [DDI0553 rB.z §B3.13]; bits 1:0
/// of MSP and PSP (8 and 9), which the M33 and QEMU 11 ignore and Unicorn keeps [100230 r1p0-08 §C.3 p.121].
fn msr_value(f: Fields, regs: &mut [u32; 16]) {
    let clear = match f.get('x') {
        8 | 9 => 0b11,
        17 | 18 => 0b1111,
        20 => 0b1100,
        _ => 0,
    };
    regs[f.get('n') as usize] &= !clear;
}

/// `d == 13 || (d == 15 && S == 0)`, the destination of a flag-setting data-processing instruction.
fn d_sp_or_pc_without_s(f: Fields) -> bool {
    is(f, 'd', 13) || is(f, 'd', 15) && is(f, 'S', 0)
}

/// An SP destination with a shift other than LSL #0 to #3 (`DecodeImmShift`).
fn sp_shift(f: Fields) -> bool {
    is(f, 'd', 13) && (f.get('y') != 0 || f.get('i') > 3)
}

/// The three-register instructions of the DSP extension: no SP, no PC.
const fn dsp3(instruction: &'static str, pattern: &'static str) -> Rule {
    r(instruction, "T1", pattern).u(|f| bad(f, "dnm"))
}

/// The multiply-accumulates whose Ra 15 is another instruction: no SP, no PC, Ra no SP.
const fn mla(instruction: &'static str, pattern: &'static str) -> Rule {
    r(instruction, "T1", pattern).u(|f| bad(f, "dnm") || is(f, 'a', 13))
}

/// The long multiplies: no SP, no PC, `RdHi` not `RdLo`.
const fn long(instruction: &'static str, pattern: &'static str) -> Rule {
    r(instruction, "T1", pattern).u(|f| bad(f, "lhnm") || f.get('l') == f.get('h'))
}

/// A load-acquire or the load-exclusives without offset: Rt no SP or PC, Rn no PC.
const fn acquire(instruction: &'static str, pattern: &'static str, roles: Roles) -> Rule {
    r(instruction, "T1", pattern)
        .u(|f| bad(f, "t") || pc(f, "n"))
        .roles(roles)
}

/// A store-exclusive of `size` bytes without offset: Rd no SP or PC, Rt no SP or PC, Rn no PC, Rd not Rn or Rt.
const fn store_exclusive(instruction: &'static str, pattern: &'static str, size: u8) -> Rule {
    r(instruction, "T1", pattern)
        .u(|f| bad(f, "dt") || pc(f, "n") || f.get('d') == f.get('n') || f.get('d') == f.get('t'))
        .roles(exclusive(size, None))
        .reads("t")
}

/// An unprivileged load or store, UNPREDICTABLE where `u` says. Its Rn 15 is the literal form of the load (`SEE
/// ... (literal)`), and UNDEFINED for the store ([`PC_BASE`]).
const fn unprivileged(
    instruction: &'static str,
    pattern: &'static str,
    u: fn(Fields) -> bool,
) -> Rule {
    r(instruction, "T1", pattern).u(u).roles(LOAD)
}

/// A store of a byte or halfword, or an unprivileged one: Rt no SP or PC.
fn store_t(f: Fields) -> bool {
    bad(f, "t")
}

/// An unprivileged load of a byte or halfword: Rt no SP or PC; Rn 15 the literal form, Rt no SP.
fn load_t(f: Fields) -> bool {
    if pc(f, "n") { sp(f, "t") } else { bad(f, "t") }
}

/// The P, U, W form of a load of a byte or halfword (T3, T2): Rt no SP; Rt PC with writeback; writeback into Rt.
/// (Its Rn 15, the literal form, is the literal encoding's, a more specific pattern of the tables.) With P 0 and W 0 it's
/// UNDEFINED too, so UNPREDICTABLE [DDI0553 rB.z §C1.3.4 p.463 RNZWQ], as the stores are.
fn puw_load(f: Fields) -> bool {
    sp(f, "t") || is(f, 'W', 1) && (is(f, 't', 15) || f.get('n') == f.get('t'))
}

/// The P, U, W form of a store of a byte or halfword (T3): Rt no SP or PC; writeback into Rt or the pc.
fn puw_store(f: Fields) -> bool {
    store_t(f) || store_writeback(f)
}

/// The P, U, W form of STR (T4): Rt no PC, SP allowed; writeback into Rt or the pc [DDI0553 rB.z §C2.4.224].
fn puw_store_word(f: Fields) -> bool {
    pc(f, "t") || store_writeback(f)
}

/// The writeback of a store into Rt, or into the pc [DDI0553 rB.z §C1.4.3 p.468 RDRSS]: UNDEFINED too, so
/// UNPREDICTABLE [§C1.3.4 p.463 RNZWQ].
fn store_writeback(f: Fields) -> bool {
    is(f, 'W', 1) && (pc(f, "n") || f.get('n') == f.get('t'))
}

/// Whether a dual load or store is unindexed without writeback: an encoding of the exclusives' space (`SEE
/// "Related encodings"`), UNDEFINED where none is.
fn not_dual(f: Fields) -> bool {
    is(f, 'P', 0) && is(f, 'W', 0)
}

/// The values of an operand at the bounds of its operation with the immediate `imm`: equal to it (a comparison's Z, a
/// subtraction's 0), one below it (the borrow), its negative (an addition's 0 and carry), and its complement (an AND's 0, an
/// EOR's ones, an addition's -1).
const fn around(imm: u32) -> [u32; RELATIVE] {
    [imm, imm.wrapping_sub(1), imm.wrapping_neg(), !imm]
}

/// [`around`] the plain immediate `i`.
fn plain(f: Fields) -> [u32; RELATIVE] {
    around(f.get('i'))
}

/// [`around`] the modified immediate `i:imm3:imm8` [DDI0553 rB.z §E2.1.399, `T32ExpandImm`].
fn modified(f: Fields) -> [u32; RELATIVE] {
    let imm = f.get('i');
    let byte = imm & 0xFF;
    around(match imm >> 8 {
        0 => byte,
        1 => byte << 16 | byte,
        2 => byte << 24 | byte << 8,
        3 => byte * 0x0101_0101,
        _ => (0x80 | imm & 0x7F).rotate_right(imm >> 7),
    })
}

/// A value whose shift by the word of `f` (LSL by `i`, or ASR with `b` 1) is `v`, as far as 32 bits hold it.
fn unshifted(f: Fields, v: i64) -> u32 {
    let shifted = if f.get('b') == 1 {
        v << f.get('i')
    } else {
        v >> f.get('i')
    };
    u32::try_from(shifted & 0xFFFF_FFFF).unwrap_or(0)
}

/// SSAT's operand at the bounds of a signed saturation to `w` + 1 bits: the largest and one more, the smallest and one less.
fn signed_bounds(f: Fields) -> [u32; RELATIVE] {
    let bound = 1i64 << f.get('w');
    [bound - 1, bound, -bound, -bound - 1].map(|v| unshifted(f, v))
}

/// USAT's at the bounds of an unsigned saturation to `w` bits.
fn unsigned_bounds(f: Fields) -> [u32; RELATIVE] {
    let bound = 1i64 << f.get('w');
    [bound - 1, bound, 0, -1].map(|v| unshifted(f, v))
}

/// SSAT16's and USAT16's: the low halfword at one bound, the high one at the other.
fn halves(low: [i64; RELATIVE]) -> [u32; RELATIVE] {
    let [largest, over, smallest, under] = low.map(|v| u32::try_from(v & 0xFFFF).unwrap_or(0));
    [
        (largest, smallest),
        (over, under),
        (smallest, largest),
        (under, over),
    ]
    .map(|(l, h)| h << 16 | l)
}

/// [`halves`] of a signed saturation to `w` + 1 bits.
fn signed_halves(f: Fields) -> [u32; RELATIVE] {
    let bound = 1i64 << f.get('w');
    halves([bound - 1, bound, -bound, -bound - 1])
}

/// [`halves`] of an unsigned saturation to `w` bits.
fn unsigned_halves(f: Fields) -> [u32; RELATIVE] {
    let bound = 1i64 << f.get('w');
    halves([bound - 1, bound, 0, -1])
}

/// Every rule.
#[rustfmt::skip]
pub(crate) static RULES: [Rule; 309] = [
    // ADD (immediate) [§C2.4.5]
    r("ADD (immediate)", "T1", "0001110 iii nnn ddd").values(IMMEDIATE).relative(plain),
    r("ADD (immediate)", "T2", "00110 ddd iiiiiiii").reads("d").values(IMMEDIATE).relative(plain),
    r("ADD (immediate)", "T3", "11110 i 0 1000 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .u(|f| d_sp_or_pc_without_s(f) || pc(f, "n")).values(IMMEDIATE).relative(modified),
    r("ADD (immediate)", "T4", "11110 i 1 0000 0 nnnn 0 iii dddd iiiiiiii").u(|f| bad(f, "d")).values(IMMEDIATE).relative(plain),
    // ADD (SP plus immediate) [§C2.4.3]
    r("ADD (SP plus immediate)", "T1", "10101 ddd iiiiiiii").state(&[Reads::Spsel]),
    r("ADD (SP plus immediate)", "T2", "101100000 iiiiiii").state(&[Reads::Spsel]),
    r("ADD (SP plus immediate)", "T3", "11110 i 0 1000 S 1101 0 iii dddd iiiiiiii").kinds(MOD)
        .u(|f| is(f, 'd', 15) && is(f, 'S', 0)).state(&[Reads::Spsel]),
    r("ADD (SP plus immediate)", "T4", "11110 i 1 0000 0 1101 0 iii dddd iiiiiiii").u(|f| pc(f, "d")).state(&[Reads::Spsel]),
    // ADD (register) [§C2.4.7]
    r("ADD (register)", "T1", "0001100 mmm nnn ddd"),
    r("ADD (register)", "T2", "01000100 d mmmm ddd").reads("d").u(|f| pc(f, "d") && pc(f, "m")).pc(|f| pc(f, "d"))
        .roles(TO_SP),
    r("ADD (register)", "T3", "11101011000 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .u(|f| d_sp_or_pc_without_s(f) || pc(f, "n") || bad(f, "m")),
    // CMN (immediate) [§C2.4.38]
    r("CMN (immediate)", "T1", "11110 i 0 1000 1 nnnn 0 iii 1111 iiiiiiii").kinds(MOD).u(|f| pc(f, "n")).values(IMMEDIATE).relative(modified),
    // CMP (immediate) [§C2.4.40]
    r("CMP (immediate)", "T1", "00101 nnn iiiiiiii").values(IMMEDIATE).relative(plain),
    r("CMP (immediate)", "T2", "11110 i 0 1101 1 nnnn 0 iii 1111 iiiiiiii").kinds(MOD).u(|f| pc(f, "n")).values(IMMEDIATE).relative(modified),
    // MOV (immediate) [§C2.4.119]
    r("MOV (immediate)", "T1", "00100 ddd iiiiiiii"),
    r("MOV (immediate)", "T2", "11110 i 0 0010 S 1111 0 iii dddd iiiiiiii").kinds(MOD).u(|f| bad(f, "d")),
    r("MOV (immediate)", "T3", "11110 i 1 0010 0 jjjj 0 iii dddd iiiiiiii").u(|f| bad(f, "d")),
    // MOV (register) [§C2.4.120]
    r("MOV (register)", "T1", "01000110 d mmmm ddd").pc(|f| pc(f, "d")).roles(TO_SP),
    r("MOV (register)", "T2", "000 oo iiiii mmm ddd").kinds(&[('o', Kind::Shift('i'))])
        .it(|f| f.get('o') == 0 && f.get('i') == 0),
    r("MOV (register)", "T3", "11101010010 S 1111 0 iii dddd ii yy mmmm").kinds(SHIFT).u(|f| {
        if is(f, 'S', 0) && f.get('i') == 0 && f.get('y') == 0 {
            pc(f, "dm") || is(f, 'd', 13) && is(f, 'm', 13)
        } else {
            bad(f, "dm")
        }
    }).roles(TO_SP),
    // MUL [§C2.4.127]
    r("MUL", "T1", "0100001101 nnn ddd").reads("d"),
    r("MUL", "T2", "111110110000 nnnn 1111 dddd 0000 mmmm").u(|f| bad(f, "dnm")),
    // AND (immediate) [§C2.4.9]
    r("AND (immediate)", "T1", "11110 i 0 0000 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .u(|f| d_sp_or_pc_without_s(f) || bad(f, "n")).values(IMMEDIATE).relative(modified),
    // AND (register) [§C2.4.10]
    r("AND (register)", "T1", "0100000000 mmm ddd").reads("d"),
    r("AND (register)", "T2", "11101010000 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .u(|f| d_sp_or_pc_without_s(f) || bad(f, "nm")),
    // BIC (immediate) [§C2.4.23]
    r("BIC (immediate)", "T1", "11110 i 0 0001 S nnnn 0 iii dddd iiiiiiii").kinds(MOD).u(|f| bad(f, "dn")).values(IMMEDIATE).relative(modified),
    // BIC (register) [§C2.4.24]
    r("BIC (register)", "T1", "0100001110 mmm ddd").reads("d"),
    r("BIC (register)", "T2", "11101010001 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT).u(|f| bad(f, "dnm")),
    // ORR (immediate) [§C2.4.133]
    r("ORR (immediate)", "T1", "11110 i 0 0010 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .u(|f| bad(f, "d") || sp(f, "n")).values(IMMEDIATE).relative(modified),
    // ORR (register) [§C2.4.134]
    r("ORR (register)", "T1", "0100001100 mmm ddd").reads("d"),
    r("ORR (register)", "T2", "11101010010 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .u(|f| bad(f, "dm") || sp(f, "n")),
    // ORN (immediate) [§C2.4.131]
    r("ORN (immediate)", "T1", "11110 i 0 0011 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .u(|f| bad(f, "d") || sp(f, "n")).values(IMMEDIATE).relative(modified),
    // ORN (register) [§C2.4.132]
    r("ORN (register)", "T1", "11101010011 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .u(|f| bad(f, "dm") || sp(f, "n")),
    // EOR (immediate) [§C2.4.60]
    r("EOR (immediate)", "T1", "11110 i 0 0100 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .u(|f| d_sp_or_pc_without_s(f) || bad(f, "n")).values(IMMEDIATE).relative(modified),
    // EOR (register) [§C2.4.61]
    r("EOR (register)", "T1", "0100000001 mmm ddd").reads("d"),
    r("EOR (register)", "T2", "11101010100 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .u(|f| d_sp_or_pc_without_s(f) || bad(f, "nm")),
    // MVN (immediate) [§C2.4.128]
    r("MVN (immediate)", "T1", "11110 i 0 0011 S 1111 0 iii dddd iiiiiiii").kinds(MOD).u(|f| bad(f, "d")),
    // MVN (register) [§C2.4.129]
    r("MVN (register)", "T1", "0100001111 mmm ddd"),
    r("MVN (register)", "T2", "11101010011 S 1111 0 iii dddd ii yy mmmm").kinds(SHIFT).u(|f| bad(f, "dm")),
    // TST (immediate) [§C2.4.252]
    r("TST (immediate)", "T1", "11110 i 0 0000 1 nnnn 0 iii 1111 iiiiiiii").kinds(MOD).u(|f| bad(f, "n")).values(IMMEDIATE).relative(modified),
    // TST (register) [§C2.4.253]
    r("TST (register)", "T1", "0100001000 mmm nnn"),
    r("TST (register)", "T2", "11101010000 1 nnnn 0 iii 1111 ii yy mmmm").kinds(SHIFT).u(|f| bad(f, "nm")),
    // TEQ (immediate) [§C2.4.250]
    r("TEQ (immediate)", "T1", "11110 i 0 0100 1 nnnn 0 iii 1111 iiiiiiii").kinds(MOD).u(|f| bad(f, "n")).values(IMMEDIATE).relative(modified),
    // TEQ (register) [§C2.4.251]
    r("TEQ (register)", "T1", "11101010100 1 nnnn 0 iii 1111 ii yy mmmm").kinds(SHIFT).u(|f| bad(f, "nm")),
    // ADC (immediate) [§C2.4.1]
    r("ADC (immediate)", "T1", "11110 i 0 1010 S nnnn 0 iii dddd iiiiiiii").kinds(MOD).u(|f| bad(f, "dn")).values(IMMEDIATE).relative(modified),
    // ADC (register) [§C2.4.2]
    r("ADC (register)", "T1", "0100000101 mmm ddd").reads("d"),
    r("ADC (register)", "T2", "11101011010 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT).u(|f| bad(f, "dnm")),
    // SBC (immediate) [§C2.4.174]
    r("SBC (immediate)", "T1", "11110 i 0 1011 S nnnn 0 iii dddd iiiiiiii").kinds(MOD).u(|f| bad(f, "dn")).values(IMMEDIATE).relative(modified),
    // SBC (register) [§C2.4.175]
    r("SBC (register)", "T1", "0100000110 mmm ddd").reads("d"),
    r("SBC (register)", "T2", "11101011011 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT).u(|f| bad(f, "dnm")),
    // SUB (immediate) [§C2.4.239]
    r("SUB (immediate)", "T1", "0001111 iii nnn ddd").values(IMMEDIATE).relative(plain),
    r("SUB (immediate)", "T2", "00111 ddd iiiiiiii").reads("d").values(IMMEDIATE).relative(plain),
    r("SUB (immediate)", "T3", "11110 i 0 1101 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .u(|f| d_sp_or_pc_without_s(f) || pc(f, "n")).values(IMMEDIATE).relative(modified),
    r("SUB (immediate)", "T4", "11110 i 1 0101 0 nnnn 0 iii dddd iiiiiiii").u(|f| bad(f, "d")).values(IMMEDIATE).relative(plain),
    // SUB (register) [§C2.4.241]
    r("SUB (register)", "T1", "0001101 mmm nnn ddd"),
    r("SUB (register)", "T2", "11101011101 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .u(|f| d_sp_or_pc_without_s(f) || pc(f, "n") || bad(f, "m")),
    // RSB (immediate) [§C2.4.169]
    r("RSB (immediate)", "T1", "0100001001 nnn ddd"),
    r("RSB (immediate)", "T2", "11110 i 0 1110 S nnnn 0 iii dddd iiiiiiii").kinds(MOD).u(|f| bad(f, "dn")).values(IMMEDIATE).relative(modified),
    // RSB (register) [§C2.4.170]
    r("RSB (register)", "T1", "11101011110 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT).u(|f| bad(f, "dnm")),
    // CMP (register) [§C2.4.41]
    r("CMP (register)", "T1", "0100001010 mmm nnn"),
    r("CMP (register)", "T2", "01000101 n mmmm nnn").u(|f| f.get('n') < 8 && f.get('m') < 8 || pc(f, "nm")),
    r("CMP (register)", "T3", "11101011101 1 nnnn 0 iii 1111 ii yy mmmm").kinds(SHIFT)
        .u(|f| pc(f, "n") || bad(f, "m")),
    // CMN (register) [§C2.4.39]
    r("CMN (register)", "T1", "0100001011 mmm nnn"),
    r("CMN (register)", "T2", "11101011000 1 nnnn 0 iii 1111 ii yy mmmm").kinds(SHIFT)
        .u(|f| pc(f, "n") || bad(f, "m")),
    // ADD (SP plus register) [§C2.4.4]
    r("ADD (SP plus register)", "T1", "01000100 d 1101 ddd").reads("d").pc(|f| pc(f, "d")).state(&[Reads::Spsel]),
    r("ADD (SP plus register)", "T2", "010001001 mmmm 101").roles(TO_SP).state(&[Reads::Spsel]),
    r("ADD (SP plus register)", "T3", "11101011000 S 1101 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .u(|f| sp_shift(f) || is(f, 'd', 15) && is(f, 'S', 0) || bad(f, "m")).roles(TO_SP).state(&[Reads::Spsel]),
    // SUB (SP minus immediate) [§C2.4.237]
    r("SUB (SP minus immediate)", "T1", "101100001 iiiiiii").state(&[Reads::Spsel]),
    r("SUB (SP minus immediate)", "T2", "11110 i 0 1101 S 1101 0 iii dddd iiiiiiii").kinds(MOD)
        .u(|f| is(f, 'd', 15) && is(f, 'S', 0)).state(&[Reads::Spsel]),
    r("SUB (SP minus immediate)", "T3", "11110 i 1 0101 0 1101 0 iii dddd iiiiiiii").u(|f| pc(f, "d")).state(&[Reads::Spsel]),
    // SUB (SP minus register) [§C2.4.238]
    r("SUB (SP minus register)", "T1", "11101011101 S 1101 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .u(|f| sp_shift(f) || is(f, 'd', 15) && is(f, 'S', 0) || bad(f, "m")).roles(TO_SP).state(&[Reads::Spsel]),
    // ADR [§C2.4.8]
    r("ADR", "T1", "10100 ddd iiiiiiii").state(&[Reads::Pc]),
    r("ADR", "T2", "11110 i 1 0101 0 1111 0 iii dddd iiiiiiii").u(|f| bad(f, "d")).state(&[Reads::Pc]),
    r("ADR", "T3", "11110 i 1 0000 0 1111 0 iii dddd iiiiiiii").u(|f| bad(f, "d")).state(&[Reads::Pc]),
    // MOVT [§C2.4.122]
    r("MOVT", "T1", "11110 i 1 0110 0 jjjj 0 iii dddd iiiiiiii").reads("d").u(|f| bad(f, "d")),
    // MOV, MOVS (register-shifted register) [§C2.4.121]
    r("MOV, MOVS (register-shifted register)", "T1", "010000 oooo sss ddd").reads("d")
        .kinds(&[('o', Kind::Values(&[2, 3, 4, 7]))]),
    r("MOV, MOVS (register-shifted register)", "T2", "11111010 0 yy S mmmm 1111 dddd 0000 ssss")
        .kinds(&[('y', Kind::Values(&[0, 1, 2, 3]))]).u(|f| bad(f, "dms")),
    // MLA, MLS [§C2.4.117, §C2.4.118]
    r("MLA", "T1", "111110110000 nnnn aaaa dddd 0000 mmmm").u(|f| bad(f, "dnm") || sp(f, "a")),
    r("MLS", "T1", "111110110000 nnnn aaaa dddd 0001 mmmm").u(|f| bad(f, "dnma")),
    // The long multiplies [§C2.4.269, §C2.4.268, §C2.4.200, §C2.4.189]
    long("UMULL", "111110111010 nnnn llll hhhh 0000 mmmm"),
    long("UMLAL", "111110111110 nnnn llll hhhh 0000 mmmm").reads("lh"),
    long("SMULL", "111110111000 nnnn llll hhhh 0000 mmmm"),
    long("SMLAL", "111110111100 nnnn llll hhhh 0000 mmmm").reads("lh"),
    // UDIV, SDIV [§C2.4.260, §C2.4.177]
    dsp3("UDIV", "111110111011 nnnn 1111 dddd 1111 mmmm").values(DIVISION),
    dsp3("SDIV", "111110111001 nnnn 1111 dddd 1111 mmmm").values(DIVISION),
    // CLZ, RBIT, REV, REV16, REVSH [§C2.4.37, §C2.4.159-162]: Rm twice, the same.
    r("CLZ", "T1", "111110101011 mmmm 1111 dddd 1000 kkkk").u(|f| f.get('m') != f.get('k') || bad(f, "dmk")).values(BITS),
    r("RBIT", "T1", "111110101001 mmmm 1111 dddd 1010 kkkk").u(|f| f.get('m') != f.get('k') || bad(f, "dmk")).values(BITS),
    r("REV", "T1", "1011101000 mmm ddd").values(BITS),
    r("REV", "T2", "111110101001 mmmm 1111 dddd 1000 kkkk").u(|f| f.get('m') != f.get('k') || bad(f, "dmk")).values(BITS),
    r("REV16", "T1", "1011101001 mmm ddd").values(BITS),
    r("REV16", "T2", "111110101001 mmmm 1111 dddd 1001 kkkk").u(|f| f.get('m') != f.get('k') || bad(f, "dmk")).values(BITS),
    r("REVSH", "T1", "1011101011 mmm ddd").values(BITS),
    r("REVSH", "T2", "111110101001 mmmm 1111 dddd 1011 kkkk").u(|f| f.get('m') != f.get('k') || bad(f, "dmk")).values(BITS),
    // UBFX, SBFX [§C2.4.258, §C2.4.176]: lsb + width within 32.
    r("UBFX", "T1", "11110 0 11 110 0 nnnn 0 iii dddd ii 0 wwwww").u(|f| f.get('i') + f.get('w') > 31 || bad(f, "dn")),
    r("SBFX", "T1", "11110 0 11 010 0 nnnn 0 iii dddd ii 0 wwwww").u(|f| f.get('i') + f.get('w') > 31 || bad(f, "dn")),
    // BFI, BFC [§C2.4.22, §C2.4.21]: msb not below lsb.
    r("BFI", "T1", "11110 0 11 011 0 nnnn 0 iii dddd ii 0 wwwww").reads("d").u(|f| f.get('w') < f.get('i') || bad(f, "d") || sp(f, "n")),
    r("BFC", "T1", "11110 0 11 011 0 1111 0 iii dddd ii 0 wwwww").reads("d").u(|f| f.get('w') < f.get('i') || bad(f, "d")),
    // The extends [§C2.4.292, §C2.4.294, §C2.4.246, §C2.4.248]
    r("UXTB", "T1", "1011001011 mmm ddd").values(LANES),
    r("UXTB", "T2", "11111010 0101 1111 1111 dddd 10 oo mmmm").kinds(ROTATE).u(|f| bad(f, "dm")).values(LANES),
    r("UXTH", "T1", "1011001010 mmm ddd").values(LANES),
    r("UXTH", "T2", "11111010 0001 1111 1111 dddd 10 oo mmmm").kinds(ROTATE).u(|f| bad(f, "dm")).values(LANES),
    r("SXTB", "T1", "1011001001 mmm ddd").values(LANES),
    r("SXTB", "T2", "11111010 0100 1111 1111 dddd 10 oo mmmm").kinds(ROTATE).u(|f| bad(f, "dm")).values(LANES),
    r("SXTH", "T1", "1011001000 mmm ddd").values(LANES),
    r("SXTH", "T2", "11111010 0000 1111 1111 dddd 10 oo mmmm").kinds(ROTATE).u(|f| bad(f, "dm")).values(LANES),
    // SMULxy, SMLAxy [§C2.4.199, §C2.4.187]
    dsp3("SMULBB, SMULBT, SMULTB, SMULTT", "111110110001 nnnn 1111 dddd 00 N M mmmm").values(HALVES),
    mla("SMLABB, SMLABT, SMLATB, SMLATT", "111110110001 nnnn aaaa dddd 00 N M mmmm").values(HALVES),
    // The extend-and-adds [§C2.4.289, §C2.4.291, §C2.4.243, §C2.4.245]: Rn 15 is the plain extend.
    r("UXTAB", "T1", "11111010 0101 nnnn 1111 dddd 10 oo mmmm").kinds(ROTATE).u(|f| bad(f, "dm") || sp(f, "n")).values(LANES),
    r("UXTAH", "T1", "11111010 0001 nnnn 1111 dddd 10 oo mmmm").kinds(ROTATE).u(|f| bad(f, "dm") || sp(f, "n")).values(LANES),
    r("SXTAB", "T1", "11111010 0100 nnnn 1111 dddd 10 oo mmmm").kinds(ROTATE).u(|f| bad(f, "dm") || sp(f, "n")).values(LANES),
    r("SXTAH", "T1", "11111010 0000 nnnn 1111 dddd 10 oo mmmm").kinds(ROTATE).u(|f| bad(f, "dm") || sp(f, "n")).values(LANES),
    // The DSP multiplies [§C2.4.201, §C2.4.192, §C2.4.198, §C2.4.202, §C2.4.188, §C2.4.193, §C2.4.197, §C2.4.195,
    // §C2.4.196, §C2.4.190, §C2.4.191, §C2.4.194, §C2.4.267]
    dsp3("SMULWB, SMULWT", "111110110011 nnnn 1111 dddd 000 M mmmm").values(HALVES),
    mla("SMLAWB, SMLAWT", "111110110011 nnnn aaaa dddd 000 M mmmm").values(HALVES),
    dsp3("SMUAD, SMUADX", "111110110010 nnnn 1111 dddd 000 M mmmm").values(HALVES),
    dsp3("SMUSD, SMUSDX", "111110110100 nnnn 1111 dddd 000 M mmmm").values(HALVES),
    mla("SMLAD, SMLADX", "111110110010 nnnn aaaa dddd 000 M mmmm").values(HALVES).rulings(&[SMLAD_Q]).corners(&[CANCELLED]),
    mla("SMLSD, SMLSDX", "111110110100 nnnn aaaa dddd 000 M mmmm").values(HALVES),
    dsp3("SMMUL, SMMULR", "111110110101 nnnn 1111 dddd 000 R mmmm"),
    // SMMLA with Rd 15 is PACBTI's AUTG and BXAUT.
    r("SMMLA, SMMLAR", "T1", "111110110101 nnnn aaaa dddd 000 R mmmm").u(|f| sp(f, "d") || bad(f, "nm") || sp(f, "a")).foreign(|f| pc(f, "d")),
    r("SMMLS, SMMLSR", "T1", "111110110110 nnnn aaaa dddd 000 R mmmm").u(|f| bad(f, "dnma")),
    long("SMLALBB, SMLALBT, SMLALTB, SMLALTT", "111110111100 nnnn llll hhhh 10 N M mmmm").reads("lh").values(HALVES),
    long("SMLALD, SMLALDX", "111110111100 nnnn llll hhhh 110 M mmmm").reads("lh").values(HALVES),
    long("SMLSLD, SMLSLDX", "111110111101 nnnn llll hhhh 110 M mmmm").reads("lh").values(HALVES),
    long("UMAAL", "111110111110 nnnn llll hhhh 0110 mmmm").reads("lh"),
    // USAD8, USADA8 [§C2.4.282, §C2.4.283]
    dsp3("USAD8", "111110110111 nnnn 1111 dddd 0000 mmmm").values(LANES),
    mla("USADA8", "111110110111 nnnn aaaa dddd 0000 mmmm").values(LANES),
    // SSAT16, USAT16 [§C2.4.210, §C2.4.285]
    r("SSAT16", "T1", "11110 0 11 001 0 nnnn 0000 dddd 00 00 wwww").u(|f| bad(f, "dn")).values(BOUNDED).relative(signed_halves),
    r("USAT16", "T1", "11110 0 11 101 0 nnnn 0000 dddd 00 00 wwww").u(|f| bad(f, "dn")).values(BOUNDED).relative(unsigned_halves),
    // The saturating adds [§C2.4.149, §C2.4.156, §C2.4.153, §C2.4.154]
    dsp3("QADD", "111110101000 nnnn 1111 dddd 1000 mmmm").values(SATURATING),
    dsp3("QSUB", "111110101000 nnnn 1111 dddd 1010 mmmm").values(SATURATING),
    dsp3("QDADD", "111110101000 nnnn 1111 dddd 1001 mmmm").values(SATURATING),
    dsp3("QDSUB", "111110101000 nnnn 1111 dddd 1011 mmmm").values(SATURATING),
    // The parallel adds and subtracts [§C2.4.171-173, §C2.4.211, §C2.4.213-214, §C2.4.150-158, §C2.4.181-186,
    // §C2.4.255-257, §C2.4.286-288, §C2.4.270-279, §C2.4.261-266]
    dsp3("SADD8", "111110101000 nnnn 1111 dddd 0000 mmmm").values(LANES),
    dsp3("SADD16", "111110101001 nnnn 1111 dddd 0000 mmmm").values(LANES),
    dsp3("SSUB8", "111110101100 nnnn 1111 dddd 0000 mmmm").values(LANES),
    dsp3("SSUB16", "111110101101 nnnn 1111 dddd 0000 mmmm").values(LANES),
    dsp3("SASX", "111110101010 nnnn 1111 dddd 0000 mmmm").values(LANES),
    dsp3("SSAX", "111110101110 nnnn 1111 dddd 0000 mmmm").values(LANES),
    dsp3("QADD8", "111110101000 nnnn 1111 dddd 0001 mmmm").values(LANES),
    dsp3("QADD16", "111110101001 nnnn 1111 dddd 0001 mmmm").values(LANES),
    dsp3("QSUB8", "111110101100 nnnn 1111 dddd 0001 mmmm").values(LANES),
    dsp3("QSUB16", "111110101101 nnnn 1111 dddd 0001 mmmm").values(LANES),
    dsp3("QASX", "111110101010 nnnn 1111 dddd 0001 mmmm").values(LANES),
    dsp3("QSAX", "111110101110 nnnn 1111 dddd 0001 mmmm").values(LANES),
    dsp3("SHADD8", "111110101000 nnnn 1111 dddd 0010 mmmm").values(LANES),
    dsp3("SHADD16", "111110101001 nnnn 1111 dddd 0010 mmmm").values(LANES),
    dsp3("SHSUB8", "111110101100 nnnn 1111 dddd 0010 mmmm").values(LANES),
    dsp3("SHSUB16", "111110101101 nnnn 1111 dddd 0010 mmmm").values(LANES),
    dsp3("SHASX", "111110101010 nnnn 1111 dddd 0010 mmmm").values(LANES),
    dsp3("SHSAX", "111110101110 nnnn 1111 dddd 0010 mmmm").values(LANES),
    dsp3("UADD8", "111110101000 nnnn 1111 dddd 0100 mmmm").values(LANES),
    dsp3("UADD16", "111110101001 nnnn 1111 dddd 0100 mmmm").values(LANES),
    dsp3("USUB8", "111110101100 nnnn 1111 dddd 0100 mmmm").values(LANES),
    dsp3("USUB16", "111110101101 nnnn 1111 dddd 0100 mmmm").values(LANES),
    dsp3("UASX", "111110101010 nnnn 1111 dddd 0100 mmmm").values(LANES),
    dsp3("USAX", "111110101110 nnnn 1111 dddd 0100 mmmm").values(LANES),
    dsp3("UQADD8", "111110101000 nnnn 1111 dddd 0101 mmmm").values(LANES),
    dsp3("UQADD16", "111110101001 nnnn 1111 dddd 0101 mmmm").values(LANES),
    dsp3("UQSUB8", "111110101100 nnnn 1111 dddd 0101 mmmm").values(LANES),
    dsp3("UQSUB16", "111110101101 nnnn 1111 dddd 0101 mmmm").values(LANES),
    dsp3("UQASX", "111110101010 nnnn 1111 dddd 0101 mmmm").values(LANES),
    dsp3("UQSAX", "111110101110 nnnn 1111 dddd 0101 mmmm").values(LANES),
    dsp3("UHADD8", "111110101000 nnnn 1111 dddd 0110 mmmm").values(LANES),
    dsp3("UHADD16", "111110101001 nnnn 1111 dddd 0110 mmmm").values(LANES),
    dsp3("UHSUB8", "111110101100 nnnn 1111 dddd 0110 mmmm").values(LANES),
    dsp3("UHSUB16", "111110101101 nnnn 1111 dddd 0110 mmmm").values(LANES),
    dsp3("UHASX", "111110101010 nnnn 1111 dddd 0110 mmmm").values(LANES),
    dsp3("UHSAX", "111110101110 nnnn 1111 dddd 0110 mmmm").values(LANES),
    // SEL [§C2.4.178]
    dsp3("SEL", "111110101010 nnnn 1111 dddd 1000 mmmm").values(LANES).state(&[Reads::Ge]),
    // PKHBT, PKHTB [§C2.4.138]
    r("PKHBT, PKHTB", "T1", "11101010110 0 nnnn 0 iii dddd ii b 0 mmmm").u(|f| bad(f, "dnm")).values(LANES),
    // SXTB16, UXTB16, SXTAB16, UXTAB16 [§C2.4.247, §C2.4.293, §C2.4.244, §C2.4.290]
    r("SXTB16", "T1", "11111010 0010 1111 1111 dddd 10 oo mmmm").kinds(ROTATE).u(|f| bad(f, "dm")).values(LANES),
    r("UXTB16", "T1", "11111010 0011 1111 1111 dddd 10 oo mmmm").kinds(ROTATE).u(|f| bad(f, "dm")).values(LANES),
    r("SXTAB16", "T1", "11111010 0010 nnnn 1111 dddd 10 oo mmmm").kinds(ROTATE).u(|f| bad(f, "dm") || sp(f, "n")).values(LANES),
    r("UXTAB16", "T1", "11111010 0011 nnnn 1111 dddd 10 oo mmmm").kinds(ROTATE).u(|f| bad(f, "dm") || sp(f, "n")).values(LANES),
    // SSAT, USAT [§C2.4.209, §C2.4.284]
    r("SSAT", "T1", "11110 0 11 00 b 0 nnnn 0 iii dddd ii 0 wwwww").u(|f| bad(f, "dn")).values(BOUNDED).relative(signed_bounds),
    r("USAT", "T1", "11110 0 11 10 b 0 nnnn 0 iii dddd ii 0 wwwww").u(|f| bad(f, "dn")).values(BOUNDED).relative(unsigned_bounds),
    // The exclusives [§C2.4.87-89, §C2.4.230-232, §C2.4.35]
    r("LDREX", "T1", "111010000101 nnnn tttt 1111 iiiiiiii").u(|f| bad(f, "t") || pc(f, "n")).roles(ANYWHERE),
    acquire("LDREXB", "111010001101 nnnn tttt 1111 0100 1111", ANYWHERE),
    acquire("LDREXH", "111010001101 nnnn tttt 1111 0101 1111", ANYWHERE),
    r("STREX", "T1", "111010000100 nnnn tttt dddd iiiiiiii").reads("t")
        .u(|f| bad(f, "d") || sp(f, "t") || pc(f, "n") || f.get('d') == f.get('n') || f.get('d') == f.get('t'))
        // Rt 15 is TT and TTT, which need no Security Extension [§C2.4.254].
        .foreign(|f| pc(f, "t"))
        .roles(exclusive(4, Some('i'))).rulings(&[UNALIGNED]),
    store_exclusive("STREXB", "111010001100 nnnn tttt 1111 0100 dddd", 1),
    store_exclusive("STREXH", "111010001100 nnnn tttt 1111 0101 dddd", 2).rulings(&[UNALIGNED_HALFWORD]),
    r("CLREX", "T1", "111100111011 1111 10 0 0 1111 0010 1111").roles(ANYWHERE),
    // The acquires and releases [§C2.4.68-73, §C2.4.216-221]
    acquire("LDA", "111010001101 nnnn tttt 1111 1010 1111", LOAD).rulings(&[UNALIGNED]),
    acquire("LDAB", "111010001101 nnnn tttt 1111 1000 1111", LOAD),
    acquire("LDAH", "111010001101 nnnn tttt 1111 1001 1111", LOAD).rulings(&[UNALIGNED_HALFWORD]),
    acquire("STL", "111010001100 nnnn tttt 1111 1010 1111", LOAD).reads("t").rulings(&[UNALIGNED]),
    acquire("STLB", "111010001100 nnnn tttt 1111 1000 1111", LOAD).reads("t"),
    acquire("STLH", "111010001100 nnnn tttt 1111 1001 1111", LOAD).reads("t").rulings(&[UNALIGNED_HALFWORD]),
    acquire("LDAEX", "111010001101 nnnn tttt 1111 1110 1111", ANYWHERE),
    acquire("LDAEXB", "111010001101 nnnn tttt 1111 1100 1111", ANYWHERE),
    acquire("LDAEXH", "111010001101 nnnn tttt 1111 1101 1111", ANYWHERE),
    store_exclusive("STLEX", "111010001100 nnnn tttt 1111 1110 dddd", 4).rulings(&[UNALIGNED]),
    store_exclusive("STLEXB", "111010001100 nnnn tttt 1111 1100 dddd", 1),
    store_exclusive("STLEXH", "111010001100 nnnn tttt 1111 1101 dddd", 2).rulings(&[UNALIGNED_HALFWORD]),
    // The unprivileged loads and stores [§C2.4.102, §C2.4.236, §C2.4.84, §C2.4.228, §C2.4.93, §C2.4.235,
    // §C2.4.97, §C2.4.101]
    unprivileged("LDRT", "111110000101 nnnn tttt 1110 iiiiiiii", |f| !pc(f, "n") && bad(f, "t")).pc(|f| is(f, 'n', 15) && is(f, 't', 15)),
    unprivileged("STRT", "111110000100 nnnn tttt 1110 iiiiiiii", store_t).reads("t").rulings(&[PC_BASE]),
    unprivileged("LDRBT", "111110000001 nnnn tttt 1110 iiiiiiii", load_t),
    unprivileged("STRBT", "111110000000 nnnn tttt 1110 iiiiiiii", store_t).reads("t").rulings(&[PC_BASE]),
    unprivileged("LDRHT", "111110000011 nnnn tttt 1110 iiiiiiii", load_t),
    unprivileged("STRHT", "111110000010 nnnn tttt 1110 iiiiiiii", store_t).reads("t").rulings(&[PC_BASE]),
    unprivileged("LDRSBT", "111110010001 nnnn tttt 1110 iiiiiiii", load_t),
    unprivileged("LDRSHT", "111110010011 nnnn tttt 1110 iiiiiiii", load_t),
    // The memory hints [§C2.4.139-143]
    r("PLD (literal)", "T1", "11111000 U 0 0 11111 1111 iiiiiiiiiiii").state(&[Reads::Pc]),
    // Rn 15 is PLD (literal), whose bit 21 is (0): PLDW's is UNPREDICTABLE [§C2.4.139 p.787, §C1.4.1 p.467 RJMVZ].
    r("PLD, PLDW (immediate)", "T1", "1111100010 W 1 nnnn 1111 iiiiiiiiiiii").u(pldw_literal).roles(LOAD).rulings(&[PRELOAD]),
    r("PLD, PLDW (immediate)", "T2", "1111100000 W 1 nnnn 1111 1100 iiiiiiii").u(pldw_literal).roles(LOAD).rulings(&[PRELOAD]),
    // "if m IN {13,15} then UNPREDICTABLE" [§C2.4.141 p.790]; with Rn 15 it is "SEE \"PLD (literal)\"", whose imm12 Rm is.
    r("PLD, PLDW (register)", "T1", "1111100000 W 1 nnnn 1111 000000 ii mmmm").u(|f| pldw_literal(f) || !pc(f, "n") && bad(f, "m"))
        .roles(INDEXED).rulings(&[PRELOAD]),
    r("PLI (immediate, literal)", "T1", "111110011001 nnnn 1111 iiiiiiiiiiii").roles(LOAD),
    r("PLI (immediate, literal)", "T2", "111110010001 nnnn 1111 1100 iiiiiiii").roles(LOAD),
    r("PLI (immediate, literal)", "T3", "11111001 U 0011111 1111 iiiiiiiiiiii").state(&[Reads::Pc]),
    r("PLI (register)", "T1", "111110010001 nnnn 1111 000000 ii mmmm").u(|f| !pc(f, "n") && bad(f, "m")).roles(INDEXED),
    // The reserved hints [§C2.2.9.4, §C2.3.4.1, §C2.3.7.8-14]: NOPs.
    r("Reserved hint", "T1", "10111111 hhhh 0000"),
    r("Reserved hint", "T2", "111100111010 1111 10 0 0 0 000 hhhhhhhh"),
    r("Reserved hint", "REGISTER", "111110010011 nnnn 1111 000000 ii mmmm").roles(INDEXED),
    r("Reserved hint", "NEGATIVE", "111110010011 nnnn 1111 1100 iiiiiiii").roles(LOAD),
    r("Reserved hint", "POSITIVE", "111110011011 nnnn 1111 iiiiiiiiiiii").roles(LOAD),
    r("Reserved hint", "LITERAL", "11111001 U 0111111 1111 iiiiiiiiiiii").state(&[Reads::Pc]),
    // MRS, MSR [§C2.4.125, §C2.4.126]; MSR's mask 0 is UNPREDICTABLE, and no level.
    r("MRS", "T1", "11110011111 0 1111 10 0 0 dddd xxxxxxxx").kinds(&[('x', Kind::Values(SYSM))])
        .u(|f| bad(f, "d")).state(&[Reads::Spsel, Reads::Basepri, Reads::Masks, Reads::Apsr]),
    r("MSR (register)", "T1", "11110011100 0 nnnn 10 0 0 kk 00 xxxxxxxx")
        .kinds(&[('x', Kind::Values(SYSM)), ('k', Kind::Values(&[1, 2, 3]))])
        .u(|f| !is(f, 'k', 2) && f.get('x') > 3 || bad(f, "n"))
        .roles(Roles { fix: Some(msr_value), ..PLAIN }).values(STATUS).state(&[Reads::Spsel, Reads::Basepri, Reads::Masks]),
    // CPS [§C2.4.43]
    r("CPS", "T1", "10110110011 m 0 0 I F").u(|f| is(f, 'I', 0) && is(f, 'F', 0)).it(always).state(&[Reads::Masks]),
    // The barriers [§C2.4.58, §C2.4.59, §C2.4.65, §C2.4.44, §C2.4.212, §C2.4.146]
    r("DMB", "T1", "111100111011 1111 10 0 0 1111 0101 oooo"),
    r("DSB", "T1", "111100111011 1111 10 0 0 1111 0100 oooo"),
    r("ISB", "T1", "111100111011 1111 10 0 0 1111 0110 oooo"),
    r("CSDB", "T1", "111100111010 1111 10 0 0 0 000 00010100").it(always),
    r("SSBB", "T1", "111100111011 1111 10 0 0 1111 01000000").it(always),
    r("PSSBB", "T1", "111100111011 1111 10 0 0 1111 01000100").it(always),
    // SVC [§C2.4.242]
    r("SVC", "T1", "11011111 iiiiiiii"),
    // The hints [§C2.4.493, §C2.4.179, §C2.4.490, §C2.4.491]
    r("YIELD", "T1", "1011111100010000").rulings(&[NO_OPERATION]),
    r("YIELD", "T2", "111100111010 1111 10 0 0 0 000 00000001").rulings(&[NO_OPERATION]),
    r("SEV", "T1", "1011111101000000"),
    r("SEV", "T2", "111100111010 1111 10 0 0 0 000 00000100"),
    r("WFE", "T1", "1011111100100000"),
    r("WFE", "T2", "111100111010 1111 10 0 0 0 000 00000010"),
    r("WFI", "T1", "1011111100110000"),
    r("WFI", "T2", "111100111010 1111 10 0 0 0 000 00000011"),
    // NOCP [§C2.3.1]: the coprocessor space but `hw1[9:8]` 11; VLLDM and VLSTM, of the Security Extension, aren't
    // this ISA's.
    r("NOCP", "T1", "111 o 110 b pppppppp qqqqqqqqqqqqqqqq").foreign(vlldm),
    r("NOCP", "T2", "111 o 1110 pppppppp qqqqqqqqqqqqqqqq"),
    // LDR (immediate) [§C2.4.78]
    r("LDR (immediate)", "T1", "01101 iiiii nnn ttt").roles(LOAD),
    r("LDR (immediate)", "T2", "10011 ttt iiiiiiii").state(&[Reads::Spsel]),
    r("LDR (immediate)", "T3", "111110001101 nnnn tttt iiiiiiiiiiii").pc(|f| pc(f, "t")).roles(LOAD),
    r("LDR (immediate)", "T4", "111110000101 nnnn tttt 1 P U W iiiiiiii")
        .u(|f| !pc(f, "n") && is(f, 'W', 1) && f.get('n') == f.get('t')).pc(|f| pc(f, "t")).roles(LOAD),
    // LDR (literal) [§C2.4.79]
    r("LDR (literal)", "T1", "01001 ttt iiiiiiii").state(&[Reads::Pc]),
    r("LDR (literal)", "T2", "11111000 U 1011111 tttt iiiiiiiiiiii").pc(|f| pc(f, "t")).state(&[Reads::Pc]),
    // LDR (register) [§C2.4.80]
    r("LDR (register)", "T1", "0101100 mmm nnn ttt").roles(INDEXED),
    r("LDR (register)", "T2", "111110000101 nnnn tttt 000000 ii mmmm").u(|f| !pc(f, "n") && bad(f, "m")).pc(|f| pc(f, "t"))
        .roles(INDEXED),
    // LDRB [§C2.4.81-83]
    r("LDRB (immediate)", "T1", "01111 iiiii nnn ttt").roles(LOAD),
    r("LDRB (immediate)", "T2", "111110001001 nnnn tttt iiiiiiiiiiii").u(|f| sp(f, "t")).roles(LOAD),
    r("LDRB (immediate)", "T3", "111110000001 nnnn tttt 1 P U W iiiiiiii").u(puw_load).roles(LOAD),
    r("LDRB (literal)", "T1", "11111000 U 0011111 tttt iiiiiiiiiiii").u(|f| sp(f, "t")).state(&[Reads::Pc]),
    r("LDRB (register)", "T1", "0101110 mmm nnn ttt").roles(INDEXED),
    r("LDRB (register)", "T2", "111110000001 nnnn tttt 000000 ii mmmm").u(|f| sp(f, "t") || !pc(f, "n") && bad(f, "m"))
        .roles(INDEXED),
    // LDRH [§C2.4.90-92]
    r("LDRH (immediate)", "T1", "10001 iiiii nnn ttt").roles(LOAD),
    r("LDRH (immediate)", "T2", "111110001011 nnnn tttt iiiiiiiiiiii").u(|f| sp(f, "t")).roles(LOAD),
    r("LDRH (immediate)", "T3", "111110000011 nnnn tttt 1 P U W iiiiiiii").u(puw_load).roles(LOAD),
    r("LDRH (literal)", "T1", "11111000 U 0111111 tttt iiiiiiiiiiii").u(|f| sp(f, "t")).state(&[Reads::Pc]),
    r("LDRH (register)", "T1", "0101101 mmm nnn ttt").roles(INDEXED),
    r("LDRH (register)", "T2", "111110000011 nnnn tttt 000000 ii mmmm").u(|f| sp(f, "t") || !pc(f, "n") && bad(f, "m"))
        .roles(INDEXED),
    // LDRSB [§C2.4.94-96]
    r("LDRSB (immediate)", "T1", "111110011001 nnnn tttt iiiiiiiiiiii").u(|f| sp(f, "t")).roles(LOAD),
    r("LDRSB (immediate)", "T2", "111110010001 nnnn tttt 1 P U W iiiiiiii").u(puw_load).roles(LOAD),
    r("LDRSB (literal)", "T1", "11111001 U 0011111 tttt iiiiiiiiiiii").u(|f| sp(f, "t")).state(&[Reads::Pc]),
    r("LDRSB (register)", "T1", "0101011 mmm nnn ttt").roles(INDEXED),
    r("LDRSB (register)", "T2", "111110010001 nnnn tttt 000000 ii mmmm").u(|f| sp(f, "t") || !pc(f, "n") && bad(f, "m"))
        .roles(INDEXED),
    // LDRSH [§C2.4.98-100]
    r("LDRSH (immediate)", "T1", "111110011011 nnnn tttt iiiiiiiiiiii").u(|f| sp(f, "t")).roles(LOAD),
    r("LDRSH (immediate)", "T2", "111110010011 nnnn tttt 1 P U W iiiiiiii").u(puw_load).roles(LOAD),
    r("LDRSH (literal)", "T1", "11111001 U 0111111 tttt iiiiiiiiiiii").u(|f| sp(f, "t")).state(&[Reads::Pc]),
    r("LDRSH (register)", "T1", "0101111 mmm nnn ttt").roles(INDEXED),
    r("LDRSH (register)", "T2", "111110010011 nnnn tttt 000000 ii mmmm").u(|f| sp(f, "t") || !pc(f, "n") && bad(f, "m"))
        .roles(INDEXED),
    // STR [§C2.4.224, §C2.4.225]
    r("STR (immediate)", "T1", "01100 iiiii nnn ttt").reads("t").roles(LOAD),
    r("STR (immediate)", "T2", "10010 ttt iiiiiiii").reads("t").state(&[Reads::Spsel]),
    r("STR (immediate)", "T3", "111110001100 nnnn tttt iiiiiiiiiiii").reads("t").u(|f| pc(f, "t")).roles(LOAD).rulings(&[PC_BASE]),
    r("STR (immediate)", "T4", "111110000100 nnnn tttt 1 P U W iiiiiiii").reads("t")
        .u(puw_store_word).roles(LOAD).rulings(&[PC_BASE]),
    r("STR (register)", "T1", "0101000 mmm nnn ttt").reads("t").roles(INDEXED),
    r("STR (register)", "T2", "111110000100 nnnn tttt 000000 ii mmmm").reads("t").u(|f| pc(f, "t") || bad(f, "m"))
        .roles(INDEXED).rulings(&[PC_BASE]),
    // STRB [§C2.4.226, §C2.4.227]
    r("STRB (immediate)", "T1", "01110 iiiii nnn ttt").reads("t").roles(LOAD),
    r("STRB (immediate)", "T2", "111110001000 nnnn tttt iiiiiiiiiiii").reads("t").u(store_t).roles(LOAD).rulings(&[PC_BASE]),
    r("STRB (immediate)", "T3", "111110000000 nnnn tttt 1 P U W iiiiiiii").reads("t").u(puw_store).roles(LOAD).rulings(&[PC_BASE]),
    r("STRB (register)", "T1", "0101010 mmm nnn ttt").reads("t").roles(INDEXED),
    r("STRB (register)", "T2", "111110000000 nnnn tttt 000000 ii mmmm").reads("t").u(|f| bad(f, "tm")).roles(INDEXED).rulings(&[PC_BASE]),
    // STRH [§C2.4.233, §C2.4.234]
    r("STRH (immediate)", "T1", "10000 iiiii nnn ttt").reads("t").roles(LOAD),
    r("STRH (immediate)", "T2", "111110001010 nnnn tttt iiiiiiiiiiii").reads("t").u(store_t).roles(LOAD).rulings(&[PC_BASE]),
    r("STRH (immediate)", "T3", "111110000010 nnnn tttt 1 P U W iiiiiiii").reads("t").u(puw_store).roles(LOAD).rulings(&[PC_BASE]),
    r("STRH (register)", "T1", "0101001 mmm nnn ttt").reads("t").roles(INDEXED),
    r("STRH (register)", "T2", "111110000010 nnnn tttt 000000 ii mmmm").reads("t").u(|f| bad(f, "tm")).roles(INDEXED).rulings(&[PC_BASE]),
    // LDRD, STRD [§C2.4.85, §C2.4.86, §C2.4.229]
    r("LDRD (immediate)", "T1", "1110100 P U 1 W 1 nnnn tttt TTTT iiiiiiii")
        .u(|f| !not_dual(f) && (is(f, 'W', 1) && (f.get('n') == f.get('t') || f.get('n') == f.get('T'))
            || bad(f, "tT") || f.get('t') == f.get('T')))
        .roles(LOAD).rulings(&[DUAL_UNDEFINED, UNALIGNED_DUAL]),
    r("LDRD (literal)", "T1", "1110100 P U 1 W 1 1111 tttt TTTT iiiiiiii")
        .u(|f| !not_dual(f) && (bad(f, "tT") || f.get('t') == f.get('T') || is(f, 'W', 1)))
        .roles(Roles { pc_aligned: |f| !not_dual(f), ..PLAIN }).state(&[Reads::Pc]),
    r("STRD (immediate)", "T1", "1110100 P U 1 W 0 nnnn tttt TTTT iiiiiiii").reads("tT")
        .u(|f| !not_dual(f) && (is(f, 'W', 1) && (f.get('n') == f.get('t') || f.get('n') == f.get('T')) || pc(f, "n") || bad(f, "tT")))
        .roles(LOAD).rulings(&[DUAL_UNDEFINED, UNALIGNED_DUAL]),
    // LDM, LDMDB, STM, STMDB, PUSH, POP [§C2.4.76, §C2.4.77, §C2.4.222, §C2.4.223]
    r("LDM, LDMIA, LDMFD", "T1", "11001 nnn rrrrrrrr").kinds(LIST).u(|f| f.get('r') == 0).roles(LOAD).rulings(&[UNALIGNED]),
    r("LDM, LDMIA, LDMFD", "T2", "1110100010 W 1 nnnn P M 0 rrrrrrrrrrrrr").kinds(LIST)
        .u(|f| pc(f, "n") || count(f) < 2 || is(f, 'P', 1) && is(f, 'M', 1) || is(f, 'W', 1) && listed(f))
        .pc(|f| is(f, 'P', 1)).roles(LOAD).rulings(&[UNALIGNED]),
    r("LDM, LDMIA, LDMFD", "T3", "1011110 P rrrrrrrr").kinds(LIST).u(|f| count(f) < 1).pc(|f| is(f, 'P', 1)).state(&[Reads::Spsel]),
    r("LDMDB, LDMEA", "T1", "1110100100 W 1 nnnn P M 0 rrrrrrrrrrrrr").kinds(LIST)
        .u(|f| pc(f, "n") || count(f) < 2 || is(f, 'P', 1) && is(f, 'M', 1) || is(f, 'W', 1) && listed(f))
        .pc(|f| is(f, 'P', 1)).roles(LOAD).rulings(&[UNALIGNED]),
    // A listed base but the lowest stores an UNKNOWN value.
    r("STM, STMIA, STMEA", "T1", "11000 nnn rrrrrrrr").kinds(LIST)
        .u(|f| f.get('r') == 0 || f.get('r') >> f.get('n') & 1 == 1 && f.get('r') & ((1 << f.get('n')) - 1) != 0)
        .roles(LOAD).rulings(&[UNALIGNED]),
    r("STM, STMIA, STMEA", "T2", "1110100010 W 0 nnnn 0 M 0 rrrrrrrrrrrrr").kinds(LIST)
        .u(|f| pc(f, "n") || count(f) < 2 || is(f, 'W', 1) && listed(f)).roles(LOAD).rulings(&[UNALIGNED]),
    r("STMDB, STMFD", "T1", "1110100100 W 0 nnnn 0 M 0 rrrrrrrrrrrrr").kinds(LIST)
        .u(|f| pc(f, "n") || count(f) < 2 || is(f, 'W', 1) && listed(f)).roles(LOAD).rulings(&[UNALIGNED]),
    r("STMDB, STMFD", "T2", "1011010 M rrrrrrrr").kinds(LIST).u(|f| count(f) < 1).state(&[Reads::Spsel]),
    // B [§C2.4.19]
    r("B", "T1", "1101 cccc iiiiiiii").it(always).pc(always).state(&[Reads::Pc]),
    r("B", "T2", "11100 iiiiiiiiiii").pc(always).state(&[Reads::Pc]),
    r("B", "T3", "11110 S cccc iiiiii 10 J 0 K jjjjjjjjjjj").it(always).pc(always).state(&[Reads::Pc]),
    r("B", "T4", "11110 S iiiiiiiiii 10 J 1 K jjjjjjjjjjj").pc(always).state(&[Reads::Pc]),
    // BL [§C2.4.26]
    r("BL", "T1", "11110 S iiiiiiiiii 11 J 1 K jjjjjjjjjjj").pc(always).state(&[Reads::Pc]),
    // BX [§C2.4.29]: BXNS is the Security Extension's.
    r("BX, BXNS", "T1", "010001110 mmmm N 00").u(|f| bad(f, "m")).pc(always).foreign(|f| is(f, 'N', 1))
        .roles(TARGET),
    // IT [§C2.4.66]
    r("IT", "T1", "10111111 cccc kkkk").kinds(&[('c', Kind::Values(FIRSTCOND)), ('k', Kind::Mask)])
        .u(|f| is(f, 'c', 14) && f.get('k').count_ones() != 1).it(always),
    // BLX [§C2.4.27]: BLXNS is the Security Extension's.
    r("BLX, BLXNS", "T1", "010001111 mmmm N 00").u(|f| bad(f, "m")).pc(always).foreign(|f| is(f, 'N', 1))
        .roles(TARGET).state(&[Reads::Pc]),
    // CBNZ, CBZ [§C2.4.31]
    r("CBNZ, CBZ", "T1", "1011 o 0 i 1 iiiii nnn").it(always).pc(always).state(&[Reads::Pc]),
    // TBB, TBH [§C2.4.249]
    r("TBB, TBH", "T1", "111010001101 nnnn 1111 0000 000 H mmmm").u(|f| sp(f, "n") || bad(f, "m")).pc(always)
        .roles(INDEXED).state(&[Reads::Pc]),
    // NOP [§C2.4.130]
    r("NOP", "T1", "1011111100000000"),
    r("NOP", "T2", "111100111010 1111 10 0 0 0 000 00000000"),
    // BKPT [§C2.4.25]
    r("BKPT", "T1", "10111110 iiiiiiii").rulings(&[BKPT]),
    // UDF [§C2.4.259]
    r("UDF", "T1", "11011110 iiiiiiii"),
    r("UDF", "T2", "111101111111 jjjj 1010 iiiiiiiiiiii"),
];

/// The registers of a 32-bit load or store multiple's list but the pc, which is no base: `M:'0':register_list`, `r`
/// the 13 bits.
fn registers(f: Fields) -> u32 {
    f.get('M') << 14 | f.get('r')
}

/// Whether the base `n` is in the list of a 32-bit load or store multiple.
fn listed(f: Fields) -> bool {
    registers(f) >> f.get('n') & 1 == 1
}

/// VLLDM and VLSTM, the lazy FP context instructions of the Security Extension: `hw1` 1110 1100 001 L Rn, `hw2`
/// 0000 1010 and should-be zeros.
fn vlldm(f: Fields) -> bool {
    is(f, 'o', 0) && is(f, 'b', 0) && f.get('p') & 0xE0 == 0x20 && f.get('q') & 0xFF00 == 0x0A00
}

/// The helpers run at compile time for [`RULES`]; these tests run them once more, at run time.
#[cfg(test)]
mod tests {
    use super::*;

    /// The rule's verdicts on `word`: UNPREDICTABLE, and its monitor.
    fn verdict(rule: &Rule, word: u32) -> (bool, Monitor) {
        (
            (rule.unpredictable)(rule.fields_of(word)),
            rule.roles.monitor,
        )
    }

    #[test]
    fn the_helpers_build_their_rules() {
        let dsp = dsp3("X", "dddd nnnn mmmm 0000");
        assert_eq!(verdict(&dsp, 0), (false, Monitor::Open));
        assert!(verdict(&dsp, 0xD000).0, "Rd SP");
        assert!(verdict(&mla("X", "aaaa dddd nnnn mmmm"), 0xD000).0, "Ra SP");
        assert!(
            verdict(&long("X", "llll hhhh nnnn mmmm"), 0x1100).0,
            "RdHi RdLo"
        );
        let ldrex = acquire("X", "nnnn tttt 0000 0000", ANYWHERE);
        assert_eq!(verdict(&ldrex, 0x0D00), (true, Monitor::Anywhere), "Rt SP");
        let strexb = store_exclusive("X", "nnnn tttt dddd 0000", 1);
        assert_eq!(
            verdict(&strexb, 0x0120),
            (false, Monitor::Store { size: 1, imm: None })
        );
        assert_eq!(
            exclusive(4, Some('i')).monitor,
            Monitor::Store {
                size: 4,
                imm: Some('i')
            }
        );
        let ldrt = unprivileged("X", "nnnn tttt", load_t);
        assert_eq!(
            verdict(&ldrt, 0xFD),
            (true, Monitor::Open),
            "LDRB (literal) of SP"
        );
        assert_eq!(ldrt.roles.base, Some('n'));
    }

    /// The rule of `instruction`'s `encoding`.
    fn of(instruction: &str, encoding: &str) -> &'static Rule {
        RULES
            .iter()
            .find(|r| r.instruction == instruction && r.encoding == encoding)
            .unwrap()
    }

    #[test]
    fn an_unshifted_mov_of_sp_to_sp_is_unpredictable_and_one_of_another_register_to_sp_is_not() {
        // MOV.W SP, SP and MOV.W SP, R0: S 0, no shift [DDI0553 rB.z §C2.4.120].
        let mov = of("MOV (register)", "T3");
        assert!(verdict(mov, 0xEA4F_0D0D).0);
        assert!(!verdict(mov, 0xEA4F_0D00).0);
    }

    #[test]
    fn vlldm_and_vlstm_are_another_extensions() {
        let nocp = of("NOCP", "T1");
        let foreign = |word| (nocp.foreign)(nocp.fields_of(word));
        assert!(foreign(0xEC31_0A00), "VLLDM r1");
        assert!(foreign(0xEC21_0A00), "VLSTM r1");
        assert!(!foreign(0xEC31_0B00), "coprocessor 11");
        assert!(!foreign(0xED31_0A00));
    }

    #[test]
    fn a_rule_takes_each_of_its_parts() {
        let rule = r("X", "T9", "nnnn")
            .u(always)
            .it(always)
            .pc(always)
            .foreign(always)
            .roles(TARGET)
            .kinds(LIST);
        let letters = super::super::letters("nnnn");
        let f = Fields::new(0, &letters);
        assert!(
            (rule.unpredictable)(f) && (rule.in_it)(f) && (rule.writes_pc)(f) && (rule.foreign)(f)
        );
        assert_eq!((rule.roles.target, rule.kinds), (Some('m'), LIST));
        assert_eq!(
            (rule.instruction, rule.encoding, rule.pattern),
            ("X", "T9", "nnnn")
        );
    }
}
