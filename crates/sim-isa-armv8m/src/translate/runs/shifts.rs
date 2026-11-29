//! The shifter: `Shift_C` by a register [DDI0553 rB.z §E2.1.379 p.2073] through MOV, MOVS (register-shifted
//! register) [DDI0553 rB.z §C2.4.121 p.747]: the amount is Rs\[7:0\]; 0 keeps the value and the carry; LSL and LSR by
//! 32 or more give 0, ASR the sign; ROR by a multiple of 32 keeps the value, its carry bit 31. And by an immediate,
//! through the second operand of a logic instruction (`ANDS`, `TST`), whose carry is the shifter's.

use super::{B_SELF, core, first_block, flags, with_flags};

/// The value shifted: bits 31, 1, and 0 set, so that each shift's carry and result differ.
const X: u32 = 0x8000_0003;

/// The flags before each shift: N and Z clear, C and V set.
const BEFORE: [u32; 4] = [0, 0, 1, 1];

/// A kind of shift: its encodings, MOVS.W, MOV.W, and the 16-bit MOVS, each `r0` from `r1` by `r2` (the 16-bit one
/// `r0` by `r2`), and the result and carry at each amount of [`AMOUNTS`].
struct Kind {
    name: &'static str,
    flags: [u16; 2],
    plain: [u16; 2],
    short: u16,
    results: [(u32, u32); 7],
}

/// The amounts: 0, 1, 31, 32, 33, 255, and Rs 0x100 (amount 0), 0x120 (32), whose bits above 7:0 don't count.
const AMOUNTS: [u32; 7] = [0x100, 1, 31, 32, 33, 255, 0x120];

/// `LSL_C`, `LSR_C`, `ASR_C`, `ROR_C` of [`X`] [DDI0553 rB.z §E2.1.282 p.2037, §E2.1.284 p.2038, §E2.1.26 p.1935,
/// §E2.1.349 p.2066], and `Shift_C`'s amount 0 (the carry in, 1).
const KINDS: [Kind; 4] = [
    Kind {
        name: "LSL",
        flags: [0xFA11, 0xF002],
        plain: [0xFA01, 0xF002],
        short: 0x4090,
        results: [
            (X, 1),
            (0x0000_0006, 1),
            (0x8000_0000, 1),
            (0, 1),
            (0, 0),
            (0, 0),
            (0, 1),
        ],
    },
    Kind {
        name: "LSR",
        flags: [0xFA31, 0xF002],
        plain: [0xFA21, 0xF002],
        short: 0x40D0,
        results: [
            (X, 1),
            (0x4000_0001, 1),
            (0x0000_0001, 0),
            (0, 1),
            (0, 0),
            (0, 0),
            (0, 1),
        ],
    },
    Kind {
        name: "ASR",
        flags: [0xFA51, 0xF002],
        plain: [0xFA41, 0xF002],
        short: 0x4110,
        results: [
            (X, 1),
            (0xC000_0001, 1),
            (0xFFFF_FFFF, 0),
            (0xFFFF_FFFF, 1),
            (0xFFFF_FFFF, 1),
            (0xFFFF_FFFF, 1),
            (0xFFFF_FFFF, 1),
        ],
    },
    Kind {
        name: "ROR",
        flags: [0xFA71, 0xF002],
        plain: [0xFA61, 0xF002],
        short: 0x41D0,
        results: [
            (X, 1),
            (0xC000_0001, 1),
            (0x0000_0007, 0),
            (X, 1),
            (0xC000_0001, 1),
            (0x0000_0007, 0),
            (X, 1),
        ],
    },
];

/// N, Z, C, and V after a flag-setting shift of result `r` and carry `c`: V unchanged.
fn after(r: u32, c: u32) -> [u32; 4] {
    [r >> 31, u32::from(r == 0), c, 1]
}

/// `program` run with r1 the value, r2 the amount (also r0 for the 16-bit forms, which shift r0): r0 and the flags.
fn shifted(program: &[u16], amount: u32) -> (u32, [u32; 4]) {
    let mut regs = vec![
        (access!(r[0]), X),
        (access!(r[1]), X),
        (access!(r[2]), amount),
    ];
    regs.extend(with_flags(BEFORE));
    let mut core = core(program, &regs);
    first_block(&mut core);
    // The shift 1 (ALU), B 20 and its refill 100.
    assert_eq!(
        core.budget.now().get(),
        121,
        "{program:04x?} by {amount:#x}"
    );
    (core.state.r[0], flags(&core.state))
}

#[test]
fn a_shift_by_a_register_with_flags_gives_shift_c() {
    for kind in &KINDS {
        for (&amount, &(result, carry)) in AMOUNTS.iter().zip(&kind.results) {
            let [hw1, hw2] = kind.flags;
            let expected = (result, after(result, carry));
            assert_eq!(
                shifted(&[hw1, hw2, B_SELF], amount),
                expected,
                "{}S.W by {amount:#x}",
                kind.name
            );
            assert_eq!(
                shifted(&[kind.short, B_SELF], amount),
                expected,
                "{}S by {amount:#x}",
                kind.name
            );
        }
    }
}

#[test]
fn a_shift_by_a_register_without_flags_keeps_them() {
    for kind in &KINDS {
        for (&amount, &(result, _)) in AMOUNTS.iter().zip(&kind.results) {
            let [hw1, hw2] = kind.plain;
            assert_eq!(
                shifted(&[hw1, hw2, B_SELF], amount),
                (result, BEFORE),
                "{}.W by {amount:#x}",
                kind.name
            );
        }
    }
}

/// ROR by 64 is ROR by 0 mod 32: the value, the carry its bit 31 [DDI0553 rB.z §E2.1.349 p.2066].
#[test]
fn a_rotation_by_64_keeps_the_value_and_takes_its_bit_31_as_the_carry() {
    let [hw1, hw2] = KINDS[3].flags;
    let mut regs = vec![(access!(r[1]), 0x0000_0003), (access!(r[2]), 64)];
    regs.extend(with_flags([0, 0, 1, 0]));
    let mut core = core(&[hw1, hw2, B_SELF], &regs);
    first_block(&mut core);
    assert_eq!(core.state.r[0], 3);
    assert_eq!(flags(&core.state), [0, 0, 0, 0]);
}

/// At a count of 0, N and Z are the value's, C the carry in: 0 gives Z, a negative value N; the flags before
/// differ from both.
#[test]
fn a_shift_by_0_sets_n_and_z_of_the_value_and_keeps_the_carry() {
    for kind in &KINDS {
        let [hw1, hw2] = kind.flags;
        for (value, carry, expected) in [(0, 0, [0, 1, 0, 0]), (X, 0, [1, 0, 0, 0])] {
            let mut regs = vec![(access!(r[1]), value), (access!(r[2]), 0)];
            regs.extend(with_flags([
                1 - (value >> 31),
                1 - u32::from(value == 0),
                carry,
                0,
            ]));
            let mut core = core(&[hw1, hw2, B_SELF], &regs);
            first_block(&mut core);
            assert_eq!(core.state.r[0], value, "{}", kind.name);
            assert_eq!(flags(&core.state), expected, "{} of {value:#x}", kind.name);
        }
    }
}

/// A logic instruction's carry is the shifter's: `ANDS.W r0, r1, r2, ROR #1` and `ANDS.W r0, r1, r2, LSR #32`
/// [DDI0553 rB.z §C2.4.10 p.549], `TST.W r1, r2, LSL #31` [DDI0553 rB.z §C2.4.253 p.962]; r1 all ones, r2 [`X`].
#[test]
fn a_shift_by_an_immediate_gives_the_carry_of_a_logic_instruction() {
    for (code, r0, expected) in [
        ([0xEA11, 0x0072], 0xC000_0001, [1, 0, 1, 1]),
        ([0xEA11, 0x0012], 0, [0, 1, 1, 1]),
        ([0xEA11, 0x7FC2], 0x1234, [1, 0, 1, 1]),
    ] {
        let mut regs = vec![
            (access!(r[0]), 0x1234),
            (access!(r[1]), 0xFFFF_FFFF),
            (access!(r[2]), X),
        ];
        regs.extend(with_flags([0, 0, 0, 1]));
        let mut core = core(&[code[0], code[1], B_SELF], &regs);
        first_block(&mut core);
        assert_eq!(core.state.r[0], r0, "{code:04x?}");
        assert_eq!(flags(&core.state), expected, "{code:04x?}");
    }
}
