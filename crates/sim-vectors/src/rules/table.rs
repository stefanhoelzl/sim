//! The rules, one per encoding of the decode tables, in the tables' order, each from its instruction's section of
//! DDI0553 rB.z §C2.4 (its encoding diagram, "Decode for this encoding", and the UNPREDICTABLE lines of its operation)
//! for a PE without the Security Extension and the FPU. Register letters: `d` `n` `m` `t` `T` (`Rt2`) `a` (`Ra`) `l`
//! (`RdLo`) `h` (`RdHi`) `s` (`Rs`); `c` a condition; `y` a shift type with its amount `i` (`DecodeImmShift`); `i` a
//! modified immediate where the section calls `T32ExpandImm`; `r` a register list. Each rule's field functions come with
//! the UNPREDICTABLE lines they follow, quoted at the rule or at its helper, and the section, at the rule or its group.

use super::{
    Corner, Fields, Function, Kind, LIST, MOD, Monitor, NO_PC, NO_SP, NO_SP_PC, PLAIN, Pick, Reads,
    Roles, Rule, Ruling, SHIFT, Sets, always, every_case, is, pc, r,
};
use crate::cases::condition_passed;
use crate::format::{Exception, State};
use crate::plan::values::{BITS, BOUNDED, DIVISION, HALVES, IMMEDIATE, LANES, SATURATING, STATUS};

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

/// Rd of a flag-setting data-processing instruction: "d == 13 || (d == 15 && S == '0')"; Rd 15 with S 1 is the
/// comparison's encoding.
const FLAG_SETTING: Function = Function::forbid(|f, d| d == 13 || d == 15 && is(f, 'S', 0));

/// Rd of a flag-setting instruction of SP: "d == 15 && S == '0'".
const PC_WITHOUT_S: Function = Function::forbid(|f, d| d == 15 && is(f, 'S', 0));

/// The shift type of an instruction of SP, after Rd and the amount: `d == 13 && (shift_t != SRType_LSL || shift_n > 3)`
/// (`DecodeImmShift`).
const SP_SHIFT: Function = Function::forbid(|f, y| is(f, 'd', 13) && (y != 0 || f.get('i') > 3));

/// Rm's copy `k` (`Rm2`): "if Rm != Rm2 then UNPREDICTABLE", and neither SP nor the pc.
const COPY_OF_M: Function = Function::forbid(|f, k| k != f.get('m') || matches!(k, 13 | 15));

/// UBFX's and SBFX's width after the lsb `i`: "msbit = lsbit + widthminus1; if msbit > 31 then UNPREDICTABLE". Chosen:
/// msbit 31.
const WIDTH: Function = Function::forbid(|f, w| f.get('i') + w > 31).choose(&[|f| 31 - f.get('i')]);

/// BFI's and BFC's msb after the lsb `i`: "if msbit < lsbit then UNPREDICTABLE". Chosen: msbit at lsbit.
const MSB: Function = Function::forbid(|f, msb| msb < f.get('i')).choose(&[|f| f.get('i')]);

/// The three-register instructions of the DSP extension, each section's "if d IN {13,15} || n IN {13,15} || m IN
/// {13,15} then UNPREDICTABLE".
const fn dsp3(instruction: &'static str, pattern: &'static str) -> Rule {
    r(instruction, "T1", pattern).functions(&[("dnm", NO_SP_PC)])
}

/// The multiply-accumulates whose Ra 15 is another instruction ("if Ra == '1111' then SEE"), each section's "if d IN
/// {13,15} || n IN {13,15} || m IN {13,15} || a == 13 then UNPREDICTABLE".
const fn mla(instruction: &'static str, pattern: &'static str) -> Rule {
    r(instruction, "T1", pattern).functions(&[("dnm", NO_SP_PC), ("a", NO_SP)])
}

/// The long multiplies, each section's "if dLo IN {13,15} || dHi IN {13,15} || n IN {13,15} || m IN {13,15} then
/// UNPREDICTABLE; if dHi == dLo then UNPREDICTABLE".
const fn long(instruction: &'static str, pattern: &'static str) -> Rule {
    r(instruction, "T1", pattern).functions(LONG)
}

/// The long multiplies' registers: `RdHi` after `RdLo`.
const LONG: &[(&str, Function)] = &[
    ("nlm", NO_SP_PC),
    (
        "h",
        Function::forbid(|f, h| matches!(h, 13 | 15) || h == f.get('l')),
    ),
];

/// A load-acquire or the load-exclusives without offset, each section's "if t IN {13,15} || n == 15 then
/// UNPREDICTABLE".
const fn acquire(instruction: &'static str, pattern: &'static str, roles: Roles) -> Rule {
    r(instruction, "T1", pattern)
        .functions(&[("n", NO_PC), ("t", NO_SP_PC)])
        .roles(roles)
}

/// The status register of a store-exclusive: "d IN {13,15}", "if d == n || d == t then UNPREDICTABLE".
const STATUS_REGISTER: Function =
    Function::forbid(|f, d| matches!(d, 13 | 15) || d == f.get('n') || d == f.get('t'));

/// A store-exclusive of `size` bytes without offset, each section's "if d IN {13,15} || t IN {13,15} || n == 15 then
/// UNPREDICTABLE; if d == n || d == t then UNPREDICTABLE".
const fn store_exclusive(instruction: &'static str, pattern: &'static str, size: u8) -> Rule {
    r(instruction, "T1", pattern)
        .functions(&[("n", NO_PC), ("t", NO_SP_PC), ("d", STATUS_REGISTER)])
        .roles(exclusive(size, None))
        .reads("t")
}

/// An unprivileged load or store, of the field functions `functions`. Its Rn 15 is the literal form of the load (`SEE
/// ... (literal)`), and UNDEFINED for the store ([`PC_BASE`]).
const fn unprivileged(
    instruction: &'static str,
    pattern: &'static str,
    functions: &'static [(&'static str, Function)],
) -> Rule {
    r(instruction, "T1", pattern)
        .functions(functions)
        .roles(LOAD)
}

/// LDRT's Rt: "if t IN {13,15} then UNPREDICTABLE" [§C2.4.102 p.712]; with Rn 15 the literal form, LDR (literal)'s.
const LDRT_T: Function = Function::forbid(|f, t| !is(f, 'n', 15) && matches!(t, 13 | 15));

/// An unprivileged load of a byte or halfword's Rt: "if t IN {13,15} then UNPREDICTABLE"; with Rn 15 the literal form,
/// whose Rt 15 is a preload ("if t == 13 then UNPREDICTABLE").
const LOAD_T: Function = Function::forbid(|f, t| {
    if is(f, 'n', 15) {
        t == 13
    } else {
        matches!(t, 13 | 15)
    }
});

/// An index register `m` after the base `n`: "if m IN {13,15} then UNPREDICTABLE"; with Rn 15 the encoding is "SEE ...
/// (literal)", whose imm12 Rm is.
const INDEX: Function = Function::forbid(|f, m| !is(f, 'n', 15) && matches!(m, 13 | 15));

/// The P, U, W form of a load of a byte or halfword (T3, T2): "if t == 13 || (t == 15 && W == '1') || (wback && n == t)
/// then UNPREDICTABLE". (Its Rn 15, the literal form, is the literal encoding's, a more specific pattern of the tables.)
/// With P 0 and W 0 it's UNDEFINED too, so UNPREDICTABLE [DDI0553 rB.z §C1.3.4 p.463 RNZWQ], as the stores are.
const PUW_LOAD: &[(&str, Function)] = &[
    ("t", NO_SP),
    (
        "W",
        Function::forbid(|f, w| w == 1 && (is(f, 't', 15) || f.get('n') == f.get('t'))),
    ),
];

/// The writeback of a store, after Rn and Rt: "wback && n == t" [DDI0553 rB.z §C2.4.224-234], or into the pc
/// [§C1.4.3 p.468 RDRSS]: UNDEFINED too, so UNPREDICTABLE [§C1.3.4 p.463 RNZWQ].
const STORE_WRITEBACK: Function =
    Function::forbid(|f, w| w == 1 && (is(f, 'n', 15) || f.get('n') == f.get('t')));

/// The P, U, W form of a store of a byte or halfword (T3): "if t IN {13,15} || (wback && n == t) then UNPREDICTABLE",
/// and [`STORE_WRITEBACK`].
const PUW_STORE: &[(&str, Function)] = &[("t", NO_SP_PC), ("W", STORE_WRITEBACK)];

/// Whether a dual load or store is unindexed without writeback: an encoding of the exclusives' space (`SEE
/// "Related encodings"`), UNDEFINED where none is.
fn not_dual(f: Fields) -> bool {
    is(f, 'P', 0) && is(f, 'W', 0)
}

/// A dual load's or store's Rt, not of the exclusives' space: "if wback && (n == t || n == t2) then UNPREDICTABLE";
/// "t IN {13,15}".
const DUAL_T: Function = Function::forbid(|f, t| {
    !not_dual(f) && (is(f, 'W', 1) && f.get('n') == t || matches!(t, 13 | 15))
});

/// A dual load's or store's Rt2 as [`DUAL_T`]'s Rt: "wback && n == t2", "t2 IN {13,15}".
fn dual_t2(f: Fields, t2: u32) -> bool {
    !not_dual(f) && (is(f, 'W', 1) && f.get('n') == t2 || matches!(t2, 13 | 15))
}

/// The list of a load or store multiple of one register at least, the pc `P` and LR `M` among them: "if
/// BitCount(registers) < 1 then UNPREDICTABLE". Chosen: one register.
const AT_LEAST_ONE: Function =
    Function::forbid(|f, r| r.count_ones() + f.get('P') + f.get('M') < 1)
        .choose(&[|f| 1 >> (f.get('P') + f.get('M'))]);

/// The list of a 32-bit load or store multiple, `registers` `P:M:'0':register_list`: "BitCount(registers) < 2", "if
/// wback && registers[n] == '1' then UNPREDICTABLE". Chosen: two registers, and, of a base in the list (Rn up to 12), the
/// base listed beside the next one; of another base, the empty list, which the count forbids, so nothing.
const AT_LEAST_TWO: Function = Function::forbid(|f, r| {
    r.count_ones() + f.get('P') + f.get('M') < 2 || is(f, 'W', 1) && r >> f.get('n') & 1 == 1
})
.choose(&[
    |f| 0b11 >> (f.get('P') + f.get('M')),
    |f| match f.get('n') {
        n @ 0..=11 => 0b11 << n,
        12 => 0b11 << 11,
        _ => 0,
    },
]);

/// LR's bit `M` of a 32-bit load or store multiple: "(P == '1' && M == '1')", and "wback && registers[n] == '1'" of a
/// base LR.
const LR_LISTED: Function =
    Function::forbid(|f, m| m == 1 && (is(f, 'P', 1) || is(f, 'W', 1) && is(f, 'n', 14)));

/// STM T1's list: "if BitCount(registers) < 1 then UNPREDICTABLE", and a base listed but the lowest, which stores an
/// UNKNOWN value [DDI0553 rB.z §C2.4.222 p.907]. Chosen: the base alone, the lowest; and a list without it, every other
/// register.
const BASE_LOWEST: Function =
    Function::forbid(|f, r| r == 0 || r >> f.get('n') & 1 == 1 && r.trailing_zeros() != f.get('n'))
        .choose(&[|f| 1 << f.get('n'), |f| 0xFF & !(1 << f.get('n'))]);

/// A PLDW with Rn 15: PLD (literal)'s encoding with its bit 21, a (0), set.
const PLDW_LITERAL: Function = Function::forbid(|f, n| n == 15 && is(f, 'W', 1));

/// The values of an operand at the bounds of its operation with the plain immediate `i`: equal to it (a comparison's
/// Z, a subtraction's 0), one below it (the borrow), its negative (an addition's 0 and carry), and its complement (an
/// AND's 0, an EOR's ones, an addition's -1).
const AROUND_PLAIN: &[Pick] = &[
    |f| f.get('i'),
    |f| f.get('i').wrapping_sub(1),
    |f| f.get('i').wrapping_neg(),
    |f| !f.get('i'),
];

/// The modified immediate `i:imm3:imm8` [DDI0553 rB.z §E2.1.399, `T32ExpandImm`].
fn expanded(f: Fields) -> u32 {
    let imm = f.get('i');
    let byte = imm & 0xFF;
    match imm >> 8 {
        0 => byte,
        1 => byte << 16 | byte,
        2 => byte << 24 | byte << 8,
        3 => byte * 0x0101_0101,
        _ => (0x80 | imm & 0x7F).rotate_right(imm >> 7),
    }
}

/// [`AROUND_PLAIN`]'s values around the modified immediate, [`expanded`].
const AROUND_MODIFIED: &[Pick] = &[
    expanded,
    |f| expanded(f).wrapping_sub(1),
    |f| expanded(f).wrapping_neg(),
    |f| !expanded(f),
];

/// A value whose shift by the word of `f` (LSL by `i`, or ASR with `b` 1) is `v`, as far as 32 bits hold it.
fn unshifted(f: Fields, v: i64) -> u32 {
    let shifted = if f.get('b') == 1 {
        v << f.get('i')
    } else {
        v >> f.get('i')
    };
    u32::try_from(shifted & 0xFFFF_FFFF).unwrap_or(0)
}

/// The bound of an unsigned saturation to `w` bits, or of a signed one to `w` + 1.
fn bound(f: Fields) -> i64 {
    1i64 << f.get('w')
}

/// SSAT's operand at the bounds of a signed saturation to `w` + 1 bits: the largest and one more, the smallest and one
/// less.
const SIGNED_BOUNDS: &[Pick] = &[
    |f| unshifted(f, bound(f) - 1),
    |f| unshifted(f, bound(f)),
    |f| unshifted(f, -bound(f)),
    |f| unshifted(f, -bound(f) - 1),
];

/// USAT's at the bounds of an unsigned saturation to `w` bits: the largest and one more, 0 and one less.
const UNSIGNED_BOUNDS: &[Pick] = &[
    |f| unshifted(f, bound(f) - 1),
    |f| unshifted(f, bound(f)),
    |f| unshifted(f, 0),
    |f| unshifted(f, -1),
];

/// The halfwords `low` and `high`, each its 16 low bits.
fn halves(low: i64, high: i64) -> u32 {
    let half = |v: i64| u32::try_from(v & 0xFFFF).unwrap_or(0);
    half(high) << 16 | half(low)
}

/// SSAT16's operand: the low halfword at one bound of a signed saturation to `w` + 1 bits, the high one at the other.
const SIGNED_HALVES: &[Pick] = &[
    |f| halves(bound(f) - 1, -bound(f)),
    |f| halves(bound(f), -bound(f) - 1),
    |f| halves(-bound(f), bound(f) - 1),
    |f| halves(-bound(f) - 1, bound(f)),
];

/// USAT16's, of an unsigned saturation to `w` bits.
const UNSIGNED_HALVES: &[Pick] = &[
    |f| halves(bound(f) - 1, 0),
    |f| halves(bound(f), -1),
    |f| halves(0, bound(f) - 1),
    |f| halves(-1, bound(f)),
];

/// Every rule.
#[rustfmt::skip]
pub(crate) static RULES: [Rule; 309] = [
    // ADD (immediate) [§C2.4.5]
    r("ADD (immediate)", "T1", "0001110 iii nnn ddd").values(IMMEDIATE).chosen('n', AROUND_PLAIN),
    r("ADD (immediate)", "T2", "00110 ddd iiiiiiii").reads("d").values(IMMEDIATE).chosen('d', AROUND_PLAIN),
    // p.538: "if d == 13 || (d == 15 && S == '0') || n == 15 then UNPREDICTABLE".
    r("ADD (immediate)", "T3", "11110 i 0 1000 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("n", NO_PC), ("d", FLAG_SETTING)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // p.538: "if d IN {13,15} then UNPREDICTABLE".
    r("ADD (immediate)", "T4", "11110 i 1 0000 0 nnnn 0 iii dddd iiiiiiii")
        .functions(&[("d", NO_SP_PC)]).values(IMMEDIATE).chosen('n', AROUND_PLAIN),
    // ADD (SP plus immediate) [§C2.4.3]
    r("ADD (SP plus immediate)", "T1", "10101 ddd iiiiiiii").state(&[Reads::Spsel]),
    r("ADD (SP plus immediate)", "T2", "101100000 iiiiiii").state(&[Reads::Spsel]),
    // p.533: "if d == 15 && S == '0' then UNPREDICTABLE".
    r("ADD (SP plus immediate)", "T3", "11110 i 0 1000 S 1101 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("d", PC_WITHOUT_S)]).state(&[Reads::Spsel]),
    // p.533: "if d == 15 then UNPREDICTABLE".
    r("ADD (SP plus immediate)", "T4", "11110 i 1 0000 0 1101 0 iii dddd iiiiiiii")
        .functions(&[("d", NO_PC)]).state(&[Reads::Spsel]),
    // ADD (register) [§C2.4.7]
    r("ADD (register)", "T1", "0001100 mmm nnn ddd"),
    // p.542: "if d == 15 && m == 15 then UNPREDICTABLE".
    r("ADD (register)", "T2", "01000100 d mmmm ddd").reads("d")
        .functions(&[("m", Function::forbid(|f, m| is(f, 'd', 15) && m == 15))]).pc(|f| pc(f, "d")).roles(TO_SP),
    // p.543: "if d == 13 || (d == 15 && S == '0') || n == 15 || m IN {13,15} then UNPREDICTABLE".
    r("ADD (register)", "T3", "11101011000 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("n", NO_PC), ("d", FLAG_SETTING), ("m", NO_SP_PC)]),
    // CMN (immediate) [§C2.4.38] p.597: "if n == 15 then UNPREDICTABLE".
    r("CMN (immediate)", "T1", "11110 i 0 1000 1 nnnn 0 iii 1111 iiiiiiii").kinds(MOD)
        .functions(&[("n", NO_PC)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // CMP (immediate) [§C2.4.40] p.600: "if n == 15 then UNPREDICTABLE".
    r("CMP (immediate)", "T1", "00101 nnn iiiiiiii").values(IMMEDIATE).chosen('n', AROUND_PLAIN),
    r("CMP (immediate)", "T2", "11110 i 0 1101 1 nnnn 0 iii 1111 iiiiiiii").kinds(MOD)
        .functions(&[("n", NO_PC)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // MOV (immediate) [§C2.4.119] p.741, p.742: "if d IN {13,15} then UNPREDICTABLE".
    r("MOV (immediate)", "T1", "00100 ddd iiiiiiii"),
    r("MOV (immediate)", "T2", "11110 i 0 0010 S 1111 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("d", NO_SP_PC)]),
    r("MOV (immediate)", "T3", "11110 i 1 0010 0 jjjj 0 iii dddd iiiiiiii")
        .functions(&[("d", NO_SP_PC)]),
    // MOV (register) [§C2.4.120]
    r("MOV (register)", "T1", "01000110 d mmmm ddd").pc(|f| pc(f, "d")).roles(TO_SP),
    r("MOV (register)", "T2", "000 oo iiiii mmm ddd").kinds(&[('o', Kind::Shift('i'))])
        .it(|f| f.get('o') == 0 && f.get('i') == 0),
    // p.744: "if !setflags && (imm3:imm2:sr_type == '0000000') then if (d == 15 || m == 15 || (d == 13 && m == 13)) then
    // UNPREDICTABLE; else if (d IN {13,15} || m IN {13,15}) then UNPREDICTABLE". In pattern order S, imm3:imm2, Rd,
    // sr_type, Rm: Rd 13 is sr_type's to judge.
    r("MOV (register)", "T3", "11101010010 S 1111 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[
            ("d", NO_PC),
            ("y", Function::forbid(|f, y| is(f, 'd', 13) && (is(f, 'S', 1) || f.get('i') != 0 || y != 0))),
            ("m", Function::forbid(|f, m| {
                let unshifted = is(f, 'S', 0) && f.get('i') == 0 && f.get('y') == 0;
                m == 15 || m == 13 && (!unshifted || is(f, 'd', 13))
            })),
        ]).roles(TO_SP),
    // MUL [§C2.4.127] p.765: "if d IN {13,15} || n IN {13,15} || m IN {13,15} then UNPREDICTABLE".
    r("MUL", "T1", "0100001101 nnn ddd").reads("d"),
    r("MUL", "T2", "111110110000 nnnn 1111 dddd 0000 mmmm")
        .functions(&[("dnm", NO_SP_PC)]),
    // AND (immediate) [§C2.4.9] p.547: "if d == 13 || (d == 15 && S == '0') || n IN {13,15} then UNPREDICTABLE".
    r("AND (immediate)", "T1", "11110 i 0 0000 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("n", NO_SP_PC), ("d", FLAG_SETTING)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // AND (register) [§C2.4.10] p.550: "if d == 13 || (d == 15 && S == '0') || n IN {13,15} || m IN {13,15} then
    // UNPREDICTABLE".
    r("AND (register)", "T1", "0100000000 mmm ddd").reads("d"),
    r("AND (register)", "T2", "11101010000 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("nm", NO_SP_PC), ("d", FLAG_SETTING)]),
    // BIC (immediate) [§C2.4.23] p.575: "if d IN {13,15} || n IN {13,15} then UNPREDICTABLE".
    r("BIC (immediate)", "T1", "11110 i 0 0001 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("dn", NO_SP_PC)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // BIC (register) [§C2.4.24] p.578: "if d IN {13,15} || n IN {13,15} || m IN {13,15} then UNPREDICTABLE".
    r("BIC (register)", "T1", "0100001110 mmm ddd").reads("d"),
    r("BIC (register)", "T2", "11101010001 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("dnm", NO_SP_PC)]),
    // ORR (immediate) [§C2.4.133] p.775: "if Rn == '1111' then SEE "MOV (immediate)""; "if d IN {13,15} || n == 13 then
    // UNPREDICTABLE".
    r("ORR (immediate)", "T1", "11110 i 0 0010 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("n", NO_SP), ("d", NO_SP_PC)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // ORR (register) [§C2.4.134] p.778: "if d IN {13,15} || n == 13 || m IN {13,15} then UNPREDICTABLE".
    r("ORR (register)", "T1", "0100001100 mmm ddd").reads("d"),
    r("ORR (register)", "T2", "11101010010 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("n", NO_SP), ("dm", NO_SP_PC)]),
    // ORN (immediate) [§C2.4.131] p.771: "if d IN {13,15} || n == 13 then UNPREDICTABLE".
    r("ORN (immediate)", "T1", "11110 i 0 0011 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("n", NO_SP), ("d", NO_SP_PC)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // ORN (register) [§C2.4.132] p.773: "if d IN {13,15} || n == 13 || m IN {13,15} then UNPREDICTABLE".
    r("ORN (register)", "T1", "11101010011 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("n", NO_SP), ("dm", NO_SP_PC)]),
    // EOR (immediate) [§C2.4.60] p.634: "if d == 13 || (d == 15 && S == '0') || n IN {13,15} then UNPREDICTABLE".
    r("EOR (immediate)", "T1", "11110 i 0 0100 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("n", NO_SP_PC), ("d", FLAG_SETTING)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // EOR (register) [§C2.4.61] p.637: "if d == 13 || (d == 15 && S == '0') || n IN {13,15} || m IN {13,15} then
    // UNPREDICTABLE".
    r("EOR (register)", "T1", "0100000001 mmm ddd").reads("d"),
    r("EOR (register)", "T2", "11101010100 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("nm", NO_SP_PC), ("d", FLAG_SETTING)]),
    // MVN (immediate) [§C2.4.128] p.767: "if d IN {13,15} then UNPREDICTABLE".
    r("MVN (immediate)", "T1", "11110 i 0 0011 S 1111 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("d", NO_SP_PC)]),
    // MVN (register) [§C2.4.129] p.769: "if d IN {13,15} || m IN {13,15} then UNPREDICTABLE".
    r("MVN (register)", "T1", "0100001111 mmm ddd"),
    r("MVN (register)", "T2", "11101010011 S 1111 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("dm", NO_SP_PC)]),
    // TST (immediate) [§C2.4.252] p.961: "if n IN {13,15} then UNPREDICTABLE".
    r("TST (immediate)", "T1", "11110 i 0 0000 1 nnnn 0 iii 1111 iiiiiiii").kinds(MOD)
        .functions(&[("n", NO_SP_PC)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // TST (register) [§C2.4.253] p.962: "if n IN {13,15} || m IN {13,15} then UNPREDICTABLE".
    r("TST (register)", "T1", "0100001000 mmm nnn"),
    r("TST (register)", "T2", "11101010000 1 nnnn 0 iii 1111 ii yy mmmm").kinds(SHIFT)
        .functions(&[("nm", NO_SP_PC)]),
    // TEQ (immediate) [§C2.4.250] p.958: "if n IN {13,15} then UNPREDICTABLE".
    r("TEQ (immediate)", "T1", "11110 i 0 0100 1 nnnn 0 iii 1111 iiiiiiii").kinds(MOD)
        .functions(&[("n", NO_SP_PC)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // TEQ (register) [§C2.4.251] p.959: "if n IN {13,15} || m IN {13,15} then UNPREDICTABLE".
    r("TEQ (register)", "T1", "11101010100 1 nnnn 0 iii 1111 ii yy mmmm").kinds(SHIFT)
        .functions(&[("nm", NO_SP_PC)]),
    // ADC (immediate) [§C2.4.1] p.528: "if d IN {13,15} || n IN {13,15} then UNPREDICTABLE".
    r("ADC (immediate)", "T1", "11110 i 0 1010 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("dn", NO_SP_PC)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // ADC (register) [§C2.4.2] p.531: "if d IN {13,15} || n IN {13,15} || m IN {13,15} then UNPREDICTABLE".
    r("ADC (register)", "T1", "0100000101 mmm ddd").reads("d"),
    r("ADC (register)", "T2", "11101011010 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("dnm", NO_SP_PC)]),
    // SBC (immediate) [§C2.4.174] p.835: "if d IN {13,15} || n IN {13,15} then UNPREDICTABLE".
    r("SBC (immediate)", "T1", "11110 i 0 1011 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("dn", NO_SP_PC)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // SBC (register) [§C2.4.175] p.838: "if d IN {13,15} || n IN {13,15} || m IN {13,15} then UNPREDICTABLE".
    r("SBC (register)", "T1", "0100000110 mmm ddd").reads("d"),
    r("SBC (register)", "T2", "11101011011 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("dnm", NO_SP_PC)]),
    // SUB (immediate) [§C2.4.239]
    r("SUB (immediate)", "T1", "0001111 iii nnn ddd").values(IMMEDIATE).chosen('n', AROUND_PLAIN),
    r("SUB (immediate)", "T2", "00111 ddd iiiiiiii").reads("d").values(IMMEDIATE).chosen('d', AROUND_PLAIN),
    // p.942: "if d == 13 || (d == 15 && S == '0') || n == 15 then UNPREDICTABLE".
    r("SUB (immediate)", "T3", "11110 i 0 1101 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("n", NO_PC), ("d", FLAG_SETTING)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // p.942: "if d IN {13,15} then UNPREDICTABLE".
    r("SUB (immediate)", "T4", "11110 i 1 0101 0 nnnn 0 iii dddd iiiiiiii")
        .functions(&[("d", NO_SP_PC)]).values(IMMEDIATE).chosen('n', AROUND_PLAIN),
    // SUB (register) [§C2.4.241] p.946: "if d == 13 || (d == 15 && S == '0') || n == 15 || m IN {13,15} then
    // UNPREDICTABLE".
    r("SUB (register)", "T1", "0001101 mmm nnn ddd"),
    r("SUB (register)", "T2", "11101011101 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("n", NO_PC), ("d", FLAG_SETTING), ("m", NO_SP_PC)]),
    // RSB (immediate) [§C2.4.169] p.828: "if d IN {13,15} || n IN {13,15} then UNPREDICTABLE".
    r("RSB (immediate)", "T1", "0100001001 nnn ddd"),
    r("RSB (immediate)", "T2", "11110 i 0 1110 S nnnn 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("dn", NO_SP_PC)]).values(IMMEDIATE).chosen('n', AROUND_MODIFIED),
    // RSB (register) [§C2.4.170] p.830: "if d IN {13,15} || n IN {13,15} || m IN {13,15} then UNPREDICTABLE".
    r("RSB (register)", "T1", "11101011110 S nnnn 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("dnm", NO_SP_PC)]),
    // CMP (register) [§C2.4.41]
    r("CMP (register)", "T1", "0100001010 mmm nnn"),
    // p.602: "if n < 8 && m < 8 then UNPREDICTABLE; if n == 15 || m == 15 then UNPREDICTABLE".
    r("CMP (register)", "T2", "01000101 n mmmm nnn")
        .functions(&[("n", NO_PC), ("m", Function::forbid(|f, m| f.get('n') < 8 && m < 8 || m == 15))]),
    // p.603: "if n == 15 || m IN {13,15} then UNPREDICTABLE".
    r("CMP (register)", "T3", "11101011101 1 nnnn 0 iii 1111 ii yy mmmm").kinds(SHIFT)
        .functions(&[("n", NO_PC), ("m", NO_SP_PC)]),
    // CMN (register) [§C2.4.39] p.598: "if n == 15 || m IN {13,15} then UNPREDICTABLE".
    r("CMN (register)", "T1", "0100001011 mmm nnn"),
    r("CMN (register)", "T2", "11101011000 1 nnnn 0 iii 1111 ii yy mmmm").kinds(SHIFT)
        .functions(&[("n", NO_PC), ("m", NO_SP_PC)]),
    // ADD (SP plus register) [§C2.4.4]
    r("ADD (SP plus register)", "T1", "01000100 d 1101 ddd").reads("d").pc(|f| pc(f, "d")).state(&[Reads::Spsel]),
    r("ADD (SP plus register)", "T2", "010001001 mmmm 101").roles(TO_SP).state(&[Reads::Spsel]),
    // p.535: "if d == 13 && (shift_t != SRType_LSL || shift_n > 3) then UNPREDICTABLE; if (d == 15 && S == '0') || m IN
    // {13,15} then UNPREDICTABLE".
    r("ADD (SP plus register)", "T3", "11101011000 S 1101 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("d", PC_WITHOUT_S), ("y", SP_SHIFT), ("m", NO_SP_PC)]).roles(TO_SP).state(&[Reads::Spsel]),
    // SUB (SP minus immediate) [§C2.4.237]
    r("SUB (SP minus immediate)", "T1", "101100001 iiiiiii").state(&[Reads::Spsel]),
    // p.937: "if d == 15 && S == '0' then UNPREDICTABLE".
    r("SUB (SP minus immediate)", "T2", "11110 i 0 1101 S 1101 0 iii dddd iiiiiiii").kinds(MOD)
        .functions(&[("d", PC_WITHOUT_S)]).state(&[Reads::Spsel]),
    // p.938: "if d == 15 then UNPREDICTABLE".
    r("SUB (SP minus immediate)", "T3", "11110 i 1 0101 0 1101 0 iii dddd iiiiiiii")
        .functions(&[("d", NO_PC)]).state(&[Reads::Spsel]),
    // SUB (SP minus register) [§C2.4.238] p.939: "if d == 13 && (shift_t != SRType_LSL || shift_n > 3) then UNPREDICTABLE;
    // if (d == 15 && S == '0') || m IN {13,15} then UNPREDICTABLE".
    r("SUB (SP minus register)", "T1", "11101011101 S 1101 0 iii dddd ii yy mmmm").kinds(SHIFT)
        .functions(&[("d", PC_WITHOUT_S), ("y", SP_SHIFT), ("m", NO_SP_PC)]).roles(TO_SP).state(&[Reads::Spsel]),
    // ADR [§C2.4.8] p.545: "if d IN {13,15} then UNPREDICTABLE".
    r("ADR", "T1", "10100 ddd iiiiiiii").state(&[Reads::Pc]),
    r("ADR", "T2", "11110 i 1 0101 0 1111 0 iii dddd iiiiiiii")
        .functions(&[("d", NO_SP_PC)]).state(&[Reads::Pc]),
    r("ADR", "T3", "11110 i 1 0000 0 1111 0 iii dddd iiiiiiii")
        .functions(&[("d", NO_SP_PC)]).state(&[Reads::Pc]),
    // MOVT [§C2.4.122] p.750: "if d IN {13,15} then UNPREDICTABLE".
    r("MOVT", "T1", "11110 i 1 0110 0 jjjj 0 iii dddd iiiiiiii").reads("d")
        .functions(&[("d", NO_SP_PC)]),
    // MOV, MOVS (register-shifted register) [§C2.4.121] p.748: "if d IN {13,15} || m IN {13,15} || s IN {13,15} then
    // UNPREDICTABLE".
    r("MOV, MOVS (register-shifted register)", "T1", "010000 oooo sss ddd").reads("d")
        .kinds(&[('o', Kind::Values(&[2, 3, 4, 7]))]),
    r("MOV, MOVS (register-shifted register)", "T2", "11111010 0 yy S mmmm 1111 dddd 0000 ssss")
        .kinds(&[('y', Kind::Values(&[0, 1, 2, 3]))])
        .functions(&[("dms", NO_SP_PC)]),
    // MLA, MLS [§C2.4.117, §C2.4.118]
    mla("MLA", "111110110000 nnnn aaaa dddd 0000 mmmm"),
    // p.740: "if d IN {13,15} || n IN {13,15} || m IN {13,15} || a IN {13,15} then UNPREDICTABLE".
    r("MLS", "T1", "111110110000 nnnn aaaa dddd 0001 mmmm")
        .functions(&[("dnma", NO_SP_PC)]),
    // The long multiplies [§C2.4.269 p.983, §C2.4.268 p.981, §C2.4.200 p.877, §C2.4.189 p.856]
    long("UMULL", "111110111010 nnnn llll hhhh 0000 mmmm"),
    long("UMLAL", "111110111110 nnnn llll hhhh 0000 mmmm").reads("lh"),
    long("SMULL", "111110111000 nnnn llll hhhh 0000 mmmm"),
    long("SMLAL", "111110111100 nnnn llll hhhh 0000 mmmm").reads("lh"),
    // UDIV, SDIV [§C2.4.260, §C2.4.177]
    dsp3("UDIV", "111110111011 nnnn 1111 dddd 1111 mmmm").values(DIVISION),
    dsp3("SDIV", "111110111001 nnnn 1111 dddd 1111 mmmm").values(DIVISION),
    // CLZ, RBIT, REV, REV16, REVSH [§C2.4.37 p.595, §C2.4.159-162 p.811-816]: "if Rm != Rm2 then UNPREDICTABLE; if d IN
    // {13,15} || m IN {13,15} || m2 IN {13,15} then UNPREDICTABLE".
    r("CLZ", "T1", "111110101011 mmmm 1111 dddd 1000 kkkk")
        .functions(&[("dm", NO_SP_PC), ("k", COPY_OF_M)]).values(BITS),
    r("RBIT", "T1", "111110101001 mmmm 1111 dddd 1010 kkkk")
        .functions(&[("dm", NO_SP_PC), ("k", COPY_OF_M)]).values(BITS),
    r("REV", "T1", "1011101000 mmm ddd").values(BITS),
    r("REV", "T2", "111110101001 mmmm 1111 dddd 1000 kkkk")
        .functions(&[("dm", NO_SP_PC), ("k", COPY_OF_M)]).values(BITS),
    r("REV16", "T1", "1011101001 mmm ddd").values(BITS),
    r("REV16", "T2", "111110101001 mmmm 1111 dddd 1001 kkkk")
        .functions(&[("dm", NO_SP_PC), ("k", COPY_OF_M)]).values(BITS),
    r("REVSH", "T1", "1011101011 mmm ddd").values(BITS),
    r("REVSH", "T2", "111110101001 mmmm 1111 dddd 1011 kkkk")
        .functions(&[("dm", NO_SP_PC), ("k", COPY_OF_M)]).values(BITS),
    // UBFX, SBFX [§C2.4.258 p.969, §C2.4.176 p.839]: "msbit = lsbit + widthminus1; if msbit > 31 then UNPREDICTABLE; if d
    // IN {13,15} || n IN {13,15} then UNPREDICTABLE".
    r("UBFX", "T1", "11110 0 11 110 0 nnnn 0 iii dddd ii 0 wwwww")
        .functions(&[("dn", NO_SP_PC), ("w", WIDTH)]),
    r("SBFX", "T1", "11110 0 11 010 0 nnnn 0 iii dddd ii 0 wwwww")
        .functions(&[("dn", NO_SP_PC), ("w", WIDTH)]),
    // BFI, BFC [§C2.4.22, §C2.4.21]
    // p.573: "if Rn == '1111' then SEE BFC"; "if msbit < lsbit then UNPREDICTABLE; if d IN {13,15} || n == 13 then
    // UNPREDICTABLE".
    r("BFI", "T1", "11110 0 11 011 0 nnnn 0 iii dddd ii 0 wwwww").reads("d")
        .functions(&[("n", NO_SP), ("d", NO_SP_PC), ("w", MSB)]),
    // p.571: "if msbit < lsbit then UNPREDICTABLE; if d IN {13,15} then UNPREDICTABLE".
    r("BFC", "T1", "11110 0 11 011 0 1111 0 iii dddd ii 0 wwwww").reads("d")
        .functions(&[("d", NO_SP_PC), ("w", MSB)]),
    // The extends [§C2.4.292 p.1008, §C2.4.294 p.1011, §C2.4.246 p.952, §C2.4.248 p.955]: "if d IN {13,15} || m IN
    // {13,15} then UNPREDICTABLE".
    r("UXTB", "T1", "1011001011 mmm ddd").values(LANES),
    r("UXTB", "T2", "11111010 0101 1111 1111 dddd 10 oo mmmm").kinds(ROTATE)
        .functions(&[("dm", NO_SP_PC)]).values(LANES),
    r("UXTH", "T1", "1011001010 mmm ddd").values(LANES),
    r("UXTH", "T2", "11111010 0001 1111 1111 dddd 10 oo mmmm").kinds(ROTATE)
        .functions(&[("dm", NO_SP_PC)]).values(LANES),
    r("SXTB", "T1", "1011001001 mmm ddd").values(LANES),
    r("SXTB", "T2", "11111010 0100 1111 1111 dddd 10 oo mmmm").kinds(ROTATE)
        .functions(&[("dm", NO_SP_PC)]).values(LANES),
    r("SXTH", "T1", "1011001000 mmm ddd").values(LANES),
    r("SXTH", "T2", "11111010 0000 1111 1111 dddd 10 oo mmmm").kinds(ROTATE)
        .functions(&[("dm", NO_SP_PC)]).values(LANES),
    // SMULxy, SMLAxy [§C2.4.199, §C2.4.187]
    dsp3("SMULBB, SMULBT, SMULTB, SMULTT", "111110110001 nnnn 1111 dddd 00 N M mmmm").values(HALVES),
    mla("SMLABB, SMLABT, SMLATB, SMLATT", "111110110001 nnnn aaaa dddd 00 N M mmmm").values(HALVES),
    // The extend-and-adds [§C2.4.289 p.1004, §C2.4.291 p.1007, §C2.4.243 p.948, §C2.4.245 p.951]: "if Rn == '1111' then
    // SEE" the plain extend; "if d IN {13,15} || n == 13 || m IN {13,15} then UNPREDICTABLE".
    r("UXTAB", "T1", "11111010 0101 nnnn 1111 dddd 10 oo mmmm").kinds(ROTATE)
        .functions(&[("n", NO_SP), ("dm", NO_SP_PC)]).values(LANES),
    r("UXTAH", "T1", "11111010 0001 nnnn 1111 dddd 10 oo mmmm").kinds(ROTATE)
        .functions(&[("n", NO_SP), ("dm", NO_SP_PC)]).values(LANES),
    r("SXTAB", "T1", "11111010 0100 nnnn 1111 dddd 10 oo mmmm").kinds(ROTATE)
        .functions(&[("n", NO_SP), ("dm", NO_SP_PC)]).values(LANES),
    r("SXTAH", "T1", "11111010 0000 nnnn 1111 dddd 10 oo mmmm").kinds(ROTATE)
        .functions(&[("n", NO_SP), ("dm", NO_SP_PC)]).values(LANES),
    // The DSP multiplies [§C2.4.201, §C2.4.192, §C2.4.198, §C2.4.202, §C2.4.188, §C2.4.193, §C2.4.197, §C2.4.195,
    // §C2.4.196, §C2.4.190, §C2.4.191, §C2.4.194, §C2.4.267]
    dsp3("SMULWB, SMULWT", "111110110011 nnnn 1111 dddd 000 M mmmm").values(HALVES),
    mla("SMLAWB, SMLAWT", "111110110011 nnnn aaaa dddd 000 M mmmm").values(HALVES),
    dsp3("SMUAD, SMUADX", "111110110010 nnnn 1111 dddd 000 M mmmm").values(HALVES),
    dsp3("SMUSD, SMUSDX", "111110110100 nnnn 1111 dddd 000 M mmmm").values(HALVES),
    mla("SMLAD, SMLADX", "111110110010 nnnn aaaa dddd 000 M mmmm").values(HALVES).rulings(&[SMLAD_Q]).corners(&[CANCELLED]),
    mla("SMLSD, SMLSDX", "111110110100 nnnn aaaa dddd 000 M mmmm").values(HALVES),
    dsp3("SMMUL, SMMULR", "111110110101 nnnn 1111 dddd 000 R mmmm"),
    // SMMLA with Rd 15 is PACBTI's AUTG and BXAUT. p.868: "if d == 13 || n IN {13,15} || m IN {13,15} || a == 13 then
    // UNPREDICTABLE".
    r("SMMLA, SMMLAR", "T1", "111110110101 nnnn aaaa dddd 000 R mmmm")
        .functions(&[("nm", NO_SP_PC), ("ad", NO_SP)]).foreign(|f| pc(f, "d")),
    // p.870: "if d IN {13,15} || n IN {13,15} || m IN {13,15} || a IN {13,15} then UNPREDICTABLE".
    r("SMMLS, SMMLSR", "T1", "111110110110 nnnn aaaa dddd 000 R mmmm")
        .functions(&[("dnma", NO_SP_PC)]),
    long("SMLALBB, SMLALBT, SMLALTB, SMLALTT", "111110111100 nnnn llll hhhh 10 N M mmmm").reads("lh").values(HALVES),
    long("SMLALD, SMLALDX", "111110111100 nnnn llll hhhh 110 M mmmm").reads("lh").values(HALVES),
    long("SMLSLD, SMLSLDX", "111110111101 nnnn llll hhhh 110 M mmmm").reads("lh").values(HALVES),
    long("UMAAL", "111110111110 nnnn llll hhhh 0110 mmmm").reads("lh"),
    // USAD8, USADA8 [§C2.4.282, §C2.4.283]
    dsp3("USAD8", "111110110111 nnnn 1111 dddd 0000 mmmm").values(LANES),
    mla("USADA8", "111110110111 nnnn aaaa dddd 0000 mmmm").values(LANES),
    // SSAT16, USAT16 [§C2.4.210 p.888, §C2.4.285 p.1000]: "if d IN {13,15} || n IN {13,15} then UNPREDICTABLE".
    r("SSAT16", "T1", "11110 0 11 001 0 nnnn 0000 dddd 00 00 wwww")
        .functions(&[("dn", NO_SP_PC)]).values(BOUNDED).chosen('n', SIGNED_HALVES),
    r("USAT16", "T1", "11110 0 11 101 0 nnnn 0000 dddd 00 00 wwww")
        .functions(&[("dn", NO_SP_PC)]).values(BOUNDED).chosen('n', UNSIGNED_HALVES),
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
    dsp3("PKHBT, PKHTB", "11101010110 0 nnnn 0 iii dddd ii b 0 mmmm").values(LANES),
    // SXTB16, UXTB16, SXTAB16, UXTAB16 [§C2.4.247 p.954, §C2.4.293 p.1010, §C2.4.244 p.949, §C2.4.290 p.1005]: "if d IN
    // {13,15} || m IN {13,15} then UNPREDICTABLE"; the adds: "if d IN {13,15} || n == 13 || m IN {13,15} then
    // UNPREDICTABLE".
    r("SXTB16", "T1", "11111010 0010 1111 1111 dddd 10 oo mmmm").kinds(ROTATE)
        .functions(&[("dm", NO_SP_PC)]).values(LANES),
    r("UXTB16", "T1", "11111010 0011 1111 1111 dddd 10 oo mmmm").kinds(ROTATE)
        .functions(&[("dm", NO_SP_PC)]).values(LANES),
    r("SXTAB16", "T1", "11111010 0010 nnnn 1111 dddd 10 oo mmmm").kinds(ROTATE)
        .functions(&[("n", NO_SP), ("dm", NO_SP_PC)]).values(LANES),
    r("UXTAB16", "T1", "11111010 0011 nnnn 1111 dddd 10 oo mmmm").kinds(ROTATE)
        .functions(&[("n", NO_SP), ("dm", NO_SP_PC)]).values(LANES),
    // SSAT, USAT [§C2.4.209 p.887, §C2.4.284 p.999]: "SEE SSAT16" and "SEE USAT16" where sh is 1 and imm3:imm2 0; "if d IN
    // {13,15} || n IN {13,15} then UNPREDICTABLE".
    r("SSAT", "T1", "11110 0 11 00 b 0 nnnn 0 iii dddd ii 0 wwwww")
        .functions(&[("dn", NO_SP_PC)]).values(BOUNDED).chosen('n', SIGNED_BOUNDS),
    r("USAT", "T1", "11110 0 11 10 b 0 nnnn 0 iii dddd ii 0 wwwww")
        .functions(&[("dn", NO_SP_PC)]).values(BOUNDED).chosen('n', UNSIGNED_BOUNDS),
    // The exclusives [§C2.4.87-89, §C2.4.230-232, §C2.4.35]
    // p.687: "if t IN {13,15} || n == 15 then UNPREDICTABLE".
    r("LDREX", "T1", "111010000101 nnnn tttt 1111 iiiiiiii")
        .functions(&[("n", NO_PC), ("t", NO_SP_PC)]).roles(ANYWHERE),
    acquire("LDREXB", "111010001101 nnnn tttt 1111 0100 1111", ANYWHERE),
    acquire("LDREXH", "111010001101 nnnn tttt 1111 0101 1111", ANYWHERE),
    // p.924: "if t == 15 then SEE "TT""; "if d IN {13,15} || t == 13 || n == 15 then UNPREDICTABLE; if d == n || d == t
    // then UNPREDICTABLE". Rt 15 is TT and TTT, which need no Security Extension [§C2.4.254].
    r("STREX", "T1", "111010000100 nnnn tttt dddd iiiiiiii").reads("t")
        .functions(&[("n", NO_PC), ("t", NO_SP), ("d", STATUS_REGISTER)])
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
    unprivileged("LDRT", "111110000101 nnnn tttt 1110 iiiiiiii", &[("t", LDRT_T)])
        .pc(|f| is(f, 'n', 15) && is(f, 't', 15)),
    unprivileged("STRT", "111110000100 nnnn tttt 1110 iiiiiiii", &[("t", NO_SP_PC)]).reads("t").rulings(&[PC_BASE]),
    unprivileged("LDRBT", "111110000001 nnnn tttt 1110 iiiiiiii", &[("t", LOAD_T)]),
    unprivileged("STRBT", "111110000000 nnnn tttt 1110 iiiiiiii", &[("t", NO_SP_PC)]).reads("t").rulings(&[PC_BASE]),
    unprivileged("LDRHT", "111110000011 nnnn tttt 1110 iiiiiiii", &[("t", LOAD_T)]),
    unprivileged("STRHT", "111110000010 nnnn tttt 1110 iiiiiiii", &[("t", NO_SP_PC)]).reads("t").rulings(&[PC_BASE]),
    unprivileged("LDRSBT", "111110010001 nnnn tttt 1110 iiiiiiii", &[("t", LOAD_T)]),
    unprivileged("LDRSHT", "111110010011 nnnn tttt 1110 iiiiiiii", &[("t", LOAD_T)]),
    // The memory hints [§C2.4.139-143]
    r("PLD (literal)", "T1", "11111000 U 0 0 11111 1111 iiiiiiiiiiii").state(&[Reads::Pc]),
    // Rn 15 is PLD (literal), whose bit 21 is (0): PLDW's is UNPREDICTABLE [§C2.4.139 p.787, §C1.4.1 p.467 RJMVZ].
    r("PLD, PLDW (immediate)", "T1", "1111100010 W 1 nnnn 1111 iiiiiiiiiiii")
        .functions(&[("n", PLDW_LITERAL)]).roles(LOAD).rulings(&[PRELOAD]),
    r("PLD, PLDW (immediate)", "T2", "1111100000 W 1 nnnn 1111 1100 iiiiiiii")
        .functions(&[("n", PLDW_LITERAL)]).roles(LOAD).rulings(&[PRELOAD]),
    // "if m IN {13,15} then UNPREDICTABLE" [§C2.4.141 p.790]; with Rn 15 it is "SEE \"PLD (literal)\"", whose imm12 Rm is.
    r("PLD, PLDW (register)", "T1", "1111100000 W 1 nnnn 1111 000000 ii mmmm")
        .functions(&[("n", PLDW_LITERAL), ("m", INDEX)]).roles(INDEXED).rulings(&[PRELOAD]),
    r("PLI (immediate, literal)", "T1", "111110011001 nnnn 1111 iiiiiiiiiiii").roles(LOAD),
    r("PLI (immediate, literal)", "T2", "111110010001 nnnn 1111 1100 iiiiiiii").roles(LOAD),
    r("PLI (immediate, literal)", "T3", "11111001 U 0011111 1111 iiiiiiiiiiii").state(&[Reads::Pc]),
    // p.793: "if Rn == '1111' then SEE "PLI (immediate, literal)""; "if m IN {13,15} then UNPREDICTABLE".
    r("PLI (register)", "T1", "111110010001 nnnn 1111 000000 ii mmmm")
        .functions(&[("m", INDEX)]).roles(INDEXED),
    // The reserved hints [§C2.2.9.4, §C2.3.4.1, §C2.3.7.8-14]: NOPs. A hint's number is other than NOP's, YIELD's, WFE's,
    // WFI's, and SEV's (0 to 4), and of 32 bits CSDB's (0x14). The 32-bit numbers of PACBTI's hints (PAC, AUT, BTI,
    // PACBTI), RAS's ESB, and DBG [§C2.3.4.1 p.511] are reserved hints here too: the M33 has neither extension, and the
    // translator decodes those numbers, DBG's with them, as NOPs (its `ReservedHint` T2), so their rows test a NOP.
    r("Reserved hint", "T1", "10111111 hhhh 0000").kinds(&[('h', Kind::Number(&[0, 1, 2, 3, 4]))]),
    r("Reserved hint", "T2", "111100111010 1111 10 0 0 0 000 hhhhhhhh").kinds(&[('h', Kind::Number(&[0, 1, 2, 3, 4, 0x14]))]),
    r("Reserved hint", "REGISTER", "111110010011 nnnn 1111 000000 ii mmmm").roles(INDEXED),
    r("Reserved hint", "NEGATIVE", "111110010011 nnnn 1111 1100 iiiiiiii").roles(LOAD),
    r("Reserved hint", "POSITIVE", "111110011011 nnnn 1111 iiiiiiiiiiii").roles(LOAD),
    r("Reserved hint", "LITERAL", "11111001 U 0111111 1111 iiiiiiiiiiii").state(&[Reads::Pc]),
    // MRS, MSR [§C2.4.125, §C2.4.126]: SYSm's kind keeps its other values and MSR's mask '00' out of the levels.
    // p.755: "if d IN {13,15} then UNPREDICTABLE".
    r("MRS", "T1", "11110011111 0 1111 10 0 0 dddd xxxxxxxx").kinds(&[('x', Kind::Values(SYSM))])
        .functions(&[("d", NO_SP_PC)]).state(&[Reads::Spsel, Reads::Basepri, Reads::Masks, Reads::Apsr]),
    // p.760: "if mask == '00' || (mask != '10' && !(UInt(SYSm) IN {0..3})) then UNPREDICTABLE"; "if n IN {13,15} then
    // UNPREDICTABLE".
    r("MSR (register)", "T1", "11110011100 0 nnnn 10 0 0 kk 00 xxxxxxxx")
        .kinds(&[('x', Kind::Values(SYSM)), ('k', Kind::Values(&[1, 2, 3]))])
        .functions(&[
            ("n", NO_SP_PC),
            ("k", Function::forbid(|_, mask| mask == 0)),
            ("x", Function::forbid(|f, sysm| !is(f, 'k', 2) && sysm > 3)),
        ])
        .roles(Roles { fix: Some(msr_value), ..PLAIN }).values(STATUS).state(&[Reads::Spsel, Reads::Basepri, Reads::Masks]),
    // CPS [§C2.4.43] p.606: "if (I == '0' && F =='0') then UNPREDICTABLE".
    r("CPS", "T1", "10110110011 m 0 0 I F").kinds(&[('m', Kind::Imm)])
        .functions(&[("F", Function::forbid(|f, flag| is(f, 'I', 0) && flag == 0))]).it(always).state(&[Reads::Masks]),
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
    // p.668: "if Rn == '1111' then SEE "LDR (literal)""; "if (wback && n == t) || (t == 15 && InITBlock() &&
    // !LastInITBlock()) then UNPREDICTABLE", whose IT block part is `.pc`'s.
    r("LDR (immediate)", "T4", "111110000101 nnnn tttt 1 P U W iiiiiiii")
        .functions(&[("W", Function::forbid(|f, w| w == 1 && !is(f, 'n', 15) && f.get('n') == f.get('t')))])
        .pc(|f| pc(f, "t")).roles(LOAD),
    // LDR (literal) [§C2.4.79]
    r("LDR (literal)", "T1", "01001 ttt iiiiiiii").state(&[Reads::Pc]),
    r("LDR (literal)", "T2", "11111000 U 1011111 tttt iiiiiiiiiiii").pc(|f| pc(f, "t")).state(&[Reads::Pc]),
    // LDR (register) [§C2.4.80] p.673: "if Rn == '1111' then SEE "LDR (literal)""; "if m IN {13,15} then UNPREDICTABLE".
    r("LDR (register)", "T1", "0101100 mmm nnn ttt").roles(INDEXED),
    r("LDR (register)", "T2", "111110000101 nnnn tttt 000000 ii mmmm")
        .functions(&[("m", INDEX)]).pc(|f| pc(f, "t")).roles(INDEXED),
    // LDRB [§C2.4.81-83] p.675-680: "if t == 13 then UNPREDICTABLE"; T3: "if t == 13 || (wback && n == t) then
    // UNPREDICTABLE; if t == 15 && W == '1' then UNPREDICTABLE"; the register form: "if t == 13 || m IN {13,15} then
    // UNPREDICTABLE".
    r("LDRB (immediate)", "T1", "01111 iiiii nnn ttt").roles(LOAD),
    r("LDRB (immediate)", "T2", "111110001001 nnnn tttt iiiiiiiiiiii")
        .functions(&[("t", NO_SP)]).roles(LOAD),
    r("LDRB (immediate)", "T3", "111110000001 nnnn tttt 1 P U W iiiiiiii")
        .functions(PUW_LOAD).roles(LOAD),
    r("LDRB (literal)", "T1", "11111000 U 0011111 tttt iiiiiiiiiiii")
        .functions(&[("t", NO_SP)]).state(&[Reads::Pc]),
    r("LDRB (register)", "T1", "0101110 mmm nnn ttt").roles(INDEXED),
    r("LDRB (register)", "T2", "111110000001 nnnn tttt 000000 ii mmmm")
        .functions(&[("t", NO_SP), ("m", INDEX)]).roles(INDEXED),
    // LDRH [§C2.4.90-92] p.690-695: as LDRB's.
    r("LDRH (immediate)", "T1", "10001 iiiii nnn ttt").roles(LOAD),
    r("LDRH (immediate)", "T2", "111110001011 nnnn tttt iiiiiiiiiiii")
        .functions(&[("t", NO_SP)]).roles(LOAD),
    r("LDRH (immediate)", "T3", "111110000011 nnnn tttt 1 P U W iiiiiiii")
        .functions(PUW_LOAD).roles(LOAD),
    r("LDRH (literal)", "T1", "11111000 U 0111111 tttt iiiiiiiiiiii")
        .functions(&[("t", NO_SP)]).state(&[Reads::Pc]),
    r("LDRH (register)", "T1", "0101101 mmm nnn ttt").roles(INDEXED),
    r("LDRH (register)", "T2", "111110000011 nnnn tttt 000000 ii mmmm")
        .functions(&[("t", NO_SP), ("m", INDEX)]).roles(INDEXED),
    // LDRSB [§C2.4.94-96] p.698-702: as LDRB's.
    r("LDRSB (immediate)", "T1", "111110011001 nnnn tttt iiiiiiiiiiii")
        .functions(&[("t", NO_SP)]).roles(LOAD),
    r("LDRSB (immediate)", "T2", "111110010001 nnnn tttt 1 P U W iiiiiiii")
        .functions(PUW_LOAD).roles(LOAD),
    r("LDRSB (literal)", "T1", "11111001 U 0011111 tttt iiiiiiiiiiii")
        .functions(&[("t", NO_SP)]).state(&[Reads::Pc]),
    r("LDRSB (register)", "T1", "0101011 mmm nnn ttt").roles(INDEXED),
    r("LDRSB (register)", "T2", "111110010001 nnnn tttt 000000 ii mmmm")
        .functions(&[("t", NO_SP), ("m", INDEX)]).roles(INDEXED),
    // LDRSH [§C2.4.98-100] p.705-709: as LDRB's.
    r("LDRSH (immediate)", "T1", "111110011011 nnnn tttt iiiiiiiiiiii")
        .functions(&[("t", NO_SP)]).roles(LOAD),
    r("LDRSH (immediate)", "T2", "111110010011 nnnn tttt 1 P U W iiiiiiii")
        .functions(PUW_LOAD).roles(LOAD),
    r("LDRSH (literal)", "T1", "11111001 U 0111111 tttt iiiiiiiiiiii")
        .functions(&[("t", NO_SP)]).state(&[Reads::Pc]),
    r("LDRSH (register)", "T1", "0101111 mmm nnn ttt").roles(INDEXED),
    r("LDRSH (register)", "T2", "111110010011 nnnn tttt 000000 ii mmmm")
        .functions(&[("t", NO_SP), ("m", INDEX)]).roles(INDEXED),
    // STR [§C2.4.224, §C2.4.225] p.912: "if t == 15 then UNPREDICTABLE"; T4: "if t == 15 || (wback && n == t) then
    // UNPREDICTABLE"; p.914: "if t == 15 || m IN {13,15} then UNPREDICTABLE".
    r("STR (immediate)", "T1", "01100 iiiii nnn ttt").reads("t").roles(LOAD),
    r("STR (immediate)", "T2", "10010 ttt iiiiiiii").reads("t").state(&[Reads::Spsel]),
    r("STR (immediate)", "T3", "111110001100 nnnn tttt iiiiiiiiiiii").reads("t")
        .functions(&[("t", NO_PC)]).roles(LOAD).rulings(&[PC_BASE]),
    r("STR (immediate)", "T4", "111110000100 nnnn tttt 1 P U W iiiiiiii").reads("t")
        .functions(&[("t", NO_PC), ("W", STORE_WRITEBACK)]).roles(LOAD).rulings(&[PC_BASE]),
    r("STR (register)", "T1", "0101000 mmm nnn ttt").reads("t").roles(INDEXED),
    r("STR (register)", "T2", "111110000100 nnnn tttt 000000 ii mmmm").reads("t")
        .functions(&[("t", NO_PC), ("m", NO_SP_PC)]).roles(INDEXED).rulings(&[PC_BASE]),
    // STRB [§C2.4.226, §C2.4.227] p.916-919: "if t IN {13,15} then UNPREDICTABLE"; T3: "if t IN {13,15} || (wback && n ==
    // t) then UNPREDICTABLE"; the register form: "if t IN {13,15} || m IN {13,15} then UNPREDICTABLE".
    r("STRB (immediate)", "T1", "01110 iiiii nnn ttt").reads("t").roles(LOAD),
    r("STRB (immediate)", "T2", "111110001000 nnnn tttt iiiiiiiiiiii").reads("t")
        .functions(&[("t", NO_SP_PC)]).roles(LOAD).rulings(&[PC_BASE]),
    r("STRB (immediate)", "T3", "111110000000 nnnn tttt 1 P U W iiiiiiii").reads("t")
        .functions(PUW_STORE).roles(LOAD).rulings(&[PC_BASE]),
    r("STRB (register)", "T1", "0101010 mmm nnn ttt").reads("t").roles(INDEXED),
    r("STRB (register)", "T2", "111110000000 nnnn tttt 000000 ii mmmm").reads("t")
        .functions(&[("tm", NO_SP_PC)]).roles(INDEXED).rulings(&[PC_BASE]),
    // STRH [§C2.4.233, §C2.4.234] p.930-933: as STRB's.
    r("STRH (immediate)", "T1", "10000 iiiii nnn ttt").reads("t").roles(LOAD),
    r("STRH (immediate)", "T2", "111110001010 nnnn tttt iiiiiiiiiiii").reads("t")
        .functions(&[("t", NO_SP_PC)]).roles(LOAD).rulings(&[PC_BASE]),
    r("STRH (immediate)", "T3", "111110000010 nnnn tttt 1 P U W iiiiiiii").reads("t")
        .functions(PUW_STORE).roles(LOAD).rulings(&[PC_BASE]),
    r("STRH (register)", "T1", "0101001 mmm nnn ttt").reads("t").roles(INDEXED),
    r("STRH (register)", "T2", "111110000010 nnnn tttt 000000 ii mmmm").reads("t")
        .functions(&[("tm", NO_SP_PC)]).roles(INDEXED).rulings(&[PC_BASE]),
    // LDRD, STRD [§C2.4.85, §C2.4.86, §C2.4.229]: P 0 and W 0 is "SEE "Related encodings"".
    // p.683: "if wback && (n == t || n == t2) then UNPREDICTABLE; if t IN {13,15} || t2 IN {13,15} || t == t2 then
    // UNPREDICTABLE".
    r("LDRD (immediate)", "T1", "1110100 P U 1 W 1 nnnn tttt TTTT iiiiiiii")
        .functions(&[("t", DUAL_T), ("T", Function::forbid(|f, t2| dual_t2(f, t2) || !not_dual(f) && t2 == f.get('t')))])
        .roles(LOAD).rulings(&[DUAL_UNDEFINED, UNALIGNED_DUAL]),
    // p.685: "if t IN {13,15} || t2 IN {13,15} || t == t2 then UNPREDICTABLE; if W == '1' then UNPREDICTABLE".
    r("LDRD (literal)", "T1", "1110100 P U 1 W 1 1111 tttt TTTT iiiiiiii")
        .functions(&[
            ("W", Function::forbid(|_, w| w == 1)),
            ("t", Function::forbid(|f, t| !not_dual(f) && matches!(t, 13 | 15))),
            ("T", Function::forbid(|f, t2| !not_dual(f) && (matches!(t2, 13 | 15) || t2 == f.get('t')))),
        ])
        .roles(Roles { pc_aligned: |f| !not_dual(f), ..PLAIN }).state(&[Reads::Pc]),
    // p.922: "if wback && (n == t || n == t2) then UNPREDICTABLE; if n == 15 || t IN {13,15} || t2 IN {13,15} then
    // UNPREDICTABLE".
    r("STRD (immediate)", "T1", "1110100 P U 1 W 0 nnnn tttt TTTT iiiiiiii").reads("tT")
        .functions(&[
            ("n", Function::forbid(|f, n| !not_dual(f) && n == 15)),
            ("t", DUAL_T),
            ("T", Function::forbid(dual_t2)),
        ])
        .roles(LOAD).rulings(&[DUAL_UNDEFINED, UNALIGNED_DUAL]),
    // LDM, LDMDB, STM, STMDB, PUSH, POP [§C2.4.76, §C2.4.77, §C2.4.222, §C2.4.223]
    // p.659: "if BitCount(registers) < 1 then UNPREDICTABLE".
    r("LDM, LDMIA, LDMFD", "T1", "11001 nnn rrrrrrrr").kinds(LIST)
        .functions(&[("r", AT_LEAST_ONE)]).roles(LOAD).rulings(&[UNALIGNED]),
    // p.660: "registers = P:M:'0':register_list; wback = (W == '1'); if n == 15 || BitCount(registers) < 2 || (P == '1'
    // && M == '1') then UNPREDICTABLE; ... if wback && registers[n] == '1' then UNPREDICTABLE".
    r("LDM, LDMIA, LDMFD", "T2", "1110100010 W 1 nnnn P M 0 rrrrrrrrrrrrr").kinds(LIST)
        .functions(&[("n", NO_PC), ("M", LR_LISTED), ("r", AT_LEAST_TWO)])
        .pc(|f| is(f, 'P', 1)).roles(LOAD).rulings(&[UNALIGNED]),
    // p.661: "if BitCount(registers) < 1 then UNPREDICTABLE".
    r("LDM, LDMIA, LDMFD", "T3", "1011110 P rrrrrrrr").kinds(LIST)
        .functions(&[("r", AT_LEAST_ONE)]).pc(|f| is(f, 'P', 1)).state(&[Reads::Spsel]),
    // p.664: as LDM T2's.
    r("LDMDB, LDMEA", "T1", "1110100100 W 1 nnnn P M 0 rrrrrrrrrrrrr").kinds(LIST)
        .functions(&[("n", NO_PC), ("M", LR_LISTED), ("r", AT_LEAST_TWO)])
        .pc(|f| is(f, 'P', 1)).roles(LOAD).rulings(&[UNALIGNED]),
    // p.905: "if BitCount(registers) < 1 then UNPREDICTABLE"; p.907: "if i == n && wback && i != LowestSetBit(registers)
    // then MemA[address, 4] = bits(32) UNKNOWN; // encoding T1 only", which the rules take as UNPREDICTABLE.
    r("STM, STMIA, STMEA", "T1", "11000 nnn rrrrrrrr").kinds(LIST)
        .functions(&[("r", BASE_LOWEST)]).roles(LOAD).rulings(&[UNALIGNED]),
    // p.906, p.908: "registers = '0':M:'0':register_list; wback = (W == '1'); if n == 15 || BitCount(registers) < 2 then
    // UNPREDICTABLE; if wback && registers[n] == '1' then UNPREDICTABLE".
    r("STM, STMIA, STMEA", "T2", "1110100010 W 0 nnnn 0 M 0 rrrrrrrrrrrrr").kinds(LIST)
        .functions(&[("n", NO_PC), ("M", LR_LISTED), ("r", AT_LEAST_TWO)]).roles(LOAD).rulings(&[UNALIGNED]),
    r("STMDB, STMFD", "T1", "1110100100 W 0 nnnn 0 M 0 rrrrrrrrrrrrr").kinds(LIST)
        .functions(&[("n", NO_PC), ("M", LR_LISTED), ("r", AT_LEAST_TWO)]).roles(LOAD).rulings(&[UNALIGNED]),
    // p.909: "if BitCount(registers) < 1 then UNPREDICTABLE".
    r("STMDB, STMFD", "T2", "1011010 M rrrrrrrr").kinds(LIST)
        .functions(&[("r", AT_LEAST_ONE)]).state(&[Reads::Spsel]),
    // B [§C2.4.19]
    r("B", "T1", "1101 cccc iiiiiiii").it(always).pc(always).state(&[Reads::Pc]),
    r("B", "T2", "11100 iiiiiiiiiii").pc(always).state(&[Reads::Pc]),
    r("B", "T3", "11110 S cccc iiiiii 10 J 0 K jjjjjjjjjjj").it(always).pc(always).state(&[Reads::Pc]),
    r("B", "T4", "11110 S iiiiiiiiii 10 J 1 K jjjjjjjjjjj").pc(always).state(&[Reads::Pc]),
    // BL [§C2.4.26]
    r("BL", "T1", "11110 S iiiiiiiiii 11 J 1 K jjjjjjjjjjj").pc(always).state(&[Reads::Pc]),
    // BX [§C2.4.29]: BXNS is the Security Extension's. p.584: "if m IN {13,15} then UNPREDICTABLE".
    r("BX, BXNS", "T1", "010001110 mmmm N 00")
        .functions(&[("m", NO_SP_PC)]).pc(always).foreign(|f| is(f, 'N', 1)).roles(TARGET),
    // IT [§C2.4.66] p.644: "if mask == '0000' then SEE "Related encodings""; "if firstcond == '1111' || (firstcond ==
    // '1110' && BitCount(mask) != 1) then UNPREDICTABLE". Mask 0000 is the decode tables'.
    r("IT", "T1", "10111111 cccc kkkk").kinds(&[('c', Kind::Values(FIRSTCOND)), ('k', Kind::Mask)])
        .functions(&[("k", Function::forbid(|f, mask| {
            mask != 0 && (is(f, 'c', 15) || is(f, 'c', 14) && mask.count_ones() != 1)
        }))]).it(always),
    // BLX [§C2.4.27]: BLXNS is the Security Extension's. p.581: "if m IN {13,15} then UNPREDICTABLE".
    r("BLX, BLXNS", "T1", "010001111 mmmm N 00")
        .functions(&[("m", NO_SP_PC)]).pc(always).foreign(|f| is(f, 'N', 1)).roles(TARGET).state(&[Reads::Pc]),
    // CBNZ, CBZ [§C2.4.31]
    r("CBNZ, CBZ", "T1", "1011 o 0 i 1 iiiii nnn").it(always).pc(always).state(&[Reads::Pc]),
    // TBB, TBH [§C2.4.249] p.957: "if n == 13 || m IN {13,15} then UNPREDICTABLE".
    r("TBB, TBH", "T1", "111010001101 nnnn 1111 0000 000 H mmmm")
        .functions(&[("n", NO_SP), ("m", NO_SP_PC)]).pc(always).roles(INDEXED).state(&[Reads::Pc]),
    // NOP [§C2.4.130]
    r("NOP", "T1", "1011111100000000"),
    r("NOP", "T2", "111100111010 1111 10 0 0 0 000 00000000"),
    // BKPT [§C2.4.25]
    r("BKPT", "T1", "10111110 iiiiiiii").rulings(&[BKPT]),
    // UDF [§C2.4.259]
    r("UDF", "T1", "11011110 iiiiiiii"),
    r("UDF", "T2", "111101111111 jjjj 1010 iiiiiiiiiiii"),
];

/// VLLDM and VLSTM, the lazy FP context instructions of the Security Extension: `hw1` 1110 1100 001 L Rn, `hw2`
/// 0000 1010 and should-be zeros.
fn vlldm(f: Fields) -> bool {
    is(f, 'o', 0) && is(f, 'b', 0) && f.get('p') & 0xE0 == 0x20 && f.get('q') & 0xFF00 == 0x0A00
}

/// The helpers run at compile time for [`RULES`]; these tests run them once more, at run time.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{Letters, NEVER};

    /// The rule's verdicts on `word`: UNPREDICTABLE, and its monitor.
    fn verdict(rule: &Rule, word: u32) -> (bool, Monitor) {
        (rule.forbids(rule.fields_of(word)), rule.roles.monitor)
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
        let ldrt = unprivileged("X", "nnnn tttt", &[("t", LOAD_T)]);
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

    /// The word of `values` in the pattern of `l`.
    fn word(l: &Letters, values: &[(char, u32)]) -> u32 {
        values
            .iter()
            .fold(0, |w, &(c, v)| w | l.bits[c as usize].deposit(v))
    }

    /// The picks of `function` given `before`: each allowed, and `toward(pick)`, the next value toward the condition,
    /// forbidden.
    fn edges(function: &Function, before: Fields, toward: impl Fn(usize, u32) -> (u32, u32)) {
        let l = before.letters;
        for (k, pick) in function.chosen.iter().enumerate() {
            let v = pick(before);
            assert!(
                !(function.forbidden)(before, v),
                "pick {k} {v:#x} at {:#x}",
                before.word
            );
            let (earlier, next) = toward(k, v);
            let moved = Fields::new(earlier, l);
            assert!(
                (function.forbidden)(moved, next),
                "pick {k} {v:#x} toward {next:#x}"
            );
        }
    }

    /// Each pick of the table's functions is allowed and stands at an edge of its condition: the next value toward the
    /// condition (or the same with the earlier field that joins it moved) is forbidden.
    #[test]
    fn each_pick_is_an_edge_of_its_condition() {
        let bounded = super::super::letters("iiiii wwwww");
        for i in 1..32 {
            let at = word(&bounded, &[('i', i)]);
            let f = Fields::new(at, &bounded);
            edges(&WIDTH, f, |_, w| (at, w + 1));
            edges(&MSB, f, |_, msb| (at, msb - 1));
        }
        let list = super::super::letters("W nnnn P M rrrrrrrrrrrrr");
        let one = word(&list, &[]);
        edges(&AT_LEAST_ONE, Fields::new(one, &list), |_, r| {
            (one, r & (r - 1))
        });
        for (n, (p, m)) in (0..13).flat_map(|n| [(0, 0), (1, 0), (0, 1)].map(|pm| (n, pm))) {
            let at = word(&list, &[('n', n), ('P', p), ('M', m)]);
            let wback = at | word(&list, &[('W', 1)]);
            edges(&AT_LEAST_TWO, Fields::new(at, &list), |k, r| match k {
                0 => (at, r & (r - 1)),
                _ => (wback, r),
            });
        }
        // A base outside the list (SP, LR) has no listed-base pick: the empty list, which the count forbids.
        for n in 13..15 {
            let at = Fields::new(word(&list, &[('n', n)]), &list);
            assert!(
                (AT_LEAST_TWO.forbidden)(at, AT_LEAST_TWO.chosen[1](at)),
                "Rn {n}"
            );
        }
        let stm = super::super::letters("nnn rrrrrrrr");
        for n in 0..8 {
            let at = word(&stm, &[('n', n)]);
            let lower = if n == 0 { 0 } else { 1 << n | 1 << (n - 1) };
            edges(&BASE_LOWEST, Fields::new(at, &stm), |_, _| (at, lower));
        }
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
            .functions(&[("n", NEVER)])
            .it(always)
            .pc(always)
            .foreign(always)
            .roles(TARGET)
            .kinds(LIST);
        let letters = super::super::letters("nnnn");
        let f = Fields::new(0, &letters);
        assert!(rule.forbids(f) && (rule.in_it)(f) && (rule.writes_pc)(f) && (rule.foreign)(f));
        assert_eq!((rule.roles.target, rule.kinds), (Some('m'), LIST));
        assert_eq!(
            (rule.instruction, rule.encoding, rule.pattern),
            ("X", "T9", "nnnn")
        );
    }
}
