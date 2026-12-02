//! The flags that no later instruction reads (specs/planned/lean-code/less-code.md), at the stops and the faults where the
//! code must hold them still.

use super::{UNMAPPED, check_from, each_flags};
use crate::{B_SELF, RAM};

/// STREX, STREXB, STREXH, STLEX, STLEXB, and STLEXH of r0 to the address in r3, the status into r2 (T1, §C2.4.230,
/// §C2.4.231, §C2.4.232, §C2.4.218, §C2.4.219, §C2.4.220).
const EXCLUSIVES: [[u16; 2]; 6] = [
    [0xE843, 0x0200],
    [0xE8C3, 0x0F42],
    [0xE8C3, 0x0F52],
    [0xE8C3, 0x0FE2],
    [0xE8C3, 0x0FC2],
    [0xE8C3, 0x0FD2],
];

/// ADDS r0, #1 (T2); the store; CMP r1, #0 (T1), which overwrites every flag; B .: where the store faults, the flags are
/// those of the ADDS, though the store clobbers the host flags before its access. The monitor is open or exclusive; the
/// address is in the RAM, unaligned for a halfword and a word, unmapped, or both.
fn check_exclusives(stores: &[[u16; 2]]) {
    let targets = [
        (RAM, 0),
        (RAM, 1),
        (RAM + 1, 0),
        (RAM + 1, 1),
        (UNMAPPED, 1),
        (UNMAPPED + 1, 1),
    ];
    for (&[hw1, hw2], (address, exclusive)) in stores
        .iter()
        .flat_map(|store| targets.map(|target| (store, target)))
    {
        let program = [0x3001, hw1, hw2, 0x2900, B_SELF];
        for r0 in [u32::MAX, 0x7FFF_FFFF] {
            for mut start in each_flags(&program, [r0, 1, 7, address]) {
                start.state.exclusive = exclusive;
                check_from(&start, 53, &[1, 51]);
            }
        }
    }
}

#[test]
fn a_fault_of_an_exclusive_store_holds_the_flags_before_it() {
    check_exclusives(&EXCLUSIVES[..3]);
}

#[test]
fn a_fault_of_a_release_exclusive_store_holds_the_flags_before_it() {
    check_exclusives(&EXCLUSIVES[3..]);
}

/// A conditional setter of N, Z, and C with a shifted register, some of whose flags the next instruction overwrites unread
/// and some live: TST.W r0, r1, LSL #3 (T2, §C2.4.257), TEQ.W r0, r1, ASR #5 (T1, §C2.4.252), and MOVS.W r2, r1, RRX (T3,
/// §C2.4.120), the last instruction of its IT block or not. Behind it LSLS r2, r1, #1 (T2), which keeps V, ADCS r0, r1
/// (T1), which reads C, or MOVS r2, #1 (T1), which keeps C and V; then B .
#[test]
fn a_stop_after_a_conditional_setter_holds_its_carry() {
    let setters = [[0xEA10, 0x0FC1], [0xEA90, 0x1F61], [0xEA5F, 0x0231]];
    let programs = setters.into_iter().flat_map(|[hw1, hw2]| {
        [0x004A, 0x4148, 0x2201]
            .into_iter()
            .flat_map(move |killer| {
                [
                    // IT EQ; the setter; the killer; B .
                    [0xBF08, hw1, hw2, killer, B_SELF, B_SELF],
                    // ITT EQ; the setter; MOV r0, r0 (T1); the killer; B .
                    [0xBF04, hw1, hw2, 0x4600, killer, B_SELF],
                ]
            })
    });
    for program in programs {
        for values in [[u32::MAX, 0x2000_0001, 0, 0], [1, 0x1000_0010, 0, 0]] {
            for start in each_flags(&program, values) {
                check_from(&start, 36, &[31, 32]);
            }
        }
    }
}
