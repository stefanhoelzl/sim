//! The flags that no later instruction reads (sim-arch-armv8m's `translate::flags`), at the stops and the faults where
//! the code must hold them still.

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

/// The exclusive stores' address and monitor: in the RAM, unaligned for a halfword and a word, unmapped, or both; the
/// monitor open (0) or exclusive (1).
const TARGETS: [(u32, u32); 6] = [
    (RAM, 0),
    (RAM, 1),
    (RAM + 1, 0),
    (RAM + 1, 1),
    (UNMAPPED, 1),
    (UNMAPPED + 1, 1),
];

/// ADDS r0, #1 (T2); the store `EXCLUSIVES[store]`; CMP r1, #0 (T1), which overwrites every flag; B .: where the store
/// faults, the flags are those of the ADDS, though the store clobbers the host flags before its access. The address and
/// the monitor are `TARGETS[target]`.
fn check_exclusive(store: usize, target: usize) {
    let [hw1, hw2] = EXCLUSIVES[store];
    let (address, exclusive) = TARGETS[target];
    let program = [0x3001, hw1, hw2, 0x2900, B_SELF];
    for r0 in [u32::MAX, 0x7FFF_FFFF] {
        for mut start in each_flags(&program, [r0, 1, 7, address]) {
            start.state_mut().exclusive = exclusive;
            check_from(&start, 53, &[1, 51]);
        }
    }
}

// A fault of an exclusive store holds the flags before it: each store at each target, as
// `stops::flags::strexb::ram_unaligned_open`.
sim_test_support::test_each!(check_exclusive; [
    strex = 0, strexb = 1, strexh = 2, stlex = 3, stlexb = 4, stlexh = 5,
]; [
    ram_open = 0, ram_exclusive = 1, ram_unaligned_open = 2, ram_unaligned_exclusive = 3,
    unmapped = 4, unmapped_unaligned = 5,
]);

/// A conditional setter of N, Z, and C with a shifted register, some of whose flags the next instruction overwrites
/// unread and some live: TST.W r0, r1, LSL #3 (T2, §C2.4.257), TEQ.W r0, r1, ASR #5 (T1, §C2.4.252), and MOVS.W r2, r1,
/// RRX (T3, §C2.4.120).
const SETTERS: [[u16; 2]; 3] = [[0xEA10, 0x0FC1], [0xEA90, 0x1F61], [0xEA5F, 0x0231]];

/// What follows the setter: LSLS r2, r1, #1 (T2), which keeps V, ADCS r0, r1 (T1), which reads C, or MOVS r2, #1 (T1),
/// which keeps C and V.
const KILLERS: [u16; 3] = [0x004A, 0x4148, 0x2201];

/// A stop after `SETTERS[setter]`, the last instruction of its IT block (IT EQ; the setter; the killer; B .) or not
/// (ITT EQ; the setter; MOV r0, r0 (T1); the killer; B .), as `last` says, with `KILLERS[killer]` behind it, holds its
/// carry.
fn check_conditional_setter(setter: usize, (killer, last): (usize, bool)) {
    let [hw1, hw2] = SETTERS[setter];
    let killer = KILLERS[killer];
    let program = if last {
        [0xBF08, hw1, hw2, killer, B_SELF, B_SELF]
    } else {
        [0xBF04, hw1, hw2, 0x4600, killer, B_SELF]
    };
    for values in [[u32::MAX, 0x2000_0001, 0, 0], [1, 0x1000_0010, 0, 0]] {
        for start in each_flags(&program, values) {
            check_from(&start, 36, &[31, 32]);
        }
    }
}

// A stop after a conditional setter holds its carry: each setter before each killer, last in its IT block or not, as
// `stops::flags::tst::adcs_last`.
sim_test_support::test_each!(check_conditional_setter; [tst = 0, teq = 1, movs_rrx = 2]; [
    lsls_last = (0, true), lsls_inner = (0, false),
    adcs_last = (1, true), adcs_inner = (1, false),
    movs_last = (2, true), movs_inner = (2, false),
]);
