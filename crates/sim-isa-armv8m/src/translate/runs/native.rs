//! The native shifts and multiplications (specs/planned/lean-code/less-code.md): LSLS, LSRS, and ASRS by 1 and 31 with each
//! flag read behind them [DDI0553 rB.z §E2.1.282 p.2037, §E2.1.284 p.2038, §E2.1.26 p.1935, §C2.4.120 p.744], and MUL,
//! MLA, and MLS [DDI0553 rB.z §C2.4.127 p.765, §C2.4.117 p.738, §C2.4.118 p.740] with the host flags free and live.

use super::{B_SELF, Field, core, first_block, flags, with_flags};

/// The value shifted, the kind of shift and its amount, the result, and the flags N, Z, and C: `x<32-n>` for LSL, `x<n-1>`
/// for LSR and ASR.
const SHIFTS: [(u32, u16, u16, u32, [u32; 3]); 13] = [
    (0x8000_0003, 0, 1, 0x0000_0006, [0, 0, 1]),
    (0x8000_0003, 0, 31, 0x8000_0000, [1, 0, 1]),
    (0x8000_0000, 0, 1, 0, [0, 1, 1]),
    (0x4000_0001, 0, 1, 0x8000_0002, [1, 0, 0]),
    (0x0000_0001, 0, 31, 0x8000_0000, [1, 0, 0]),
    (0x8000_0003, 1, 1, 0x4000_0001, [0, 0, 1]),
    (0x8000_0003, 1, 31, 0x0000_0001, [0, 0, 0]),
    (0x4000_0000, 1, 31, 0, [0, 1, 1]),
    (0x0000_0002, 1, 1, 0x0000_0001, [0, 0, 0]),
    (0x8000_0003, 2, 1, 0xC000_0001, [1, 0, 1]),
    (0x8000_0003, 2, 31, 0xFFFF_FFFF, [1, 0, 0]),
    (0x4000_0000, 2, 31, 0, [0, 1, 1]),
    (0x7FFF_FFFE, 2, 1, 0x3FFF_FFFF, [0, 0, 0]),
];

#[test]
fn a_shift_by_an_immediate_gives_each_flag() {
    for (value, kind, n, result, [negative, zero, carry]) in SHIFTS {
        for before in [[1, 1, 0, 0], [0, 0, 1, 1]] {
            let expected = [negative, zero, carry, before[3]];
            let value_set: [(Field, u32); 1] = [(access!(r[1]), value)];
            let start = [&value_set[..], &with_flags(before)].concat();
            let shift = kind << 11 | n << 6 | 0x0008;
            // Each shift r0 from r1; ADCS r2, r3 (T1), of 0 and 0: the carry.
            let mut carried = core(&[shift, 0x415A, B_SELF], &start);
            first_block(&mut carried);
            assert_eq!(carried.state().r[2], carry, "{value:x} {shift:04x}");
            // The shift; ITE MI, EQ, CS, and VS (§C2.4.66), each MOVcond rd, #2 and MOV!cond rd, #1 (T1), r4 to r7.
            let mut code = vec![shift];
            for (it, d) in [(0xBF4C, 4), (0xBF0C, 5), (0xBF2C, 6), (0xBF6C, 7)] {
                code.extend([it, 0x2002 | d << 8, 0x2001 | d << 8]);
            }
            code.push(B_SELF);
            let mut read = core(&code, &start);
            first_block(&mut read);
            assert_eq!(read.state().r[0], result, "{value:x} {shift:04x}");
            assert_eq!(flags(read.state()), expected, "{value:x} {shift:04x}");
            assert_eq!(read.state().r[4..8], expected.map(|flag| 1 + flag));
        }
    }
}

/// MUL.W r2, r3, r4; MULS r3, r4, r3; MLA and MLS r2, r3, r4, r5 of `0x8000_0001`, 3, and 10: alone, where MULS gives N of
/// `0x8000_0003` and Z clear, and behind SUBS r0, #1 of 0, which gives N and a borrow.
#[test]
fn a_low_product_is_right_whether_the_host_flags_are_free_or_live() {
    for (code, into, result, sets) in [
        (&[0xFB03, 0xF204][..], 2, 0x8000_0003, false),
        (&[0x4363], 3, 0x8000_0003, true),
        (&[0xFB03, 0x5204], 2, 0x8000_000D, false),
        (&[0xFB03, 0x5214], 2, 0x8000_0007, false),
    ] {
        let start: [(Field, u32); 5] = [
            (access!(r[3]), 0x8000_0001),
            (access!(r[4]), 3),
            (access!(r[5]), 10),
            (access!(z), 1),
            (access!(v), 1),
        ];
        let mut free = core(&[code, &[B_SELF]].concat(), &start);
        first_block(&mut free);
        assert_eq!(free.state().r[into], result, "{code:04x?}");
        let expected = if sets { [1, 0, 0, 1] } else { [0, 1, 0, 1] };
        assert_eq!(flags(free.state()), expected, "{code:04x?}");
        let mut live = core(&[&[0x3801], code, &[B_SELF]].concat(), &start);
        first_block(&mut live);
        assert_eq!(live.state().r[into], result, "{code:04x?}");
        assert_eq!(flags(live.state()), [1, 0, 0, 0], "{code:04x?}");
    }
}

/// `MLA r3, r1, r8, r9` (T1, FB01 9308) behind `ADDS r0, #1` (T2) of `0xFFFF_FFFF`, whose carry `ADCS r4, r4` (T1)
/// reads after it, so the host flags live across the MLA: R3 is R9 plus the low word of R1 times R8 [DDI0553 rB.z
/// §C2.4.117 p.738], 10 + 3 x `0x8000_0001`, `0x8000_000D`; R4 is 5 + 5 + the carry 1, 11 [DDI0553 rB.z §C2.4.5
/// p.537, §C2.4.2 p.530].
#[test]
fn mla_of_high_registers_is_right_with_the_host_flags_live() {
    let start: [(Field, u32); 5] = [
        (access!(r[0]), 0xFFFF_FFFF),
        (access!(r[1]), 3),
        (access!(r[4]), 5),
        (access!(r[8]), 0x8000_0001),
        (access!(r[9]), 10),
    ];
    let mut core = core(&[0x3001, 0xFB01, 0x9308, 0x4164, B_SELF], &start);
    first_block(&mut core);
    assert_eq!(core.state().r[3], 0x8000_000D);
    assert_eq!(core.state().r[4], 11);
}
